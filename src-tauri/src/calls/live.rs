//! One call as it runs: carries what happens on the line, in the voice and in the employee's run to `Talk`, and does
//! what it says.

use super::link::{Link, LinkEvent};
use super::priority::Awake;
use super::room::{Opened, Who};
use super::sound::{Listener, Speaker};
use super::talk::{Action, Answer, Event, Talk, Why};
use super::voice::{Heard, Voice};
use crate::error::Result;
use crate::log::log;
use crate::model::Ts;
use crate::remote::push::Rang;
use crate::remote::{Status, Target};
use futures_util::future::{pending, BoxFuture, FutureExt};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior};

/// How long nothing may come from a phone before the ear hears silence, so a sentence cut off by the line still ends.
const SILENT_AFTER: Duration = Duration::from_secs(1);
/// How often it hears some then, and how many packets of it.
const SILENCE_EVERY: Duration = Duration::from_millis(100);
const SILENCE_PACKETS: usize = 5;

pub struct Ring {
    pub call: String,
    pub target: Target,
    /// Rings the phone, and says whether that worked. It runs once this computer is in the call room.
    pub push: BoxFuture<'static, Rang>,
    /// This app's version, for the hello.
    pub version: String,
    pub who: Who,
    pub about: String,
    pub run: String,
    /// What is said as soon as you pick up.
    pub first: String,
    pub voice: Arc<dyn Voice>,
    /// When the phone was linked, and the phone link: the call ends once that phone no longer is.
    pub linked: Ts,
    pub status: watch::Receiver<Status>,
    /// Changes when calls are turned off.
    pub off: watch::Receiver<()>,
}

/// Rings and talks until the call is over. `events` brings what the employee does, and `out` takes what the call has
/// for them.
pub async fn run(ring: Ring, mut events: UnboundedReceiver<Event>, out: UnboundedSender<Action>) {
    let Ring { call, target, push, version, who, about, run, first, voice, linked, mut status, mut off } = ring;
    let _awake = Awake::new();
    let mut lost = voice.lost();
    let started = tokio::task::spawn_blocking(move || -> Result<(Speaker, Listener)> {
        let ear = voice.ear();
        Ok((Speaker::start(voice)?, Listener::start(ear)?))
    });
    let (mut speaker, mut listener) = match started.await {
        Ok(Ok(sound)) => sound,
        failed => {
            log!("call: the voice did not start: {}", failed.map_or_else(|e| e.to_string(), |r| r.map_or_else(|e| e.message, |_| String::new())));
            let _ = out.send(Action::Answer(Answer::Not(Why::NotReady)));
            let _ = out.send(Action::Over(None));
            return;
        }
    };
    let mut link = Link::open(target, version);
    let mut talk = Talk::new(call, who, about, run, &first, Instant::now());
    let (mut push, mut ringing) = (Some(push), pending().boxed());
    let mut silence = tokio::time::interval(SILENCE_EVERY);
    silence.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_sound: Option<Instant> = None;
    let mut run_ended = false;
    let mut event = Event::Tick;
    loop {
        for action in talk.on(event, Instant::now()) {
            match action {
                Action::Send(sent) => link.send(sent),
                Action::Voice { n, text } => speaker.speak(n, text),
                Action::Hush => speaker.cut(),
                theirs => {
                    let _ = out.send(theirs);
                }
            }
        }
        let Some(next) = talk.next_at(Instant::now()) else { return };
        event = loop {
            tokio::select! {
                happened = link.event() => match happened {
                    Some(LinkEvent::Open) => ringing = push.take().unwrap_or(ringing),
                    Some(LinkEvent::Joined) => {
                        listener.restart();
                        break Event::Joined;
                    }
                    Some(LinkEvent::Left) => break Event::Left,
                    Some(LinkEvent::Opened(Opened::Message(message))) => break Event::Phone(message),
                    Some(LinkEvent::Opened(Opened::Sound(sound))) => {
                        last_sound = Some(Instant::now());
                        listener.take(sound);
                    }
                    Some(LinkEvent::Replaced) | None => break Event::Shut,
                },
                rang = &mut ringing => {
                    ringing = pending().boxed();
                    match rang {
                        Rang::Sent => {}
                        Rang::Gone => break Event::NotRung(Why::CantRing),
                        Rang::Failed => break Event::NotRung(Why::NoPhone),
                    }
                }
                made = speaker.made() => break made.map_or(Event::Broken, Event::Made),
                heard = listener.heard() => break match heard {
                    Some(Heard::Speaking) => Event::Speaking,
                    Some(Heard::Nothing) => Event::Nothing,
                    Some(Heard::Paused(said)) => Event::Paused(said),
                    Some(Heard::Said(said)) => Event::Said(said),
                    None => Event::Broken,
                },
                given = events.recv(), if !run_ended => break given.unwrap_or_else(|| {
                    run_ended = true;
                    Event::RunEnded
                }),
                _ = unlinked(&mut status, linked) => break Event::Shut,
                _ = &mut lost => break Event::Broken,
                Ok(()) = off.changed() => break Event::TurnedOff,
                _ = silence.tick(), if last_sound.is_some_and(|at| at.elapsed() >= SILENT_AFTER) => listener.silence(SILENCE_PACKETS),
                _ = tokio::time::sleep_until(next) => break Event::Tick,
            }
        };
    }
}

/// Waits until the phone linked at `linked` no longer is.
async fn unlinked(status: &mut watch::Receiver<Status>, linked: Ts) {
    let _ = status.wait_for(|s| s.paired_at != Some(linked)).await;
}
