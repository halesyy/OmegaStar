//! An employee calling you on the phone from its run: the `call` and `hang_up` tools, and what its run and the call
//! tell each other while you talk.

use super::runs::Sent;
use super::*;
use crate::calls::room::Who;
use crate::calls::talk::{Action, Answer, Event, Why};
use crate::calls::{Calls, Live};
use tokio::sync::{mpsc, oneshot};

/// The longest `about` a phone shows as it rings.
const ABOUT_CHARS: usize = 60;
/// Why a run that takes no more messages cannot call: nothing you said after your first words would reach it.
const ENDING_NOTE: &str = "This run is about to end, so a call would be cut short. If they asked for it, say that you will ring as soon as they ask again in a new message. Otherwise put it in their Inbox with notify if it is not there yet.";

/// A run's side of its call.
#[derive(Default)]
pub(super) struct OnCall {
    /// Tells the call what the employee does: `Some` from the ring until the call is over.
    line: Option<mpsc::UnboundedSender<Event>>,
    /// The ids of what you said that the employee has not taken yet.
    unread: Vec<String>,
    /// The `hang_up` tool, waiting for how the call ends.
    hanging_up: Option<oneshot::Sender<Value>>,
    /// The call ended by itself: what the employee has to be told, once.
    news: Option<String>,
}

impl OnCall {
    /// The run has to stay open: its call is live, or it has not been told yet how the call ended.
    pub(super) fn holds(&self) -> bool {
        self.line.is_some() || self.news.is_some()
    }

    /// Tells the call that the employee took message `id`, if it is something you said on it.
    pub(super) fn taken(&mut self, id: &str) {
        let before = self.unread.len();
        self.unread.retain(|unread| unread != id);
        if let Some(line) = self.line.as_ref().filter(|_| self.unread.len() < before) {
            let _ = line.send(Event::Taken);
        }
    }

    /// Tells the call what the employee just wrote, and whether their turn ended with it.
    pub(super) fn wrote(&self, events: &[RunEvent], turn_over: bool) {
        let Some(line) = &self.line else { return };
        for event in events {
            let _ = match event {
                RunEvent::TextDelta { text } => line.send(Event::Delta(text.clone())),
                RunEvent::Text { text } => line.send(Event::Text(text.clone())),
                _ => Ok(()),
            };
        }
        if turn_over {
            let _ = line.send(Event::TurnOver);
        }
    }

    /// How the call ended, if the employee still has to hear it.
    pub(super) fn take_news(&mut self) -> Option<String> {
        self.news.take().map(|news| from_omega(&news))
    }

    /// The run ended, and its call with it.
    pub(super) fn run_ended(&mut self) {
        *self = OnCall::default();
    }
}

/// `note` as a message OmegaStar sends into a run, told apart from what you say.
fn from_omega(note: &str) -> String {
    format!("OmegaStar: {note}")
}

impl Office {
    /// Lets this office's employees call you.
    pub fn set_calls(&self, calls: Calls) {
        self.spawn(calls.tell_ready());
        let _ = self.0.calls.set(calls);
    }

    /// How this office calls you, once it can.
    pub(super) fn calls(&self) -> Option<&Calls> {
        self.0.calls.get()
    }

    /// An employee could ring you now, as far as this computer goes: calls are on and the voice is here.
    pub(super) fn can_call(&self, settings: &AppSettings) -> bool {
        settings.calls.on && self.calls().is_some_and(Calls::ready)
    }

    pub(super) fn on_call(&self, run_id: &str) -> bool {
        lock(&self.0.active).get(run_id).is_some_and(|a| a.call.line.is_some())
    }

