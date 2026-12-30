//! How a call goes: who is speaking, what was heard, and when it ends. Events go in and actions come out, with the time
//! handed in, so all of it is tested without sound, sockets or waiting.

use super::link::Out;
use super::room::{Doing, Ending, FromPhone, ToPhone, Who};
use super::sentences::Sentences;
use super::sound::{Cut, Made, Player};
use crate::log::log;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

/// How long a phone has to come into the room.
const REACH_WITHIN: Duration = Duration::from_secs(25);
/// How long it rings: under the half minute a phone behind its lock screen is sure to stay awake for.
const RING_FOR: Duration = Duration::from_secs(28);
/// How long a phone that dropped, or that has not started its sound, has to come back.
const BACK_WITHIN: Duration = Duration::from_secs(20);
/// How long nobody may speak before the call ends.
const QUIET_FOR: Duration = Duration::from_secs(60);
/// The longest call.
const TALK_FOR: Duration = Duration::from_secs(15 * 60);
/// How often the phone hears from this computer at least. It ends a call that has gone 30 s without a word from here, as
/// when the computer went to sleep.
const HERE_EVERY: Duration = Duration::from_secs(10);
/// An employee takes a second or two to answer, so a quick word is said for them this soon after your turn ends.
const QUICK_WORD_AFTER: Duration = Duration::from_millis(200);
pub(super) const AFTER_A_QUESTION: [&str; 3] = ["Let me see.", "Let me think.", "Hmm, let me see."];
pub(super) const AFTER_ANYTHING_ELSE: [&str; 3] = ["Okay.", "Right.", "Got it."];
pub(super) const AFTER_A_GOODBYE: &str = "All right.";
/// How long they may then be silent before `ONE_MOMENT` is said for them too, unless you said goodbye.
const FILL_AFTER: Duration = Duration::from_secs(3);
pub(super) const ONE_MOMENT: &str = "One moment.";
/// Said when the employee's run stops under a call.
const RUN_STOPPED: &str = "I have to go, I'll put it in your Inbox.";
/// Said when a call reaches `TALK_FOR`.
const TOO_LONG: &str = "We have been talking for fifteen minutes, so I have to go. I'll put the rest in your Inbox.";
/// What the employee is told then.
const TIME_UP: &str = "The call reached its fifteen minutes.";
/// Said when calls are turned off under a call, and what the employee is told then.
const GOING_OFF: &str = "Calls were just turned off, so I have to go. I'll put the rest in your Inbox.";
const TURNED_OFF: &str = "They turned calls off on this computer.";
/// What the employee is told when their run stops.
const RUN_ENDED: &str = "The run ended.";
/// The characters a second a voice speaks, for a cut sentence whose length is not known yet.
const CHARS_A_SECOND: f64 = 15.0;
/// A sentence heard this far counts as heard.
const AS_GOOD_AS_WHOLE: f64 = 0.9;

/// How an employee is to speak, sent with the first thing you say.
const HOW: &str = "You are on the phone with them now. Everything you write from here on is spoken aloud, and what they say next reaches you as their message. \
Talk as you would to a friend on the phone, one thing at a time: a single short everyday sentence, two at the very most, a question included, then end your turn so they can speak. They ask when they want more. No lists, links, headings or markdown. \
An “okay” or a “let me see” is said for you once they have finished, so begin with the answer itself. \
Their words are written down by ear, so a small word may be missing and 3:15 may read “three hundred fifteen”: when some make no sense, ask. \
Say a few words before you use a tool that takes a while, because a minute of silence ends the call. \
When they decide something, say it back in one sentence and wait for their yes before you act on it. \
Never read out a code, a password or a key. When it is settled, call hang_up with your last words.";
/// Added when the phone was answered locked: anyone may have picked it up.
const LOCKED: &str = "Their phone is locked, so anyone could have picked it up: do nothing that cannot be undone on the word of this call. Ask for that on a card instead.";
/// Added when the lock changed since.
const NOW_LOCKED: &str = "Their phone is locked now: from here on do nothing that cannot be undone on the word of this call. Ask for that on a card instead.";
const NOW_UNLOCKED: &str = "Their phone is unlocked now, so it is them.";
/// Added when you went on before you heard anything back, as after a breath in the middle of a sentence.
const TOGETHER: &str = "They have heard no answer to what they said before this, so take the two together.";
/// Added when you spoke as they worked, since what they write until your words reach them is not spoken.
const TOO_LATE: &str = "If you wrote an answer just before this, they did not hear it: say it again if it still matters.";
/// What an employee hears who hangs up on words they have not read.
const SAID_MORE: &str = "They said more, and it reaches you next. Answer that before you hang up.";
/// What an employee does once a call is over.
const AFTER: &str = "The call is over, and nothing you write is spoken any more. Do what you agreed on it now, then finish with your usual report.";

/// Why a call was not answered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Off,
    NoPhone,
    Quiet,
    Busy,
    Missed,
    Declined,
    NotReady,
    /// The phone has not said where to ring it.
    CantRing,
}

impl Why {
    /// Its name in the tool's answer.
    pub fn name(self) -> &'static str {
        match self {
            Why::Off => "off",
            Why::NoPhone => "no_phone",
            Why::Quiet => "quiet",
            Why::Busy => "busy",
            Why::Missed => "missed",
            Why::Declined => "declined",
            Why::NotReady => "not_ready",
            Why::CantRing => "cant_ring",
        }
    }

    /// What the employee does instead.
    pub fn note(self) -> &'static str {
        match self {
            Why::Off => "They have not turned calls on. Put it in their Inbox with notify if it is not there yet, and carry on. Do not try to call again in this run.",
            Why::NoPhone => "Their phone could not be reached. Put it in their Inbox with notify if it is not there yet, and carry on: they see it there.",
            Why::Quiet => "These are their quiet hours, so the phone did not ring. Put it in their Inbox with notify if it is not there yet, and carry on: they see it when they are back.",
            Why::Busy => "They are on another call. Put it in their Inbox with notify if it is not there yet, and carry on. Try once more in a few minutes only if it still cannot wait.",
            Why::Missed => "Nobody picked up. Put it in their Inbox with notify if it is not there yet, and carry on: the phone shows them they missed you. Do not ring again about this.",
            Why::Declined => "They declined the call, so they cannot talk now. Put it in their Inbox with notify if it is not there yet, and carry on. Do not ring again about this.",
            Why::NotReady => "Calls are not ready on this computer yet. Put it in their Inbox with notify if it is not there yet, and carry on.",
            Why::CantRing => "Their phone cannot ring yet: they have to open the OmegaStar app on it once and allow the microphone. Put it in their Inbox with notify if it is not there yet, and carry on. Tell them about the phone only if they asked for the call.",
        }
    }
}

