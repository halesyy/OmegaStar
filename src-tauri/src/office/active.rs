//! What a paired phone lists above the team: every chat you have not settled, and whatever else anyone is working on.
//! The sidebar works its own out (`activeRows` in `lib/active.ts`) and leaves out finished chats you have read, which only
//! the device you read them on knows.

use super::*;
use serde::Serialize;

/// Where one line of Active stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ActiveState {
    /// It asks you something.
    Yours,
    /// A decision in it is paused while you discuss it.
    Discussing,
    Working,
    /// It starts when a slot frees up.
    Queued,
    /// Nothing is happening in it, and you have not settled it.
    Open,
}

/// One line of Active.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveRow {
    /// The conversation's first run, or the run itself when it is in no conversation. The phone opens it with `thread`.
    pub run_id: String,
    pub employee_id: String,
    pub what: String,
    pub state: ActiveState,
    /// Settle can close it now: it is a chat, and nothing in it is running or waits on you.
    pub settle: bool,
}

fn turns(t: &Thread) -> impl DoubleEndedIterator<Item = &Run> {
    std::iter::once(&t.root).chain(&t.replies)
}

/// A conversation you are in, one you started from a card before the first message included. Mirrors `isChat` in
/// `lib/threads.ts`.
fn is_chat(t: &Thread) -> bool {
    t.root.archived_at.is_none()
        && (matches!(t.root.kind, RunKind::Task { .. } | RunKind::Chat)
            || t.root.steered
            || t.replies.iter().any(|r| r.about_card || (!r.omega_wrote && matches!(r.kind, RunKind::Reply { .. })))
            || discussing(t))
}

/// A decision in it is paused while you discuss it.
fn discussing(t: &Thread) -> bool {
    turns(t).any(|r| r.cards.iter().any(|c| c.pending() && c.discussing))
}

/// Its last answer leaves you a question, whatever handoffs and checks came after it. Mirrors `chatQuestion` in
/// `lib/threads.ts`.
fn has_question(t: &Thread) -> bool {
    turns(t).rev().find(|r| threads::leaves_question(r) || !threads::keeps_question(r)).is_some_and(threads::leaves_question)
}

/// A chat nobody is working in asks you something. Mirrors `Status.yours` in `lib/status.ts`.
fn asks_you(t: &Thread) -> bool {
    has_question(t)
        || turns(t).any(|r| r.cards.iter().any(|c| c.is_open() && !c.discussing))
        || (t.root.state == RunState::Succeeded && t.root.waiting_plan().is_some())
        || threads::latest_finished(t).flags().next().is_some()
        || threads::waits_on_tool(t)
        || threads::broken(t)
}

/// A card holds up archiving `t`, a thread of the Inbox row `row`, as `Office::set_archived` has it.
fn held(t: &Thread, row: &Thread) -> bool {
    threads::open_card(t).is_some()
        || std::iter::once(row).chain(&row.related).any(|m| m.root.id != t.root.id && !threads::talking(m) && threads::open_card(m).is_some())
}