    /// Rings your phone for `run_id`, and answers with the first thing you say, or why you did not talk.
    pub async fn call_tool(&self, run_id: &str, me: &Employee, about: &str, first: &str, run: &str) -> Result<Value> {
        let (about, first) = (about.trim(), first.trim());
        if about.is_empty() || about.chars().count() > ABOUT_CHARS {
            return Err(AppError::invalid(format!("about is the line on their phone as it rings: 1 to {ABOUT_CHARS} characters")));
        }
        if first.is_empty() {
            return Err(AppError::invalid("first is what you say when they pick up, so it cannot be empty"));
        }
        let shown = if run.trim().is_empty() { run_id } else { run.trim() };
        self.run(shown)?;
        let this = self.run(run_id)?;
        let (asked, busy, ending) = {
            let active = lock(&self.0.active);
            let a = active.get(run_id).ok_or_else(|| AppError::invalid("this run has ended"))?;
            (ceo_watching(&this) || a.typed_to, a.call.holds(), a.input.is_none())
        };
        if busy {
            return Err(AppError::invalid("You are on a call already. What you write is spoken: just say it."));
        }
        let not = |why: Why, note: &str| Ok(json!({ "answered": false, "why": why.name(), "note": note }));
        if ending {
            return not(Why::NotReady, ENDING_NOTE);
        }
        let Some(calls) = self.calls() else { return not(Why::NotReady, Why::NotReady.note()) };
        if let Some(why) = calls.refusal(&self.settings()?.calls, asked, crate::local_minute()) {
            return not(why, why.note());
        }
        let who = Who { id: me.id.clone(), name: me.name.clone(), title: me.title.clone() };
        let voice = employee_voice(me.voice.as_deref()).id;
        let live = match calls.ring(who, voice, about.into(), shown.into(), first.into()).await {
            Ok(live) => live,
            Err(why) => return not(why, why.note()),
        };
        let answer = self.join(run_id, live)?;
        match answer.await.unwrap_or(Answer::Not(Why::NotReady)) {
            Answer::Said { said, locked, note } => Ok(json!({ "answered": true, "said": said, "locked": locked, "note": note })),
            Answer::Not(why) => not(why, why.note()),
        }
    }

    /// Says `last` and ends `run_id`'s call. Answers once it is over, or once you said more and it goes on.
    pub async fn hang_up_tool(&self, run_id: &str, last: &str) -> Result<Value> {
        let ended = {
            let mut active = lock(&self.0.active);
            let a = active.get_mut(run_id).ok_or_else(|| AppError::invalid("this run has ended"))?;
            let line = a.call.line.as_ref().ok_or_else(|| AppError::invalid("You are not on a call."))?;
            if a.call.hanging_up.as_ref().is_some_and(|first| !first.is_closed()) {
                return Err(AppError::invalid("You are already hanging up. Your first hang_up says how the call ends."));
            }
            let (tell, ended) = oneshot::channel();
            let _ = line.send(Event::HangUp(last.trim().into()));
            a.call.hanging_up = Some(tell);
            ended
        };
        Ok(ended.await.unwrap_or_else(|_| json!({ "ended": true })))
    }

    /// Ties `live` to `run_id`, and answers with how it was picked up.
    fn join(&self, run_id: &str, live: Live) -> Result<oneshot::Receiver<Answer>> {
        let Live { events, mut actions } = live;
        lock(&self.0.active).get_mut(run_id).ok_or_else(|| AppError::invalid("this run has ended"))?.call.line = Some(events);
        let (tell, answer) = oneshot::channel();
        let (office, run_id, mut tell) = (self.clone(), run_id.to_string(), Some(tell));
        tokio::spawn(async move {
            while let Some(action) = actions.recv().await {
                match action {
                    Action::Answer(answer) => {
                        let _ = tell.take().map(|t| t.send(answer));
                    }
                    other => office.call_brings(&run_id, other),
                }
            }
            office.call_brings(&run_id, Action::Over(None));
        });
        Ok(answer)
    }

    /// Hands the run what came of its call: what you said, or that it is over.
    fn call_brings(&self, run_id: &str, action: Action) {
        let mut active = lock(&self.0.active);
        let Some(a) = active.get_mut(run_id) else { return };
        let hanging_up = match &action {
            Action::Stay { .. } | Action::Over(_) => a.call.hanging_up.take(),
            _ => None,
        };
        let steers = matches!(action, Action::Steer { .. });
        let (said, note) = match (action, hanging_up) {
            (Action::Over(news), hanging_up) => {
                a.call.line = None;
                a.call.unread.clear();
                // A tool nobody waits for any more leaves the news to the run.
                let heard = hanging_up.is_some_and(|tool| tool.send(json!({ "ended": true, "note": &news })).is_ok());
                a.call.news = if heard { None } else { news.or(a.call.news.take()) };
                return;
            }
            (Action::Stay { said, note }, Some(tool)) => return drop(tool.send(json!({ "ended": false, "said": said, "note": note }))),
            (Action::Stay { said, note } | Action::Steer { said, note }, _) => (said, note.map(|n| from_omega(&n))),
            _ => return,
        };
        let sent = a.submit(&said, Sent::Spoken { note: note.as_deref() });
        if let Some(RunEvent::User { id: Some(id), .. }) = sent.as_ref().filter(|_| steers) {
            a.call.unread.push(id.clone());
        }
        drop(active);
        if let Some(event) = sent {
            self.sink().run_events(run_id, &[event]);
        }
    }
}