/// The answer the `call` tool gives.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// They picked up, and this is the first thing they said: nothing when the call ended without a word from them.
    Said { said: String, locked: bool, note: String },
    /// It never came to a call.
    Not(Why),
}

/// What happened on the call.
#[derive(Debug)]
pub enum Event {
    /// The phone is in the room.
    Joined,
    /// It went away.
    Left,
    /// The room is closed to this computer: the phone was unlinked, or another computer took it.
    Shut,
    /// The phone could not be rung.
    NotRung(Why),
    Phone(FromPhone),
    /// You started to speak.
    Speaking,
    /// It was nothing after all.
    Nothing,
    /// You paused after these words, and may go on.
    Paused(String),
    Said(String),
    /// The voice made some of a sentence.
    Made(Made),
    /// The voice or the ear stopped working.
    Broken,
    /// The next of what you said has reached the employee.
    Taken,
    /// The employee wrote the next piece of a message.
    Delta(String),
    /// The message, whole.
    Text(String),
    /// The employee's turn is over, and they wait for you.
    TurnOver,
    /// The employee ends the call with these words.
    HangUp(String),
    /// The employee's run ended under the call.
    RunEnded,
    /// Calls were turned off.
    TurnedOff,
    /// Only the time has moved on.
    Tick,
}

/// What the call does about it.
#[derive(Debug, PartialEq)]
pub enum Action {
    Send(Out),
    /// Speak this as sentence `n`.
    Voice { n: u32, text: String },
    /// Stop speaking and forget the sentences not made yet.
    Hush,
    /// Answers the `call` tool.
    Answer(Answer),
    /// What you said, for the employee, with what they need to know about it.
    Steer { said: String, note: Option<String> },
    /// You went on talking when they wanted to hang up, so the call goes on.
    Stay { said: String, note: Option<String> },
    /// The call is over, and what the employee is told about it, when the tool's answer has not said so already.
    Over(Option<String>),
}

/// Where a call stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// No phone in the room yet.
    Calling { until: Instant },
    Ringing { until: Instant },
    /// Picked up, and the phone's sound is not running, or it dropped.
    Away { until: Instant },
    Talking,
    Over,
}

/// What the last words being spoken end the call for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Closing {
    /// The employee hangs up. You can still keep them on the line.
    HangUp,
    /// The run stopped, the call reached its longest, or calls were turned off: what the employee is told of it.
    MustGo(&'static str),
}

/// A sentence given to the voice.
struct Line {
    n: u32,
    text: String,
    /// Said for the employee to fill a silence, so it is no answer.
    filler: bool,
}

/// A call, from the first ring to the end.
pub struct Talk {
    call: String,
    who: Who,
    about: String,
    run: String,
    phase: Phase,
    out: Vec<Action>,
    player: Player,
    /// The last sentence's number.
    n: u32,
    /// The sentences given to the voice and not heard to their end.
    lines: VecDeque<Line>,
    /// Nothing is spoken now, because you are speaking or the phone is away. What there is to say is kept in `waiting`.
    held: bool,
    waiting: Vec<String>,
    /// The last words you heard of what was cut.
    last_heard: Option<String>,
    you_speak: bool,
    /// What you have said since you started, while you may only have paused.
    paused: Option<String>,
    writing: Sentences,
    /// How much of what you said has not reached the employee. Until it has, what they write is about something older, and
    /// is not spoken.
    unread: usize,
    /// Since when what you said has had no answer you could hear.
    unanswered: Option<Instant>,
    /// The employee's turn is running.
    working: bool,
    /// The `call` tool has its answer, so what the employee writes is spoken.
    told: bool,
    picked_up: bool,
    locked: bool,
    /// What the employee was last told of that.
    told_locked: bool,
    closing: Option<Closing>,
    /// What to say for the employee if they have not answered by then.
    fill: Option<(Instant, &'static str)>,
    /// How many quick words there were, so the next is another one.
    quick_words: usize,
    /// Since when nobody has spoken.
    quiet_from: Instant,
    /// When the call has to end, once you picked up.
    longest: Option<Instant>,
    /// What the phone's screen was last told, and when.
    doing: Option<(Doing, Instant)>,
}

impl Talk {
    /// `first` is spoken as soon as you pick up.
    pub fn new(call: String, who: Who, about: String, run: String, first: &str, now: Instant) -> Talk {
        let mut talk = Talk {
            call,
            who,
            about,
            run,
            phase: Phase::Calling { until: now + REACH_WITHIN },
            out: vec![],
            player: Player::default(),
            n: 0,
            lines: VecDeque::new(),
            held: false,
            waiting: vec![],
            last_heard: None,
            you_speak: false,
            paused: None,
            writing: Sentences::default(),
            unread: 0,
            unanswered: None,
            working: false,
            told: false,
            picked_up: false,
            locked: true,
            told_locked: true,
            closing: None,
            fill: None,
            quick_words: 0,
            quiet_from: now,
            longest: None,
            doing: None,
        };
        for sentence in Sentences::default().whole(first) {
            talk.say(sentence);
        }
        talk
    }

    /// Takes in what happened at `now`, and says what to do.
    pub fn on(&mut self, event: Event, now: Instant) -> Vec<Action> {
        if self.phase != Phase::Over {
            self.take(event, now);
        }
        if self.phase != Phase::Over {
            self.settle(now);
        }
        std::mem::take(&mut self.out)
    }

    /// When to come back with a `Tick`, if nothing happens before. `None` once the call is over.
    pub fn next_at(&self, now: Instant) -> Option<Instant> {
        match self.phase {
            Phase::Calling { until } | Phase::Ringing { until } | Phase::Away { until } => Some(until),
            Phase::Talking => {
                let quiet = (self.lines.is_empty() && !self.you_speak).then(|| self.quiet_from + QUIET_FOR);
                let here = self.doing.map(|(_, told)| told + HERE_EVERY);
                [self.player.next_at(now), self.fill.filter(|_| !self.held).map(|(at, _)| at), quiet, here, self.longest].into_iter().flatten().min()
            }
            Phase::Over => None,
        }
    }