impl Office {
    /// Active, in order, from the open threads `open`: what waits on you, then work in the order it started, then your
    /// other open chats, newest first. One you put away until later is listed too, since only the device you did that on
    /// knows.
    pub(super) fn active(db: &Store, open: &[Thread]) -> Result<Vec<ActiveRow>> {
        let employees = db.employees()?;
        let mut rows: Vec<(Ts, ActiveRow)> = vec![];
        let chats = open.iter().flat_map(|row| std::iter::once(row).chain(&row.related).map(move |t| (row, t)));
        for (row, t) in chats.filter(|(_, t)| is_chat(t) && employees.iter().any(|e| e.id == t.root.employee_id)) {
            let live = || turns(t).filter(|r| !r.state.is_finished());
            let since = live().map(|r| r.created_at).min();
            let state = match since {
                Some(_) if live().all(|r| r.state == RunState::Queued) => ActiveState::Queued,
                Some(_) => ActiveState::Working,
                None if asks_you(t) => ActiveState::Yours,
                None if discussing(t) => ActiveState::Discussing,
                None => ActiveState::Open,
            };
            let settle = since.is_none() && state != ActiveState::Yours && !held(t, row);
            let row = ActiveRow { run_id: t.root.id.clone(), employee_id: t.root.employee_id.clone(), what: phone::what(&t.root), state, settle };
            rows.push((since.unwrap_or_else(|| threads::activity_at(&t.root, &t.replies)), row));
        }
        let mut seen: HashSet<String> = rows.iter().map(|(_, r)| r.run_id.clone()).collect();
        let mut others = vec![];
        for e in &employees {
            others.extend(db.active_runs_of(&e.id)?.into_iter().filter(|r| seen.insert(r.thread_root().to_string())));
        }
        let firsts: Vec<String> = others.iter().filter_map(|r| r.reply_to().map(String::from)).collect();
        let firsts: HashMap<String, Run> = db.runs_by_id(&firsts)?.into_iter().map(|r| (r.id.clone(), r)).collect();
        rows.extend(others.iter().map(|r| {
            let state = if r.state == RunState::Running { ActiveState::Working } else { ActiveState::Queued };
            (r.created_at, ActiveRow { run_id: r.thread_root().into(), employee_id: r.employee_id.clone(), what: phone::name(r, &firsts), state, settle: false })
        }));
        rows.sort_by_key(|(at, r)| match r.state {
            ActiveState::Yours | ActiveState::Discussing => (0, -at.timestamp_millis()),
            ActiveState::Working => (1, at.timestamp_millis()),
            ActiveState::Queued => (2, at.timestamp_millis()),
            ActiveState::Open => (3, -at.timestamp_millis()),
        });
        Ok(rows.into_iter().map(|(_, r)| r).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::ActiveState::{Discussing, Open, Queued, Working, Yours};
    use super::*;
    use crate::fixtures::{saved_run, scheduled, task};
    use crate::office::fixtures::{employee, held_office, office};

    /// `e`'s conversation called `label`, whose last answer came `ago` minutes ago and is `summary`.
    fn chat(db: &Store, e: &Employee, label: &str, ago: i64, summary: &str) -> Run {
        let mut r = saved_run(db, e, task(label), "Go.", RunState::Succeeded, ago, None);
        r.summary = Some(summary.into());
        db.save_run(&r).unwrap();
        r
    }

    /// Puts a card on `r`, one you are discussing if `discussing`.
    fn card(db: &Store, r: &Run, ask: CardAsk, discussing: bool) {
        let card = Card { discussing, ..Card::new("Go ahead?", None, None, ask) };
        db.save_run(&Run { cards: vec![card], ..r.clone() }).unwrap();
    }

    fn choices() -> CardAsk {
        CardAsk::Choices { choices: vec!["Yes".into()], recommended: 0, details: vec![] }
    }

    #[tokio::test]
    async fn what_waits_on_you_comes_first_then_work_then_your_other_open_chats() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let bo = employee(&o.db, "Bo", Some(&ada.id));
        // Opened before the work starts: opening an office puts running work back in the queue.
        let office = held_office(&o).await;
        chat(&o.db, &ada, "Old", 90, "Done.");
        chat(&o.db, &ada, "New", 10, "Done.");
        chat(&o.db, &ada, "Asks", 80, "Two ways to do it.\nWhich one?");
        card(&o.db, &chat(&o.db, &ada, "Card", 70, "Done."), choices(), false);
        card(&o.db, &chat(&o.db, &bo, "Talk", 60, "Done."), choices(), true);
        let busy = chat(&o.db, &ada, "Busy", 50, "Which one?");
        let turn = |to: &Run| RunKind::Reply { to_run_id: to.id.clone(), label: "Busy".into(), task: true, card: false };
        saved_run(&o.db, &ada, turn(&busy), "The first.", RunState::Running, 5, None);
        // Work with no chat, even of someone who does not report to you.
        let check = saved_run(&o.db, &bo, scheduled("s1", true), "Go.", RunState::Running, 20, None);
        saved_run(&o.db, &bo, scheduled("s2", false), "Go.", RunState::Queued, 30, None);
        // A chat you settled is gone, but work going on in it is not.
        let settled = Run { archived_at: Some(now()), title: Some("Settled".into()), ..chat(&o.db, &ada, "Away", 40, "Done.") };
        o.db.save_run(&settled).unwrap();
        o.db.save_run(&Run { archived_at: Some(now()), ..chat(&o.db, &ada, "Gone", 40, "Done.") }).unwrap();
        saved_run(&o.db, &ada, RunKind::Answered { asked_run_id: "a".into(), from: bo.id.clone(), task: false, chat: false, thread: Some(settled.id.clone()) }, "Here.", RunState::Running, 2, None);

        let active = office.inbox().unwrap().active;
        let lines: Vec<_> = active.iter().map(|r| (r.what.as_str(), r.state, r.settle)).collect();
        assert_eq!(
            lines,
            [("Talk", Discussing, false), ("Card", Yours, false), ("Asks", Yours, false), ("Inbox sweep", Working, false), ("Busy", Working, false), ("Settled", Working, false), ("Inbox sweep", Queued, false), ("New", Open, true), ("Old", Open, true)]
        );
        assert_eq!((&active[3].run_id, &active[3].employee_id), (&check.id, &bo.id));
        assert_eq!(active[4].run_id, busy.id);
        assert_eq!(active[5].run_id, settled.id);
    }

    #[tokio::test]
    async fn a_chat_settles_exactly_when_settle_would_take_it() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        chat(&o.db, &ada, "Done", 1, "Done.");
        card(&o.db, &chat(&o.db, &ada, "News", 2, "Done."), CardAsk::News, false);
        card(&o.db, &chat(&o.db, &ada, "Card", 3, "Done."), choices(), false);
        card(&o.db, &chat(&o.db, &ada, "Talk", 4, "Done."), choices(), true);
        saved_run(&o.db, &ada, task("Working"), "Go.", RunState::Running, 5, None);
        // A question it pinned, one it ended on, a flag, and a run that broke: Archive would take these, Settle waits.
        let pinned = ChatPlan { steps: vec![], completed: 0, question: Some("Which one?".into()), evidence: vec![] };
        o.db.save_run(&Run { chat_plan: Some(pinned), ..chat(&o.db, &ada, "Pinned", 6, "Done.") }).unwrap();
        chat(&o.db, &ada, "Asks", 7, "Which one?");
        o.db.save_run(&Run { needs_you: vec!["Look at this.".into()], ..chat(&o.db, &ada, "Flag", 9, "Done.") }).unwrap();
        saved_run(&o.db, &ada, task("Broke"), "Go.", RunState::Failed, 10, None);

        let office = held_office(&o).await;
        let active = office.inbox().unwrap().active;
        let mut settles: Vec<&str> = active.iter().filter(|r| r.settle).map(|r| r.what.as_str()).collect();
        settles.sort_unstable();
        assert_eq!(settles, ["Done", "News"]);
        for r in &active {
            let held = matches!(r.what.as_str(), "Card" | "Talk" | "Working");
            assert_eq!(office.set_archived(&r.run_id, true).is_err(), held, "{}", r.what);
        }
        let left: Vec<String> = office.inbox().unwrap().active.into_iter().map(|r| r.what).collect();
        assert_eq!(left, ["Card", "Talk", "Working"]);
    }
}
