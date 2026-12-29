//! The call's own connection to the relay: it joins the call room as the computer, answers the phone's hello, seals
//! and opens what goes through, and comes back by itself when the connection drops.

use super::room::{self, Opened, Sound, ToPhone};
use crate::log::log;
use crate::remote::{connect, send, until, wire, Backoff, Peer, Sink, Target, Ws, PING_EVERY, PONG_WITHIN, REPLACED_CODE};
use futures_util::StreamExt;
use std::future::Future;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio_tungstenite::tungstenite::Message;

/// The longest wait before trying the relay again: a dropped call has only seconds to come back.
const RETRY_WITHIN: Duration = Duration::from_secs(2);

/// Something for the phone. What is sent while it is away is dropped.
#[derive(Debug, PartialEq)]
pub enum Out {
    Message(ToPhone),
    Sound(Sound),
}

/// What the link tells the call.
#[derive(Debug, PartialEq)]
pub enum LinkEvent {
    /// This computer is in the room, so the phone can be rung.
    Open,
    /// The phone is in the room, with fresh keys.
    Joined,
    /// The phone, or this computer's own connection, went away.
    Left,
    Opened(Opened),
    /// Another computer took the room, so this one is out for good.
    Replaced,
}

/// A connection to the call room. Dropping it sends what is left and closes the room's socket.
pub struct Link {
    out: UnboundedSender<Out>,
    events: UnboundedReceiver<LinkEvent>,
}

impl Link {
    /// Opens the call room at `target`, saying hello as app `version`.
    pub fn open(target: Target, version: String) -> Link {
        let (out, out_rx) = unbounded_channel();
        let (tx, events) = unbounded_channel();
        tokio::spawn(Task { target, version, out: out_rx, events: tx, keys: None }.run());
        Link { out, events }
    }

    pub fn send(&self, out: Out) {
        let _ = self.out.send(out);
    }

    /// `None` once the link has ended.
    pub async fn event(&mut self) -> Option<LinkEvent> {
        self.events.recv().await
    }
}

/// How a connection ended.
enum End {
    /// It dropped, so join again.
    Dropped,
    /// The call is over, or another computer has the room.
    Over,
}

struct Task {
    target: Target,
    version: String,
    out: UnboundedReceiver<Out>,
    events: UnboundedSender<LinkEvent>,
    /// The keys of the session with the phone, while it is there.
    keys: Option<wire::Keys>,
}

impl Task {
    /// Stays in the room until the call is over.
    async fn run(mut self) {
        let mut backoff = Backoff::default();
        loop {
            let target = self.target.clone();
            let end = match self.meanwhile(connect(&target)).await {
                None => return,
                Some(Ok(ws)) => {
                    let _ = self.events.send(LinkEvent::Open);
                    let end = self.serve(ws).await;
                    if self.keys.is_some() {
                        backoff = Backoff::default();
                    }
                    self.lost();
                    end
                }
                Some(Err(e)) => {
                    log!("call: cannot reach the relay: {e}");
                    End::Dropped
                }
            };
            if matches!(end, End::Over) || self.meanwhile(tokio::time::sleep(backoff.next().min(RETRY_WITHIN))).await.is_none() {
                return;
            }
        }
    }

    /// Waits for `fut`, dropping what is sent meanwhile. `None` when the call is over first.
    async fn meanwhile<T>(&mut self, fut: impl Future<Output = T>) -> Option<T> {
        tokio::pin!(fut);
        loop {
            tokio::select! {
                out = &mut fut => return Some(out),
                sent = self.out.recv() => { sent?; }
            }
        }
    }

    /// Serves one connection until it drops or the call is over.
    async fn serve(&mut self, ws: Ws) -> End {
        let (mut tx, mut rx) = ws.split();
        let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + PING_EVERY, PING_EVERY);
        let mut pong_by: Option<Instant> = None;
        loop {
            let alive = tokio::select! {
                msg = rx.next() => match msg {
                    Some(Ok(Message::Pong(_))) => {
                        pong_by = None;
                        true
                    }
                    Some(Ok(Message::Close(close))) if close.as_ref().is_some_and(|c| u16::from(c.code) == REPLACED_CODE) => {
                        log!("call: another computer joined the call room");
                        let _ = self.events.send(LinkEvent::Replaced);
                        return End::Over;
                    }
                    Some(Ok(msg)) => self.frame(msg, &mut tx).await,
                    Some(Err(e)) => {
                        log!("call: the connection dropped: {e}");
                        false
                    }
                    None => false,
                },
                sent = self.out.recv() => match sent {
                    Some(out) => self.seal(out, &mut tx).await,
                    None => {
                        send(&mut tx, Message::Close(None)).await;
                        return End::Over;
                    }
                },
                _ = ping.tick() => {
                    pong_by.get_or_insert(Instant::now() + PONG_WITHIN);
                    send(&mut tx, Message::Ping(Default::default())).await
                }
                _ = until(pong_by) => {
                    log!("call: the relay stopped answering");
                    false
                }
            };
            if !alive {
                return End::Dropped;
            }
        }
    }

    /// Seals `out` to the phone, if it is there. False when the connection is gone.
    async fn seal(&mut self, out: Out, tx: &mut Sink) -> bool {
        let Some(keys) = self.keys.as_mut() else { return true };
        let plain = match out {
            Out::Message(message) => serde_json::to_vec(&message).expect("a message is always JSON"),
            Out::Sound(sound) => sound.to_bytes(),
        };
        send(tx, Message::Binary(keys.seal(&plain).into())).await
    }

    /// Handles one message from the relay. False when the connection is gone.
    async fn frame(&mut self, msg: Message, tx: &mut Sink) -> bool {
        let bytes = match msg {
            Message::Text(text) => {
                if serde_json::from_str::<Peer>(&text).is_ok_and(|p| p.t == "peer" && (p.state == "left" || p.state == "joined")) {
                    self.lost();
                }
                return true;
            }
            Message::Binary(bytes) => bytes,
            Message::Close(_) => return false,
            _ => return true,
        };
        match bytes.first() {
            Some(&wire::HELLO) => {
                let (key, room) = (&self.target.key, &self.target.room);
                match wire::answer_hello(&bytes[1..], key, room, &self.version, &wire::random_bytes(), wire::Exchange::generate()) {
                    None => true,
                    Some(wire::Answer::Refuse { frame }) => {
                        self.lost();
                        send(tx, Message::Binary(frame.into())).await
                    }
                    Some(wire::Answer::Start { frame, keys }) => {
                        self.lost();
                        if !send(tx, Message::Binary(frame.into())).await {
                            return false;
                        }
                        self.keys = Some(*keys);
                        let _ = self.events.send(LinkEvent::Joined);
                        true
                    }
                }
            }
            Some(&wire::SEALED) => {
                let Some(keys) = self.keys.as_mut() else { return true };
                let Some(plain) = keys.open(&bytes) else {
                    log!("call: a frame did not open; the connection starts again");
                    send(tx, Message::Close(None)).await;
                    return false;
                };
                if let Some(opened) = room::read(&plain) {
                    let _ = self.events.send(LinkEvent::Opened(opened));
                }
                true
            }
            _ => true,
        }
    }

    /// Forgets the session with the phone, telling the call if there was one.
    fn lost(&mut self) {
        if self.keys.take().is_some() {
            let _ = self.events.send(LinkEvent::Left);
        }
    }
}