    fn take(&mut self, event: Event, now: Instant) {
        match event {
            Event::Joined => match self.phase {
                Phase::Calling { .. } => {
                    self.phase = Phase::Ringing { until: now + RING_FOR };
                    self.ring();
                }
                Phase::Ringing { .. } => self.ring(),
                _ => {}
            },
            Event::Left => {
                if self.phase == Phase::Talking {
                    self.phase = Phase::Away { until: now + BACK_WITHIN };
                    self.hold(now);
                }
            }
            Event::Shut => {
                self.last_words(now);
                self.over(Ending::Failed, Why::NoPhone, "The line dropped, because their phone is not linked to this computer any more.");
            }
            Event::NotRung(why) => {
                // A phone that came by itself rings all the same.
                if matches!(self.phase, Phase::Calling { .. }) {
                    self.over(Ending::Failed, why, "");
                }
            }
            Event::Phone(message) => self.phone(message, now),
            Event::Speaking => {
                self.you_speak = true;
                if self.closing.is_none() {
                    self.hold(now);
                }
            }
            Event::Nothing => {
                self.you_speak = false;
                self.paused = None;
                self.quiet_from = now;
                self.release();
            }
            Event::Paused(said) => self.paused = Some(said),
            Event::Said(said) => self.said(said, now),
            Event::Made(made) => self.player.add(made),
            Event::Broken => {
                self.last_words(now);
                self.over(Ending::Failed, Why::NotReady, "The call broke off, because the voice on this computer stopped working.");
            }
            Event::Taken => self.unread = self.unread.saturating_sub(1),
            Event::Delta(piece) => {
                if self.told {
                    self.working = true;
                    let sentences = self.writing.piece(&piece);
                    self.wrote(sentences);
                }
            }
            Event::Text(message) => {
                if self.told {
                    self.working = true;
                    let sentences = self.writing.whole(&message);
                    self.wrote(sentences);
                }
            }
            Event::TurnOver => {
                self.working = self.unread > 0;
                self.writing = Sentences::default();
            }
            // It is ending already, for a reason they are told.
            Event::HangUp(_) if matches!(self.closing, Some(Closing::MustGo(_))) => {}
            Event::HangUp(last) => {
                if !self.told {
                    self.out.push(Action::Stay { said: String::new(), note: Some("Nobody has said anything yet, so there is no call to end.".into()) });
                } else if self.unread > 0 {
                    self.out.push(Action::Stay { said: String::new(), note: Some(SAID_MORE.into()) });
                } else {
                    self.close(Closing::HangUp, &last, now);
                }
            }
            Event::RunEnded => match self.phase {
                Phase::Talking => self.close(Closing::MustGo(RUN_ENDED), RUN_STOPPED, now),
                _ => self.over(Ending::Failed, Why::Missed, RUN_ENDED),
            },
            Event::TurnedOff => match self.phase {
                Phase::Talking if matches!(self.closing, Some(Closing::MustGo(_))) => {}
                Phase::Talking => {
                    self.hold(now);
                    self.waiting.clear();
                    self.close(Closing::MustGo(TURNED_OFF), GOING_OFF, now);
                    self.release();
                }
                _ => self.over(Ending::Failed, Why::Off, TURNED_OFF),
            },
            Event::Tick => {}
        }
    }

    /// A message about another call is passed over.
    fn phone(&mut self, message: FromPhone, now: Instant) {
        let ringing = matches!(self.phase, Phase::Calling { .. } | Phase::Ringing { .. });
        match message {
            FromPhone::Answer { call, locked } if call == self.call && ringing => {
                self.picked_up = true;
                self.locked = locked;
                self.phase = Phase::Away { until: now + BACK_WITHIN };
            }
            FromPhone::Ready { call } | FromPhone::Resume { call } if call == self.call && self.phase != Phase::Talking => {
                self.picked_up = true;
                self.phase = Phase::Talking;
                self.quiet_from = now;
                self.longest.get_or_insert(now + TALK_FOR);
                self.doing = None;
                self.release();
            }
            FromPhone::Decline { call } | FromPhone::Hangup { call } if call == self.call => {
                self.last_words(now);
                self.hold(now);
                self.over(Ending::Done, Why::Declined, "They hung up.");
            }
            FromPhone::Locked { locked } => self.locked = locked,
            _ => {}
        }
    }

    /// The call ends before your turn does: hands over what you had said by your last pause, the latest there are words for.
    fn last_words(&mut self, now: Instant) {
        if let Some(said) = self.paused.take() {
            self.said(said, now);
        }
    }

    /// Takes what you said to the employee, dropping what they had left to say.
    fn said(&mut self, said: String, now: Instant) {
        self.you_speak = false;
        self.paused = None;
        self.quiet_from = now;
        self.out.push(Action::Send(Out::Message(ToPhone::Heard { text: said.clone() })));
        if matches!(self.closing, Some(Closing::MustGo(_))) || (self.closing.is_some() && farewell(&said)) {
            return self.release();
        }
        let missed = self.writing.writing() || !self.waiting.is_empty();
        self.waiting.clear();
        let mut note: Vec<String> = vec![];
        match &self.last_heard {
            _ if self.unanswered.is_some() => note.push(TOGETHER.into()),
            Some(words) if missed => note.push(format!("They spoke over you. The last they heard was “{words}”. Say again only what still matters.")),
            None if missed => note.push("They spoke before they heard your last words. Say them again only if they still matter.".into()),
            _ if self.working => note.push(TOO_LATE.into()),
            _ => {}
        }
        self.unanswered = Some(now);
        if std::mem::replace(&mut self.told_locked, self.locked) != self.locked && self.told {
            note.push(if self.locked { NOW_LOCKED } else { NOW_UNLOCKED }.into());
        }
        self.release();
        self.fill = Some(match quick_word(&said, self.quick_words) {
            Some(words) => (now + QUICK_WORD_AFTER, words),
            None => (now + FILL_AFTER, ONE_MOMENT),
        });
        self.working = true;
        let stay = self.closing.take().is_some();
        if !std::mem::replace(&mut self.told, true) {
            note.push(HOW.into());
            if self.locked {
                note.push(LOCKED.into());
            }
            return self.out.push(Action::Answer(Answer::Said { said, locked: self.locked, note: note.join(" ") }));
        }
        let note = (!note.is_empty()).then(|| note.join(" "));
        self.out.push(if stay {
            Action::Stay { said, note }
        } else {
            self.unread += 1;
            Action::Steer { said, note }
        });
    }

