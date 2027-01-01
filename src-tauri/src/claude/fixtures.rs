//! Shared prompt fixtures for an analyst at a fictional company.

use super::*;
use crate::fixtures;

fn ada() -> Employee {
    Employee { id: "e1".into(), title: "Analyst".into(), ..fixtures::employee() }
}

pub(super) fn snapshot(opening: Option<Opening>, resume: bool) -> Snapshot {
    test_snapshot(fixtures::acme(), ada(), opening, resume)
}

pub(super) fn now_opening(since: Option<Ts>) -> Opening {
    Opening { now: chrono::Utc::now(), since, ..Opening::default() }
}

/// A finished run of Ada's, `mins` minutes ago.
pub(super) fn done(kind: RunKind, mins: i64, summary: &str) -> Run {
    let at = chrono::Utc::now() - chrono::Duration::minutes(mins);
    let mut r = Run::new("e1", kind, "Go.".into(), at);
    r.state = RunState::Succeeded;
    r.started_at = Some(at);
    r.ended_at = Some(at);
    r.summary = Some(summary.into());
    r
}

/// Ada, an analyst at Acme who works for Pat, with nothing else around her.
pub(super) fn snap() -> Snapshot {
    snapshot(None, false)
}

pub(super) fn run(kind: RunKind) -> Run {
    Run::new("e1", kind, "Go.".into(), chrono::Utc::now())
}
