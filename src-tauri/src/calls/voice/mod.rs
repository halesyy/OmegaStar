//! The voice engine: it turns what you say into words and an employee's words into speech, on this computer's
//! processor.

mod engine;
mod models;
mod process;
mod spoken;
#[cfg(test)]
mod trial;
mod turn;

pub use models::Models;
pub use process::{process_main, PROCESS_FLAG};
#[cfg(test)]
pub(crate) use process::tests as apart;

use crate::error::Result;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};

/// The samples a second an `Ear` takes, one channel.
pub const EAR_RATE: u32 = 16_000;
/// The samples a second `Voice::speak` gives, one channel.
pub const VOICE_RATE: u32 = 24_000;

/// What an `Ear` noticed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Heard {
    /// A voice started, heard for long enough not to be a click or a cough.
    Speaking,
    /// What started was no words after all, or only a sound of agreement such as "mm-hm".
    Nothing,
    /// They paused and may go on: the words so far.
    Paused(String),
    /// They finished what they were saying: the words.
    Said(String),
}

/// The loaded models. Every call blocks, so make it on a blocking thread.
pub trait Voice: Send + Sync + 'static {
    /// Speaks `text`, giving `out` each piece of sound as soon as it is ready. `out` answers false to stop.
    fn speak(&self, text: &str, out: &mut dyn FnMut(&[f32]) -> bool) -> Result<()>;
    /// A fresh ear, for one call.
    fn ear(&self) -> Box<dyn Ear>;
    /// Waits until it can neither speak nor hear any more. One that lives in the app never comes to that.
    fn lost(&self) -> BoxFuture<'static, ()> {
        Box::pin(std::future::pending())
    }
}

/// Listens to one call.
pub trait Ear: Send {
    /// Takes the next samples, any number of them, and returns what it noticed, in order.
    fn hear(&mut self, pcm: &[f32]) -> Vec<Heard>;
}

/// Where the models stand on this computer.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ModelState {
    /// Not here yet: how much there is to fetch.
    Missing { total: u64 },
    /// Being fetched, in bytes.
    Fetching { done: u64, total: u64 },
    /// All here and checked.
    Ready,
    /// The last fetch stopped, and why.
    Failed { message: String },
}