    /// Speaks what the employee wrote, unless it is about something older or the call is ending.
    fn wrote(&mut self, sentences: Vec<String>) {
        if self.unread == 0 && self.closing.is_none() {
            sentences.into_iter().for_each(|s| self.say(s));
        }
    }

    /// Speaks `sentence` after what is being spoken, once nothing holds it.
    fn say(&mut self, sentence: String) {
        self.fill = None;
        if self.held {
            return self.waiting.push(sentence);
        }
        self.voice(sentence, false);
    }

    fn voice(&mut self, text: String, filler: bool) {
        self.n += 1;
        self.lines.push_back(Line { n: self.n, text: text.clone(), filler });
        self.out.push(Action::Voice { n: self.n, text });
    }

    /// Stops speaking at once, and keeps what was not heard, from the start of the sentence that was cut.
    fn hold(&mut self, now: Instant) {
        if std::mem::replace(&mut self.held, true) || self.lines.is_empty() {
            return;
        }
        self.out.push(Action::Hush);
        if let Some(cut) = self.player.cut(now) {
            self.out.push(Action::Send(Out::Message(ToPhone::Flush)));
            let (share, words) = heard_of(&self.lines[0].text, cut);
            self.last_heard = (!words.is_empty() && !self.lines[0].filler).then_some(words);
            if share >= AS_GOOD_AS_WHOLE {
                self.lines.pop_front();
            }
        }
        self.waiting = self.lines.drain(..).filter(|line| !line.filler).map(|line| line.text).collect();
    }

    /// Goes on speaking, once you are not and the phone is there.
    fn release(&mut self) {
        if self.you_speak || self.phase != Phase::Talking {
            return;
        }
        self.held = false;
        self.last_heard = None;
        for sentence in std::mem::take(&mut self.waiting) {
            self.say(sentence);
        }
    }

    /// Says `last`, and ends the call once it was heard. One that must go ends soon even if it never is.
    fn close(&mut self, closing: Closing, last: &str, now: Instant) {
        self.closing = Some(closing);
        if matches!(closing, Closing::MustGo(_)) {
            self.longest = Some(now + BACK_WITHIN);
        }
        for sentence in Sentences::default().whole(last) {
            self.say(sentence);
        }
        self.fill = None;
    }

    fn ring(&mut self) {
        let ring = ToPhone::Ring { call: self.call.clone(), who: self.who.clone(), about: self.about.clone(), run: self.run.clone() };
        self.out.push(Action::Send(Out::Message(ring)));
    }

    /// Ends the call. `why` is for one nobody picked up, and `reason` tells the employee of one that was.
    fn over(&mut self, ending: Ending, why: Why, reason: &str) {
        self.phase = Phase::Over;
        self.out.push(Action::Hush);
        self.out.push(Action::Send(Out::Message(ToPhone::End { call: self.call.clone(), why: ending })));
        if self.told {
            let heard = self.last_heard.as_ref().map(|words| format!(" The last they heard was “{words}”.")).unwrap_or_default();
            return self.out.push(Action::Over(Some(format!("{reason}{heard} {AFTER}"))));
        }
        self.out.push(Action::Answer(match self.picked_up {
            true => Answer::Said { said: String::new(), locked: self.locked, note: format!("{reason} They picked up and said nothing. {AFTER}") },
            false => Answer::Not(why),
        }));
        self.out.push(Action::Over(None));
    }

    /// Does what is due by `now`.
    fn settle(&mut self, now: Instant) {
        match self.phase {
            Phase::Calling { until } if now >= until => return self.over(Ending::Missed, Why::NoPhone, ""),
            Phase::Ringing { until } if now >= until => return self.over(Ending::Missed, Why::Missed, ""),
            Phase::Away { until } if now >= until => return self.over(Ending::Failed, Why::NoPhone, "The line dropped, and their phone did not come back."),
            Phase::Talking => {}
            _ => return,
        }
        while self.player.heard(now).is_some() {
            self.lines.pop_front();
            self.quiet_from = now;
        }
        if self.longest.is_some_and(|at| now >= at) {
            if let Some(Closing::MustGo(reason)) = self.closing {
                return self.over(Ending::Done, Why::Missed, reason);
            }
            self.waiting.clear();
            self.close(Closing::MustGo(TIME_UP), TOO_LONG, now);
        }
        if let Some((_, words)) = self.fill.take_if(|(at, _)| now >= *at && !self.held) {
            if words != ONE_MOMENT {
                self.quick_words += 1;
                self.fill = (words != AFTER_A_GOODBYE).then_some((now + FILL_AFTER, ONE_MOMENT));
            }
            self.voice(words.into(), true);
        }
        if self.lines.is_empty() && self.waiting.is_empty() && !self.you_speak {
            if let Some(closing) = self.closing {
                let reason = match closing {
                    Closing::HangUp => "You hung up.",
                    Closing::MustGo(reason) => reason,
                };
                return self.over(Ending::Done, Why::Missed, reason);
            }
            if now >= self.quiet_from + QUIET_FOR {
                return self.over(Ending::Done, Why::Missed, "Nobody spoke for a minute, so the call ended.");
            }
        }
        while let Some(play) = self.player.play(now) {
            if let Some(line) = play.starts.and_then(|n| self.lines.iter().find(|line| line.n == n)) {
                self.out.push(Action::Send(Out::Message(ToPhone::Say { n: line.n, text: line.text.clone() })));
                if let Some(since) = self.unanswered {
                    log!("call: {} {} ms after their words", if line.filler { "a quick word" } else { "the answer" }, (now - since).as_millis());
                    self.unanswered = self.unanswered.filter(|_| line.filler);
                }
            }
            self.out.push(Action::Send(Out::Sound(play.sound)));
        }
        let doing = match () {
            _ if self.you_speak => Doing::Listening,
            _ if !self.lines.is_empty() => Doing::Speaking,
            _ if self.working => Doing::Thinking,
            _ => Doing::Listening,
        };
        if self.doing.is_none_or(|(was, told)| was != doing || now >= told + HERE_EVERY) {
            self.doing = Some((doing, now));
            self.out.push(Action::Send(Out::Message(ToPhone::Now { is: doing })));
        }
    }
}

/// The share of `sentence` heard when it was cut, and about which words those were.
fn heard_of(sentence: &str, cut: Cut) -> (f64, String) {
    let length = sentence.chars().count().max(1) as f64;
    let whole = cut.of.map_or(length / CHARS_A_SECOND, |of| of.as_secs_f64());
    let share = if whole > 0.0 { (cut.heard.as_secs_f64() / whole).min(1.0) } else { 1.0 };
    let mut left = share * length + 1.0;
    let words: Vec<&str> = sentence
        .split_whitespace()
        .take_while(|word| {
            left -= word.chars().count() as f64 + 1.0;
            left >= 0.0
        })
        .collect();
    (share, words.join(" "))
}

/// What is said for the employee once your turn ends, the `nth` time. Nothing after a greeting, which wants its own answer.
fn quick_word(said: &str, nth: usize) -> Option<&'static str> {
    const GREETINGS: [&str; 6] = ["hello", "hi", "hey", "how are you", "can you hear me", "are you there"];
    let said = said.trim().to_lowercase();
    let words: Vec<&str> = said.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let phrase = format!(" {} ", words.join(" "));
    if words.len() <= 6 && GREETINGS.iter().any(|g| phrase.contains(&format!(" {g} "))) {
        return None;
    }
    if matches!(words.last(), Some(&("bye" | "goodbye"))) {
        return Some(AFTER_A_GOODBYE);
    }
    let choices = if said.ends_with('?') { AFTER_A_QUESTION } else { AFTER_ANYTHING_ELSE };
    Some(choices[nth % choices.len()])
}

