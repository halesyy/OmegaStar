//! Calls: an employee with something urgent rings your phone, and you talk. This computer hears and speaks, the
//! employee's own run answers, and the phone is only a microphone and a speaker.

mod link;
mod live;
mod priority;
pub mod room;
mod sentences;
mod sound;
pub mod talk;
#[cfg(test)]
pub(crate) mod tests;
pub mod voice;

use crate::error::Result;
use crate::log::log;
use crate::model::CallSettings;
use crate::remote::{api::Room, store, wire, Remote, Status, Target, What};
use futures_util::future::{BoxFuture, FutureExt};
use room::Who;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use talk::{Action, Event, Why};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::{watch, Semaphore};
use voice::{ModelState, Voice};

/// The voice's files on this computer.
pub trait Models: Send + Sync + 'static {
    /// Where they stand, and each change of it.
    fn subscribe(&self) -> watch::Receiver<ModelState>;
    /// Where they stand now.
    fn state(&self) -> ModelState {
        self.subscribe().borrow().clone()
    }
    /// Fetches what is missing. Does nothing while a fetch runs or once all is here.
    fn fetch(&self);
    /// Stops a fetch under way. What it brought stays, for the next one to carry on from.
    fn stop(&self);
    /// The voice whose id is `voice`, loaded. It leaves memory when the last holder lets go.
    fn load(&self, voice: &str) -> BoxFuture<'static, Result<Arc<dyn Voice>>>;
}

/// The voice this app calls with. Its files are under `data_dir`, in a folder no backup takes.
pub fn models(data_dir: &Path) -> Arc<dyn Models> {
    Arc::new(voice::Models::new(data_dir.join(".cache/voice")))
}

impl Models for voice::Models {
    fn subscribe(&self) -> watch::Receiver<ModelState> {
        self.subscribe()
    }

    fn state(&self) -> ModelState {
        self.state()
    }

    fn fetch(&self) {
        self.fetch();
    }

    fn stop(&self) {
        self.stop();
    }

    fn load(&self, voice: &str) -> BoxFuture<'static, Result<Arc<dyn Voice>>> {
        let (models, voice) = (self.clone(), voice.to_string());
        Box::pin(async move { models.load(&voice).await })
    }
}

/// Makes calls to the linked phone, one at a time.
#[derive(Clone)]
pub struct Calls(Arc<Shared>);

struct Shared {
    remote: Remote,
    models: Arc<dyn Models>,
    /// Where the phone link keeps its pairing.
    data_dir: PathBuf,
    version: String,
    line: Arc<Semaphore>,
    /// Changes when calls are turned off, which ends the one under way.
    off: watch::Sender<()>,
}

/// A call under way. Dropping `events` ends it as the employee's run ending does.
pub struct Live {
    pub events: UnboundedSender<Event>,
    pub actions: UnboundedReceiver<Action>,
}

impl Calls {
    pub fn new(remote: Remote, models: Arc<dyn Models>, data_dir: PathBuf, version: String) -> Calls {
        Calls(Arc::new(Shared { remote, models, data_dir, version, line: Arc::new(Semaphore::new(1)), off: watch::Sender::new(()) }))
    }

    /// Where the voice's files stand, and each change of it.
    pub fn subscribe(&self) -> watch::Receiver<ModelState> {
        self.0.models.subscribe()
    }

    /// Where the voice's files stand now.
    pub fn state(&self) -> ModelState {
        self.0.models.state()
    }

    /// The voice's files are all here.
    pub fn ready(&self) -> bool {
        self.state() == ModelState::Ready
    }

    /// Tells a connected phone to read the team again each time `ready` changes, since it lists who can ring.
    pub fn tell_ready(&self) -> impl Future<Output = ()> + Send + 'static {
        let (remote, mut state) = (self.0.remote.clone(), self.subscribe());
        async move {
            let ready = |state: &ModelState| *state == ModelState::Ready;
            let mut was = ready(&state.borrow_and_update());
            while state.wait_for(|now| ready(now) != was).await.is_ok() {
                was = !was;
                remote.changed(What::Team);
            }
        }
    }

    /// Fetches the voice's files, if any are missing.
    pub fn fetch(&self) {
        self.0.models.fetch();
    }

    /// Stops the fetch, and the call under way once it has said goodbye.
    pub fn stop(&self) {
        self.0.models.stop();
        self.0.off.send_replace(());
    }

    /// Why no call may ring now, at local `minute`. `asked` when the person asked for it.
    pub fn refusal(&self, settings: &CallSettings, asked: bool, minute: u16) -> Option<Why> {
        refusal(settings, &self.0.remote.status(), self.ready(), asked, minute)
    }

    /// Rings the phone, and says `first` when it is picked up.
    pub async fn ring(&self, who: Who, voice: &str, about: String, run: String, first: String) -> std::result::Result<Live, Why> {
        let line = self.0.line.clone().try_acquire_owned().map_err(|_| Why::Busy)?;
        let mut off = self.0.off.subscribe();
        let voice = tokio::select! {
            voice = self.0.models.load(voice) => voice.map_err(|e| {
                log!("call: the voice did not load: {}", e.message);
                Why::NotReady
            })?,
            _ = off.changed() => return Err(Why::Off),
        };
        // Read only now, since the phone can be unlinked or take its address back while the voice loads.
        let pairing = store::load(&self.0.data_dir).ok_or(Why::NoPhone)?;
        let (room, key) = room::room_and_key(&wire::decode32(&pairing.key).ok_or(Why::NoPhone)?);
        let to = pairing.ring.ok_or(Why::CantRing)?;
        let (call, remote) = (uuid::Uuid::new_v4().to_string(), self.0.remote.clone());
        let status = remote.subscribe();
        let target = Target { relay: pairing.relay.clone(), room, key, kind: Room::Paired };
        let push = {
            let (call, name) = (call.clone(), who.name.clone());
            async move { remote.ring(&pairing.relay, &to, &call, &name).await }.boxed()
        };
        let ring = live::Ring { call, target, push, version: self.0.version.clone(), who, about, run, first, voice, linked: pairing.paired_at, status, off };
        let (events, given) = unbounded_channel();
        let (out, actions) = unbounded_channel();
        tokio::spawn(async move {
            live::run(ring, given, out).await;
            drop(line);
        });
        Ok(Live { events, actions })
    }
}

/// Why no call may ring `phone` at local `minute`. Quiet hours hold back only calls nobody `asked` for.
fn refusal(settings: &CallSettings, phone: &Status, ready: bool, asked: bool, minute: u16) -> Option<Why> {
    match () {
        _ if !settings.on => Some(Why::Off),
        _ if phone.paired_at.is_none() => Some(Why::NoPhone),
        _ if !ready => Some(Why::NotReady),
        _ if !asked && settings.quiet.is_some_and(|q| q.contains(minute)) => Some(Why::Quiet),
        _ if !phone.can_ring => Some(Why::CantRing),
        _ => None,
    }
}
