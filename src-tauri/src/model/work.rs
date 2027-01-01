//! Pieces of work that outlive the runs that do them.

use super::*;
use serde::{Deserialize, Serialize};

/// A piece of work an employee tracks across runs (`track_work`). Runs and checks attach to it (`Run::work`,
/// `Check::work`); who holds what and what it waits on are read from them, never stored here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Work {
    pub id: String,
    /// At most `WORK_TITLE_CHARS` characters.
    pub title: String,
    /// The employee who answers for it: only they rename, pass on or close it.
    pub owner: String,
    pub state: WorkState,
    pub created_at: Ts,
    /// The run that started it.
    pub run_id: String,
    #[serde(default)]
    pub closed_at: Option<Ts>,
    /// What came of it, in a sentence or two, once closed.
    #[serde(default)]
    pub result: Option<String>,
    /// The run that closed it (`work_done`), whose end tells the conversation it began in. None while open, when its
    /// owner was let go, and on pieces closed before this was kept.
    #[serde(default)]
    pub closed_in: Option<String>,
    /// When you were asked what to do with it, because it had stopped or stood still, or when you said to leave it. Not
    /// asked again until it moves, or `ask_after` has passed once you answered. An older build kept it as `stillTold`,
    /// when it only told you (`Store::carry_still_told`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_at: Option<Ts>,
    /// The run holding the card that asks it, until you answer it or the piece moves by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_on: Option<String>,
    /// The chat that card was put in was settled, so an answer that starts no run settles it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub was_settled: bool,
    /// That card says a run on it broke, which a routine that keeps it going does not make up for. One that asks because
    /// it stood still goes once such a routine is on (`work_lines::settle_asks`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked_broken: bool,
    /// You are not asked about it before then: a day after you said to pick it up, a week after you parked it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_after: Option<Ts>,
    /// You parked it, which is why `ask_after` is set. Only an older card offered Park.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parked: bool,
    /// The routines you turned off when you stopped it (`work_lines::stop_piece`), turned on again if you open it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stopped_routines: Vec<String>,
    /// The plan agreed in a chat started it, rather than its owner, so it closes with the plan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_plan: bool,
}

impl Work {
    /// A piece of work titled `title`, begun in run `run_id` by `owner`.
    pub fn new(title: String, owner: &str, run_id: &str, at: Ts) -> Work {
        Work {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            owner: owner.to_string(),
            state: WorkState::Open,
            created_at: at,
            run_id: run_id.to_string(),
            closed_at: None,
            result: None,
            closed_in: None,
            asked_at: None,
            asked_on: None,
            was_settled: false,
            asked_broken: false,
            ask_after: None,
            parked: false,
            stopped_routines: vec![],
            from_plan: false,
        }
    }
}

/// Most characters in a piece of work's title.
pub const WORK_TITLE_CHARS: usize = 80;

/// A colleague told once, as news, when a piece of work closes (`track_work` with `waiting`). One per employee per
/// piece, kept in its own table beside the piece.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Waiter {
    pub work_id: String,
    /// The employee who waits.
    pub employee_id: String,
    /// The employee who said they wait.
    pub added_by: String,
    pub added_at: Ts,
    /// What they wait for, in one line, at most `WAITING_FOR_CHARS` characters.
    #[serde(default)]
    pub note: Option<String>,
    /// When it closed for them, set in the write that closes it, so a restart neither loses nor repeats it.
    #[serde(default)]
    pub delivered_at: Option<Ts>,
    /// Whether news reached them then; false when they had come to own it or had left the office.
    #[serde(default)]
    pub told: bool,
}

/// Most characters in what a colleague waits for on a piece of work.
pub const WAITING_FOR_CHARS: usize = 150;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WorkState {
    Open,
    Done,
    Dropped,
}

impl WorkState {
    /// As stored and as agents read it.
    pub fn as_str(self) -> &'static str {
        match self {
            WorkState::Open => "open",
            WorkState::Done => "done",
            WorkState::Dropped => "dropped",
        }
    }
}

/// A piece of work as it stands now, read from what is attached to it, for one employee to read.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkView {
    pub work: Work,
    /// The owner's name.
    pub owner: String,
    /// The reader owns it.
    pub mine: bool,
    /// Its hand-offs, newest first.
    pub steps: Vec<Step>,
    /// Its open checks and waits, with the name of who set each, soonest due first.
    pub checks: Vec<(String, Check)>,
    /// The routines that keep it going (`Schedule::work`), on or off.
    pub routines: Vec<Schedule>,
    /// Open cards raised in its runs, one per key, newest first.
    pub cards: Vec<Card>,
    /// The latest reports of its finished runs: (who, when, report), newest first.
    pub reports: Vec<(String, Ts, String)>,
    /// The colleagues told when it closes, by name, oldest first, each with what they wait for.
    pub waiters: Vec<(String, Waiter)>,
    /// When anything attached to it last moved.
    pub touched: Ts,
}

/// One hand-off in a piece of work.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The name of who holds it.
    pub who: String,
    /// The first line of what was asked.
    pub asked: String,
    pub state: StepState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Queued,
    Working,
    Reported,
    Failed,
}

impl StepState {
    /// How a hand-off's run stands.
    pub fn of(state: RunState) -> StepState {
        match state {
            RunState::Queued => StepState::Queued,
            RunState::Running => StepState::Working,
            RunState::Succeeded => StepState::Reported,
            _ => StepState::Failed,
        }
    }

    /// As agents read it.
    pub fn as_str(self) -> &'static str {
        match self {
            StepState::Queued => "queued",
            StepState::Working => "working",
            StepState::Reported => "reported",
            StepState::Failed => "failed",
        }
    }

    /// Still with whoever holds it.
    pub fn open(self) -> bool {
        matches!(self, StepState::Queued | StepState::Working)
    }
}