/// Whether `said` is only a goodbye, so a call that is ending may end.
fn farewell(said: &str) -> bool {
    const POLITE: [&str; 24] = [
        "ok", "okay", "alright", "right", "great", "good", "perfect", "cool", "nice", "yes", "yeah", "yep", "thanks", "thank", "you", "cheers", "see", "ya", "later",
        "talk", "soon", "night", "to", "too",
    ];
    let words: Vec<String> = said.split_whitespace().map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()).filter(|w| !w.is_empty()).collect();
    let bye = |w: &String| w == "bye" || w == "goodbye";
    words.iter().all(|w| bye(w) || POLITE.contains(&w.as_str())) || (words.len() <= 5 && words.last().is_some_and(bye))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKET_MS: u64 = 20;
    /// How long the test voice takes for a character.
    const CHAR_MS: u64 = 60;

    /// A call with a voice that makes each sentence at once, and a clock the test moves.
    struct Stage {
        talk: Talk,
        t0: Instant,
        now: Instant,
        /// What the call did, with when, leaving out sound and the screen's state.
        log: Vec<(u64, Action)>,
    }

    impl Stage {
        /// A call that has just started, about to say `first`.
        fn new(first: &str) -> Stage {
            let t0 = Instant::now();
            let who = Who { id: "e1".into(), name: "Ada".into(), title: "Shop manager".into() };
            Stage { talk: Talk::new("c1".into(), who, "The sale".into(), "r1".into(), first, t0), t0, now: t0, log: vec![] }
        }

        /// A call picked up, with `first` heard and answered with `said`.
        fn answered(first: &str, said: &str) -> Stage {
            let mut s = Stage::new(first);
            s.event(Event::Joined);
            s.phone(FromPhone::Answer { call: "c1".into(), locked: true });
            s.phone(FromPhone::Ready { call: "c1".into() });
            s.wait(2_000);
            s.event(Event::Speaking);
            s.wait(500);
            s.event(Event::Said(said.into()));
            s
        }

        fn ms(&self) -> u64 {
            (self.now - self.t0).as_millis() as u64
        }

        fn event(&mut self, event: Event) {
            let mut events = VecDeque::from([event]);
            while let Some(event) = events.pop_front() {
                for action in self.talk.on(event, self.now) {
                    if let Action::Voice { n, text } = &action {
                        let packets = text.chars().count() as u64 * CHAR_MS / PACKET_MS;
                        events.extend((0..packets).map(|_| Event::Made(Made::Packet { n: *n, packet: vec![0] })));
                        events.push_back(Event::Made(Made::Whole { n: *n }));
                    }
                    if matches!(action, Action::Hush) {
                        events.clear();
                    }
                    if !matches!(action, Action::Send(Out::Sound(_) | Out::Message(ToPhone::Now { .. }))) {
                        self.log.push((self.ms(), action));
                    }
                }
            }
        }

        fn phone(&mut self, message: FromPhone) {
            self.event(Event::Phone(message));
        }

        /// Lets `ms` pass, doing what comes due.
        fn wait(&mut self, ms: u64) {
            let until = self.now + Duration::from_millis(ms);
            while let Some(at) = self.talk.next_at(self.now).filter(|at| *at <= until) {
                self.now = at.max(self.now);
                self.event(Event::Tick);
            }
            self.now = until;
        }

        /// The sentences the phone started to hear, in order.
        fn spoken(&self) -> Vec<&str> {
            self.log.iter().filter_map(|(_, a)| if let Action::Send(Out::Message(ToPhone::Say { text, .. })) = a { Some(text.as_str()) } else { None }).collect()
        }

        /// The first thing it did that `is` takes, and when.
        fn find(&self, is: impl Fn(&Action) -> bool) -> (u64, &Action) {
            self.log.iter().find(|(_, a)| is(a)).map(|(at, a)| (*at, a)).unwrap_or_else(|| panic!("not there: {:#?}", self.log))
        }

        /// What the employee was told of your words, with the notes.
        fn steered(&self) -> Vec<(&str, Option<&str>)> {
            self.log.iter().filter_map(|(_, a)| if let Action::Steer { said, note } = a { Some((said.as_str(), note.as_deref())) } else { None }).collect()
        }

        /// How the call ended, and when.
        fn ended(&self) -> (u64, Option<&str>) {
            let (at, Action::Over(told)) = self.find(|a| matches!(a, Action::Over(_))) else { unreachable!() };
            (at, told.as_deref())
        }

        /// The `call` tool's answer.
        fn answer(&self) -> &Answer {
            let (_, Action::Answer(answer)) = self.find(|a| matches!(a, Action::Answer(_))) else { unreachable!() };
            answer
        }

        fn end(&self) -> Ending {
            let (_, Action::Send(Out::Message(ToPhone::End { why, .. }))) = self.find(|a| matches!(a, Action::Send(Out::Message(ToPhone::End { .. })))) else { unreachable!() };
            *why
        }
    }

    #[test]
    fn a_call_rings_speaks_first_and_answers_the_tool_with_your_first_words() {
        let mut s = Stage::answered("Hi, it is Ada. The sale ends soon.", "Pause it");
        assert_eq!(s.find(|a| matches!(a, Action::Send(Out::Message(ToPhone::Ring { .. })))).0, 0);
        assert_eq!(s.spoken(), ["Hi, it is Ada.", "The sale ends soon."]);
        let Answer::Said { said, locked, note } = s.answer().clone() else { panic!() };
        assert_eq!((said.as_str(), locked), ("Pause it", true));
        assert!(note.contains("Everything you write from here on is spoken"), "{note}");
        assert!(note.contains("locked"), "{note}");

        for piece in ["I will ", "pause it. Shall", " I also email them?"] {
            s.event(Event::Delta(piece.into()));
        }
        s.event(Event::Text("I will pause it. Shall I also email them?".into()));
        s.event(Event::TurnOver);
        s.wait(5_000);
        assert_eq!(s.spoken()[2..], ["I will pause it.", "Shall I also email them?"], "each once");
        s.event(Event::Speaking);
        s.event(Event::Said("Yes".into()));
        assert_eq!(s.steered(), [("Yes", None)]);
    }

    #[test]
    fn a_phone_that_does_not_come_in_time_is_not_there_and_one_that_rings_out_was_missed() {
        let mut s = Stage::new("Hi.");
        s.wait(60_000);
        assert_eq!((s.answer(), s.ended().0, s.end()), (&Answer::Not(Why::NoPhone), 25_000, Ending::Missed));

        let mut s = Stage::new("Hi.");
        s.wait(3_000);
        s.event(Event::Joined);
        s.wait(60_000);
        assert_eq!((s.answer(), s.ended().0, s.end()), (&Answer::Not(Why::Missed), 31_000, Ending::Missed));
        assert!(s.spoken().is_empty());

        let mut s = Stage::new("Hi.");
        s.event(Event::Joined);
        s.phone(FromPhone::Decline { call: "another".into() });
        assert!(s.talk.next_at(s.now).is_some(), "a word about another call changes nothing");
        s.phone(FromPhone::Decline { call: "c1".into() });
        assert_eq!((s.answer(), s.talk.next_at(s.now)), (&Answer::Not(Why::Declined), None));
    }

    #[test]
    fn a_phone_that_cannot_be_rung_ends_the_call_at_once_unless_it_came_by_itself() {
        let mut s = Stage::new("Hi.");
        s.wait(300);
        s.event(Event::NotRung(Why::CantRing));
        assert_eq!((s.answer(), s.ended().0, s.end()), (&Answer::Not(Why::CantRing), 300, Ending::Failed));

        let mut s = Stage::new("Hi.");
        s.event(Event::Joined);
        s.event(Event::NotRung(Why::NoPhone));
        s.phone(FromPhone::Decline { call: "c1".into() });
        assert_eq!(s.answer(), &Answer::Not(Why::Declined), "it rang all the same");
    }

    #[test]
    fn speaking_over_them_stops_the_sound_and_says_what_was_heard() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::Text("Two orders came in twice this morning from the same shop. I can refund one of them.".into()));
        s.event(Event::TurnOver);
        s.wait(1_500);
        let before = s.log.len();
        s.event(Event::Speaking);
        assert!(matches!(&s.log[before..], [(_, Action::Hush), (_, Action::Send(Out::Message(ToPhone::Flush)))]), "{:?}", &s.log[before..]);
        s.wait(800);
        s.event(Event::Said("Which shop".into()));
        let (said, note) = s.steered()[0];
        assert_eq!(said, "Which shop");
        assert!(note.unwrap().contains("The last they heard was “Two orders came in”."), "{note:?}");
        s.wait(4_000);
        assert!(!s.spoken().contains(&"I can refund one of them."), "the rest is dropped: {:?}", s.spoken());
    }

    #[test]
    fn the_phone_keeps_hearing_from_this_computer_however_long_you_talk() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::Speaking);
        for _ in 0..3 {
            s.now = s.talk.next_at(s.now).unwrap();
            assert_eq!(s.talk.on(Event::Tick, s.now), [Action::Send(Out::Message(ToPhone::Now { is: Doing::Listening }))]);
        }
        assert!(s.ms() <= 33_000, "{}", s.ms());
    }

    #[test]
    fn a_cough_or_a_mm_hm_lets_them_go_on_from_the_cut_sentence() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::Text("It is about the sale. Two orders came in twice this morning. I can refund one.".into()));
        s.event(Event::TurnOver);
        s.wait(2_600);
        s.event(Event::Speaking);
        s.wait(600);
        s.event(Event::Nothing);
        s.wait(8_000);
        assert_eq!(s.spoken()[1..], ["It is about the sale.", "Two orders came in twice this morning.", "Two orders came in twice this morning.", "I can refund one."]);
        assert!(s.steered().is_empty());
    }

    #[test]
    fn what_they_were_still_writing_when_you_spoke_over_them_is_not_spoken() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::Delta("There are three ways to fix it. The first".into()));
        s.wait(500);
        s.event(Event::Speaking);
        s.event(Event::Said("Stop".into()));
        s.event(Event::Delta(" is to refund them. The second is to wait.".into()));
        s.event(Event::Text("There are three ways to fix it. The first is to refund them. The second is to wait.".into()));
        s.event(Event::Taken);
        s.event(Event::Text("All right, I stopped.".into()));
        s.event(Event::TurnOver);
        s.wait(5_000);
        assert_eq!(s.spoken()[1..], ["There are three ways to fix it.", "All right, I stopped."]);
    }

    #[test]
    fn a_quick_word_answers_you_at_once_and_a_longer_silence_is_filled_once_more() {
        let mut s = Stage::answered("Hi.", "What did it cost?");
        let asked = s.ms();
        s.wait(20_000);
        assert_eq!(s.spoken(), ["Hi.", "Let me see.", ONE_MOMENT]);
        let at = |words: &str| s.find(|a| matches!(a, Action::Voice { text, .. } if text == words)).0 - asked;
        assert_eq!((at("Let me see."), at(ONE_MOMENT)), (200, 3_200));
        s.event(Event::Text("Forty dollars.".into()));
        s.event(Event::TurnOver);
        s.wait(3_000);
        assert_eq!(s.spoken()[3..], ["Forty dollars."]);

        s.event(Event::Speaking);
        s.event(Event::Said("That is fine.".into()));
        s.event(Event::Taken);
        s.wait(1_000);
        s.event(Event::Text("Good.".into()));
        s.wait(10_000);
        assert_eq!(s.spoken()[4..], ["Right.", "Good."], "another word each time, and no more once they answered");
    }

    #[test]
    fn a_goodbye_is_never_told_to_wait() {
        let mut s = Stage::answered("Hi.", "Thanks, bye.");
        s.wait(20_000);
        assert_eq!(s.spoken(), ["Hi.", AFTER_A_GOODBYE]);
    }

    #[test]
    fn a_greeting_gets_no_quick_word_and_a_goodbye_its_own() {
        for said in ["Hello?", "Hi Ada, how are you?", "Can you hear me?"] {
            assert_eq!(quick_word(said, 0), None, "{said}");
        }
        for said in ["Thanks, bye.", "No, leave it for now. Goodbye."] {
            assert_eq!(quick_word(said, 0), Some(AFTER_A_GOODBYE), "{said}");
        }
        assert_eq!(quick_word("Yes.", 0), Some("Okay."));
        assert_eq!(quick_word("Say hello to the new shop and tell them we open at nine.", 1), Some("Right."));
        assert_eq!(quick_word("Which one?", 4), Some("Let me think."));
    }

    #[test]
    fn going_on_after_a_breath_gets_one_answer_to_all_of_it() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::Text("Which day?".into()));
        s.event(Event::TurnOver);
        s.wait(2_000);
        s.event(Event::Speaking);
        s.event(Event::Said("I think Tuesday".into()));
        s.wait(400);
        s.event(Event::Speaking);
        assert!(s.talk.next_at(s.now).is_none_or(|at| at > s.now), "nothing comes due while they speak");
        s.wait(5_000);
        s.event(Event::Taken);
        s.event(Event::Text("Tuesday it is.".into()));
        s.event(Event::Said("but not before noon".into()));
        s.event(Event::Text("I will book the morning.".into()));
        s.event(Event::TurnOver);
        s.event(Event::Taken);
        s.event(Event::Text("Tuesday afternoon, then.".into()));
        s.event(Event::TurnOver);
        s.wait(5_000);
        assert_eq!(s.steered(), [("I think Tuesday", None), ("but not before noon", Some(TOGETHER))], "a quick word is no answer");
        assert_eq!(s.spoken()[1..], ["Which day?", "Okay.", "Tuesday afternoon, then."]);
    }

    #[test]
    fn hanging_up_says_the_last_words_first_and_waits_when_you_say_more() {
        let mut s = Stage::answered("Hi.", "Pause it");
        s.event(Event::HangUp("I will pause it now. Bye.".into()));
        s.event(Event::Speaking);
        s.event(Event::Said("Okay, thanks, bye".into()));
        s.wait(5_000);
        assert_eq!(s.spoken()[1..], ["I will pause it now.", "Bye."]);
        assert!(s.ended().1.unwrap().starts_with("You hung up."), "{:?}", s.ended());
        assert_eq!(s.end(), Ending::Done);

        let mut s = Stage::answered("Hi.", "Pause it");
        s.event(Event::HangUp("I will pause it now. Bye.".into()));
        s.wait(500);
        s.event(Event::Speaking);
        s.event(Event::Said("Wait, what about the emails".into()));
        assert!(matches!(s.log.last(), Some((_, Action::Stay { said, .. })) if said == "Wait, what about the emails"), "{:?}", s.log.last());
        s.event(Event::Text("They stay on.".into()));
        s.event(Event::TurnOver);
        s.wait(3_000);
        assert_eq!(s.spoken().last(), Some(&"They stay on."), "the call goes on");
    }

    #[test]
    fn they_do_not_hang_up_on_words_they_have_not_read() {
        let mut s = Stage::answered("Hi.", "Pause it");
        s.event(Event::Text("Paused. Anything else?".into()));
        s.event(Event::TurnOver);
        s.wait(3_000);
        s.event(Event::Speaking);
        s.event(Event::Said("That is all.".into()));
        s.event(Event::Taken);
        s.event(Event::Speaking);
        s.event(Event::Said("Oh, and the emails.".into()));
        s.event(Event::HangUp("Bye.".into()));
        assert_eq!(s.log.last().map(|(_, a)| a), Some(&Action::Stay { said: String::new(), note: Some(SAID_MORE.into()) }));
        s.event(Event::Taken);
        s.event(Event::HangUp("They are paused too. Bye.".into()));
        s.wait(5_000);
        assert_eq!(s.spoken()[3..], ["They are paused too.", "Bye."]);
        assert_eq!(s.end(), Ending::Done);
    }

    #[test]
    fn an_answer_that_came_too_late_to_be_spoken_is_asked_for_again() {
        let mut s = Stage::answered("Hi.", "What did it cost?");
        s.event(Event::Text("Let me look.".into()));
        s.wait(3_000);
        s.event(Event::Speaking);
        s.event(Event::Said("Thanks.".into()));
        s.event(Event::Text("Forty dollars.".into()));
        s.event(Event::Speaking);
        s.event(Event::Said("And who paid?".into()));
        s.event(Event::Taken);
        s.event(Event::Text("You are welcome.".into()));
        s.event(Event::Taken);
        s.event(Event::Text("Forty dollars, and Sam paid.".into()));
        s.event(Event::TurnOver);
        s.wait(5_000);
        assert_eq!(s.steered(), [("Thanks.", Some(TOO_LATE)), ("And who paid?", Some(TOGETHER))]);
        assert_eq!(s.spoken()[1..], ["Let me look.", "Forty dollars, and Sam paid."], "nothing until they have read all of it");
    }

    #[test]
    fn your_hanging_up_tells_them_the_last_words_you_heard() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::Text("Two orders came in twice this morning from the same shop.".into()));
        s.wait(1_500);
        s.phone(FromPhone::Hangup { call: "c1".into() });
        let told = s.ended().1.unwrap();
        assert!(told.starts_with("They hung up. The last they heard was “Two orders came in”."), "{told}");
        assert!(told.contains("finish with your usual report"), "{told}");

        let mut s = Stage::new("Hi, it is Ada.");
        s.event(Event::Joined);
        s.phone(FromPhone::Answer { call: "c1".into(), locked: false });
        s.phone(FromPhone::Ready { call: "c1".into() });
        s.wait(300);
        s.phone(FromPhone::Hangup { call: "c1".into() });
        assert!(matches!(s.answer(), Answer::Said { said, locked: false, note } if said.is_empty() && note.contains("said nothing")), "{:?}", s.answer());
        assert_eq!(s.ended().1, None, "the tool's answer said it");
    }

    #[test]
    fn a_call_that_ends_before_your_turn_does_still_hands_over_your_words() {
        let ends = [Event::Phone(FromPhone::Hangup { call: "c1".into() }), Event::Shut, Event::Broken];
        for end in ends {
            let mut s = Stage::answered("Hi.", "Go on");
            s.event(Event::Text("Shall I ship both?".into()));
            s.event(Event::TurnOver);
            s.wait(3_000);
            s.event(Event::Speaking);
            s.event(Event::Paused("Yes".into()));
            s.wait(1_500);
            assert!(s.steered().is_empty(), "you may go on");
            s.event(Event::Paused("Yes, ship them.".into()));
            s.wait(500);
            s.event(end);
            assert_eq!(s.steered(), [("Yes, ship them.", None)]);
            assert!(matches!(s.log.last(), Some((_, Action::Over(Some(_))))), "and then that it is over: {:?}", s.log.last());
        }

        let mut s = Stage::answered("Hi.", "Go on");
        for heard in [Event::Speaking, Event::Paused("Yes".into()), Event::Said("Yes".into()), Event::Speaking, Event::Paused("Hm, m".into()), Event::Nothing] {
            s.event(heard);
        }
        s.phone(FromPhone::Hangup { call: "c1".into() });
        assert_eq!(s.steered().len(), 1, "never twice, and no words that were none");
    }

    #[test]
    fn a_dropped_line_waits_twenty_seconds_and_goes_on_where_it_was() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::Text("Two orders came in twice this morning. I can refund one.".into()));
        s.event(Event::TurnOver);
        s.wait(1_000);
        s.event(Event::Left);
        s.wait(15_000);
        s.event(Event::Joined);
        s.phone(FromPhone::Resume { call: "c1".into() });
        s.wait(6_000);
        assert_eq!(s.spoken()[1..], ["Two orders came in twice this morning.", "Two orders came in twice this morning.", "I can refund one."]);

        s.event(Event::Left);
        let left = s.ms();
        s.wait(60_000);
        let (at, told) = s.ended();
        assert_eq!((at - left, s.end()), (20_000, Ending::Failed));
        assert!(told.unwrap().starts_with("The line dropped"), "{told:?}");
    }

    #[test]
    fn a_minute_with_nobody_speaking_or_fifteen_minutes_of_talk_ends_it() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::Text("Done.".into()));
        s.event(Event::TurnOver);
        s.wait(200_000);
        let (at, told) = s.ended();
        assert!((60_000..65_000).contains(&at), "{at}");
        assert!(told.unwrap().starts_with("Nobody spoke for a minute"), "{told:?}");

        let mut s = Stage::answered("Hi.", "Go on");
        for _ in 0..40 {
            s.event(Event::Text("Still going.".into()));
            s.event(Event::TurnOver);
            s.wait(30_000);
        }
        let (at, told) = s.ended();
        assert!((900_000..925_000).contains(&at), "{at}");
        assert!(told.unwrap().starts_with(TIME_UP), "{told:?}");
        assert!(s.spoken().iter().any(|t| t.contains("fifteen minutes")), "{:?}", s.spoken());
    }

    #[test]
    fn a_run_that_stops_says_so_and_ends_the_call() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::RunEnded);
        s.wait(10_000);
        assert_eq!(s.spoken()[1..], [RUN_STOPPED]);
        assert!(s.ended().1.unwrap().starts_with(RUN_ENDED), "{:?}", s.ended());
        assert_eq!(s.talk.next_at(s.now), None);

        let mut s = Stage::new("Hi.");
        s.event(Event::Joined);
        s.event(Event::RunEnded);
        assert_eq!((s.end(), s.talk.next_at(s.now)), (Ending::Failed, None), "it stops ringing");
    }

    #[test]
    fn turning_calls_off_says_so_and_ends_the_call() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.event(Event::Text("The first one is ready. The second one is late. The third one is lost.".into()));
        s.wait(500);
        s.event(Event::TurnedOff);
        s.event(Event::TurnedOff);
        s.event(Event::HangUp("Talk soon.".into()));
        s.wait(10_000);
        assert_eq!(s.spoken()[1..], ["The first one is ready.", "Calls were just turned off, so I have to go.", "I'll put the rest in your Inbox."]);
        assert!(s.ended().0 < 12_000 && s.ended().1.unwrap().starts_with(TURNED_OFF), "{:?}", s.ended());
        assert_eq!((s.end(), s.talk.next_at(s.now)), (Ending::Done, None));

        let mut s = Stage::new("Hi.");
        s.event(Event::Joined);
        s.event(Event::TurnedOff);
        assert_eq!((s.answer(), s.end(), s.talk.next_at(s.now)), (&Answer::Not(Why::Off), Ending::Failed, None), "it stops ringing");
    }

    #[test]
    fn a_change_of_the_lock_is_told_with_your_next_words() {
        let mut s = Stage::answered("Hi.", "Go on");
        s.phone(FromPhone::Locked { locked: false });
        s.event(Event::Text("Shall I send it?".into()));
        s.event(Event::TurnOver);
        s.wait(3_000);
        s.event(Event::Speaking);
        s.event(Event::Said("Yes".into()));
        s.phone(FromPhone::Locked { locked: true });
        s.event(Event::Speaking);
        s.event(Event::Said("And the other one".into()));
        s.event(Event::Speaking);
        s.event(Event::Said("Please".into()));
        assert_eq!(s.steered(), [("Yes", Some(NOW_UNLOCKED)), ("And the other one", Some(format!("{TOGETHER} {NOW_LOCKED}").as_str())), ("Please", Some(TOGETHER))]);
    }

    #[test]
    fn only_a_plain_goodbye_lets_a_call_end() {
        for bye in ["Bye", "Okay, thanks, bye.", "Great, talk to you later", "Thank you", "Good night", "All good, bye"] {
            assert!(farewell(bye), "{bye}");
        }
        for more in ["Okay, but email them first", "Wait", "No", "Before you go say goodbye to the old page too"] {
            assert!(!farewell(more), "{more}");
        }
    }
}
