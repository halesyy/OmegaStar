//! The work a chat is about, whole: the pieces of work it is in, what is under way for it, what it waits on, the cards it
//! raised elsewhere, and your other chats about it. The chat's Work panel shows it (`Office::chat_work`). A plan agreed in
//! a chat starts its piece by itself (`plan_started`), and the piece closes with the plan (`plan_finished`).

use super::*;
use serde::Serialize;

/// Most hand-offs the panel lists, newest first.
const HANDOFFS_SHOWN: usize = 12;
/// Most characters of what was last said in a linked chat, as its employee reads it.
const LINKED_CHARS: usize = 600;
/// Most linked chats an employee reads about at the start of a turn, the latest to move first.
const LINKED_READ: usize = 5;

/// What a chat is about, as its Work panel shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatWork {
    /// The pieces of work it is in: the open ones first, then the newest.
    pub pieces: Vec<Piece>,
    /// What its turns, and the pieces it is in, handed to someone, newest first.
    pub handoffs: Vec<HandedOn>,
    /// The checks, waits and pull request watches still to come, soonest first.
    pub checks: Vec<Check>,
    /// Runs outside this chat with a card about it that waits on you, oldest first.
    pub asking: Vec<Run>,
    /// Your other chats about it, the latest to move first.
    pub chats: Vec<RelatedChat>,
}

/// A piece of work, as the Work panel shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Piece {
    pub id: String,
    pub title: String,
    /// The employee who answers for it.
    pub owner: String,
    pub state: WorkState,
    pub result: Option<String>,
    pub closed_at: Option<Ts>,
    /// You parked it until then, on an older card.
    pub parked_until: Option<Ts>,
    /// The routines that keep it going (`Schedule::work`), on or off, each with when it runs.
    pub routines: Vec<PieceRoutine>,
}

/// A routine that keeps a piece of work going, as the Work panel shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PieceRoutine {
    pub id: String,
    pub label: String,
    /// When it runs, in words: "At 8:30 am, only on Monday".
    pub when: String,
    pub enabled: bool,
}

/// One hand-off, as the Work panel shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HandedOn {
    pub run_id: String,
    pub employee_id: String,
    pub what: String,
    pub state: RunState,
    pub created_at: Ts,
}

/// Another chat of yours about the same thing.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RelatedChat {
    /// Its first run.
    pub run_id: String,
    pub employee_id: String,
    pub what: String,
    pub settled: bool,
    /// You linked it yourself, so you can unlink it. The rest share a piece of work.
    pub linked: bool,
}

/// A chat you linked to the one a run is a turn of, as that run's employee reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkedChat {
    pub what: String,
    pub who: String,
    pub settled: bool,
    /// What its employee last said in it, cut to LINKED_CHARS.
    pub last: Option<String>,
}

/// The threads linked to `root`, without any whose first run is gone.
pub(super) fn linked_to(db: &Store, root: &Run) -> Result<Vec<Thread>> {
    Ok(root.linked.iter().map(|id| Office::thread_if_kept(db, id)).collect::<Result<Vec<_>>>()?.into_iter().flatten().collect())
}

/// The chats linked to the one `run` is a turn of, for its opening note.
pub(super) fn linked_chats(db: &Store, run: &Run) -> Result<Vec<LinkedChat>> {
    let Some(root) = db.run(run.thread_root())?.map(|r| r.run) else { return Ok(vec![]) };
    let mut linked = linked_to(db, &root)?;
    linked.sort_by_key(|t| std::cmp::Reverse(threads::activity_at(t)));
    linked.truncate(LINKED_READ);
    linked
        .into_iter()
        .map(|t| {
            let last = t.turns().rev().find_map(|r| r.summary.as_deref().map(str::trim).filter(|s| !s.is_empty()));
            Ok(LinkedChat {
                what: phone::what(&t.root),
                who: handoffs::colleague_name(db, &t.root.employee_id)?,
                settled: t.root.archived_at.is_some(),
                last: last.map(|s| claude::clip(&claude::one_line(s), LINKED_CHARS)),
            })
        })
        .collect()
}

/// What came of a piece whose plan ended with nothing else to say for it.
pub(super) const PLAN_COMPLETE: &str = "Every step of its plan is complete.";

/// Whether every step of the plan in front of you in `thread`, its newest with steps, is complete.
pub(super) fn plan_complete(thread: &Thread) -> bool {
    thread.turns().rev().filter_map(|r| r.chat_plan.as_ref()).find(|p| !p.steps.is_empty()).is_some_and(|p| p.completed >= p.steps.len())
}

/// Starts the piece of work that run `run_id`, which has just shared a plan with steps still to do, carries: named after
/// its chat and owned by its employee, unless the chat is in an open piece already. So a plan agreed in a chat cannot
/// just stop: you are asked about it like any piece that stands still.
pub(super) fn plan_started(db: &Store, run: &Run, at: Ts) -> Result<()> {
    let Some(plan) = run.chat_plan.as_ref().filter(|p| p.completed < p.steps.len()) else { return Ok(()) };
    if plan.steps.is_empty() || db.default_work(&run.id)?.is_some() {
        return Ok(());
    }
    let root = Office::thread_in(db, &run.id)?.root;
    let title = cut_title(&phone::what(&root));
    let work = Work { from_plan: true, ..Work::new(title, &run.employee_id, &run.id, at) };
    db.save_work(&work)?;
    work::attach(db, &run.id, &work.id)
}

/// `name` as a piece of work's title.
pub(super) fn cut_title(name: &str) -> String {
    claude::clip(&claude::one_line(name), WORK_TITLE_CHARS - 1)
}

/// Closes the piece a chat's plan started once `run`, a turn of the chat, ends with every step of the plan complete and
/// nothing of it still to come: no check, hand-off or card of it, and no question to you.
pub(super) fn plan_finished(db: &Store, run: &Run, at: Ts) -> Result<()> {
    if run.state != RunState::Succeeded || !run.kind.is_conversation() {
        return Ok(());
    }
    let work = run.work.as_deref().map(|id| db.work(id)).transpose()?.flatten();
    let Some(mut work) = work.filter(|w| w.from_plan && w.state == WorkState::Open && w.owner == run.employee_id) else { return Ok(()) };
    let thread = Office::thread_in(db, &run.id)?;
    if !plan_complete(&thread) || threads::chat_question(thread.turns().rev()).is_some() {
        return Ok(());
    }
    let ids = std::slice::from_ref(&work.id);
    let runs = db.runs_in_work(ids)?;
    let on_its_way = |r: &Run| r.id != run.id && (!r.state.is_finished() || r.cards.iter().any(|c| c.is_open() || c.put_off()));
    if run.cards.iter().any(Card::waiting) || runs.iter().any(on_its_way) || !db.open_checks_in_work(ids)?.is_empty() {
        return Ok(());
    }
    let result = run.summary.as_deref().map(|s| claude::clip(&claude::one_line(s), work::RESULT_CHARS - 1)).filter(|s| !s.is_empty());
    work.closed_in = Some(run.id.clone());
    let owner = work.owner.clone();
    work::close(db, &mut work, WorkState::Done, result.unwrap_or_else(|| PLAN_COMPLETE.into()), &owner, at)?;
    Ok(())
}

impl Office {
    /// What the chat `run_id` is in is about (`ChatWork`).
    pub fn chat_work(&self, run_id: &str) -> Result<ChatWork> {
        self.read_snapshot(|db| Self::chat_work_in(db, run_id, now()))
    }

    pub(super) fn chat_work_in(db: &Store, run_id: &str, at: Ts) -> Result<ChatWork> {
        let thread = Self::thread_in(db, run_id)?;
        let turns: Vec<String> = thread.turns().map(|r| r.id.clone()).collect();
        let here = |r: &Run| turns.contains(&r.id);
        let mut ids: Vec<String> = thread.turns().filter_map(|r| r.work.clone()).collect();
        ids.extend(db.work_started(&turns)?.into_iter().map(|w| w.id));
        ids.sort();
        ids.dedup();
        let mut works = db.works(&ids)?;
        works.sort_by_key(|w| (w.state != WorkState::Open, std::cmp::Reverse(w.created_at)));
        let mut runs = db.runs_in_work(&ids)?;
        let known: HashSet<String> = runs.iter().map(|r| r.id.clone()).collect();
        runs.extend(db.children_of(&turns)?.into_iter().filter(|r| !known.contains(&r.id)));
        runs.sort_by_key(|r| r.created_at);

        // The chats: those you linked, and those in the same pieces.
        let mut chats: Vec<(Thread, bool)> = linked_to(db, &thread.root)?.into_iter().map(|t| (t, true)).collect();
        for w in &works {
            let own: Vec<Run> = runs.iter().filter(|r| r.work.as_deref() == Some(w.id.as_str())).cloned().collect();
            for t in work_lines::chats(db, w, &own)? {
                if t.root.id != thread.root.id && !chats.iter().any(|(c, _)| c.root.id == t.root.id) {
                    chats.push((t, false));
                }
            }
        }
        chats.sort_by_key(|(t, _)| std::cmp::Reverse(threads::activity_at(t)));

        let routines = db.routines_in_work(&ids)?;
        let mut checks = db.open_checks_in_work(&ids)?;
        let have: HashSet<String> = checks.iter().map(|c| c.id.clone()).collect();
        let set_here = |c: &Check| c.run_id.as_ref().is_some_and(|id| turns.contains(id));
        checks.extend(db.checks(&thread.root.employee_id, Some(CheckState::Open))?.into_iter().filter(|c| set_here(c) && !have.contains(&c.id)));
        checks.sort_by_key(|c| c.due_at);

        let handoffs = runs.iter().rev().filter(|r| r.parent_run_id().is_some() && !here(r)).take(HANDOFFS_SHOWN);
        Ok(ChatWork {
            handoffs: handoffs
                .map(|r| HandedOn { run_id: r.id.clone(), employee_id: r.employee_id.clone(), what: phone::what(r), state: r.state, created_at: r.created_at })
                .collect(),
            asking: runs.iter().filter(|r| !here(r) && r.state.is_finished() && r.has_open_card()).cloned().collect(),
            checks,
            chats: chats
                .into_iter()
                .map(|(t, linked)| RelatedChat { employee_id: t.root.employee_id.clone(), what: phone::what(&t.root), settled: t.root.archived_at.is_some(), linked, run_id: t.root.id })
                .collect(),
            pieces: works
                .into_iter()
                .map(|w| Piece {
                    parked_until: w.ask_after.filter(|t| w.parked && *t > at && w.state == WorkState::Open),
                    routines: routines
                        .iter()
                        .filter(|r| r.work.as_deref() == Some(w.id.as_str()))
                        .map(|r| PieceRoutine { id: r.id.clone(), label: r.label.clone(), when: crate::schedule::description(&r.cron), enabled: r.enabled })
                        .collect(),
                    id: w.id,
                    title: w.title,
                    owner: w.owner,
                    state: w.state,
                    result: w.result,
                    closed_at: w.closed_at,
                })
                .collect(),
        })
    }

    /// Links the chats `run_id` and `other` are in, or with `linked` false unlinks them, both ways. A linked chat with no
    /// piece of work of its own carries on with the other's from its next turn (`Store::inherited_work`), and each
    /// employee reads what was last said in the other.
    pub fn link_chats(&self, run_id: &str, other: &str, linked: bool) -> Result<()> {
        let changed = {
            let db = self.db();
            let (mut a, mut b) = (Self::thread_in(&db, run_id)?.root, Self::thread_in(&db, other)?.root);
            if a.id == b.id {
                return Err(AppError::invalid("That is this chat."));
            }
            let (to_b, to_a) = (b.id.clone(), a.id.clone());
            for (chat, to) in [(&mut a, to_b), (&mut b, to_a)] {
                chat.linked.retain(|id| *id != to);
                if linked {
                    chat.linked.push(to);
                }
            }
            db.tx(|| {
                db.save_run(&a)?;
                db.save_run(&b)
            })?;
            [a, b]
        };
        for r in &changed {
            self.sink().run_updated(r);
        }
        Ok(())
    }

    /// You close piece of work `id` as done or stopped (`WorkState::Dropped`), or open it again. Stopping it drops the
    /// checks still to come in it and turns off the routines that keep it going, so nothing more is done on it
    /// (`work_lines::stop_piece`). Opening it again brings those back. Its owner hears either way you close it, and a card
    /// that asked about it goes.
    pub fn set_work_state(&self, id: &str, state: WorkState) -> Result<()> {
        let changed = {
            let db = self.db();
            let ceo = ceo_of(&db)?;
            let at = now();
            db.tx(|| {
                let mut work = db.work(id)?.ok_or_else(|| AppError::not_found("That piece of work is gone."))?;
                if work.state == state {
                    return Ok(vec![]);
                }
                match state {
                    WorkState::Open => {
                        for mut c in work.closed_at.map_or(Ok(vec![]), |closed| db.checks_dropped_with(id, closed))? {
                            (c.state, c.closed_at) = (CheckState::Open, None);
                            db.save_check(&c)?;
                        }
                        work_lines::restart_routines(&db, &mut work, at)?;
                        (work.state, work.closed_at, work.result, work.closed_in) = (state, None, None, None);
                        (work.asked_at, work.ask_after, work.parked) = (None, Some(at + work_lines::STILL_AFTER), false);
                        db.save_work(&work)?;
                    }
                    WorkState::Done => work_lines::done_piece(&db, &mut work, &ceo, at)?,
                    WorkState::Dropped => work_lines::stop_piece(&db, &mut work, &ceo, at)?,
                }
                Ok(work_lines::settle_asks(&db, at)?.0)
            })?
        };
        for r in &changed {
            self.sink().run_updated(r);
        }
        self.sink().org_changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{saved_run, task};
    use crate::office::fixtures::{employee, held_office, office, saved, standup};

    /// A finished first message of yours to `e`, `ago` minutes back.
    fn chat(db: &Store, e: &Employee, label: &str, ago: i64) -> Run {
        saved_run(db, e, task(label), "Sort this out.", RunState::Succeeded, ago, None)
    }

    /// A finished turn after `root`, `ago` minutes back, in the piece its chat is in.
    fn turn(db: &Store, e: &Employee, root: &Run, ago: i64) -> Run {
        let reply = RunKind::Reply { to_run_id: root.id.clone(), label: "More".into(), task: true, card: false };
        let run = saved_run(db, e, reply, "Go on.", RunState::Succeeded, ago, Some(&root.id));
        let mut run = saved(db, &run.id);
        run.summary = Some("The van is booked for Friday.".into());
        db.save_run(&run).unwrap();
        run
    }

    fn plan(office: &Office, run: &str, completed: usize) {
        office.chat_plan_tool(run, &json!({ "steps": ["Compare vans", "Book one"], "completed": completed })).unwrap();
    }

    /// Saves the end of `run` as a run's own end does.
    fn ends(db: &Store, run: &str) {
        let run = saved(db, run);
        db.tx(|| Ok(work_lines::at_end(db, &run, now()))).unwrap();
    }

    fn piece(db: &Store, run: &str) -> Work {
        db.work(saved(db, run).work.as_deref().expect("in a piece of work")).unwrap().unwrap()
    }

    #[tokio::test]
    async fn a_plan_with_steps_left_starts_a_piece_that_closes_with_its_last_step() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let root = chat(&o.db, &ada, "Book a van", 30);
        let office = held_office(&o).await;
        plan(&office, &root.id, 2);
        assert_eq!(saved(&o.db, &root.id).work, None, "nothing is left of a complete plan");
        plan(&office, &root.id, 1);
        let work = piece(&o.db, &root.id);
        assert_eq!((work.title.as_str(), work.owner.as_str(), work.state, work.from_plan), ("Book a van", ada.id.as_str(), WorkState::Open, true));
        office.name_thread_tool(&root.id, "Van for the move").unwrap();
        assert_eq!(piece(&o.db, &root.id).title, "Van for the move", "called what the chat is");

        let next = turn(&o.db, &ada, &root, 20);
        plan(&office, &next.id, 1);
        ends(&o.db, &next.id);
        assert_eq!(piece(&o.db, &next.id).id, work.id, "the same piece");
        assert_eq!(piece(&o.db, &next.id).state, WorkState::Open);

        // A card still open in it holds it back, and so does a question to you.
        plan(&office, &next.id, 2);
        let mut asks = saved(&o.db, &next.id);
        asks.cards = vec![Card::new("Pay the deposit?", None, Some("van".into()), CardAsk::Question)];
        o.db.save_run(&asks).unwrap();
        ends(&o.db, &next.id);
        assert_eq!(piece(&o.db, &next.id).state, WorkState::Open);
        o.db.save_run(&Run { cards: vec![], ..asks }).unwrap();
        office.chat_plan_tool(&next.id, &json!({ "question": "Which Friday?" })).unwrap();
        ends(&o.db, &next.id);
        assert_eq!(piece(&o.db, &next.id).state, WorkState::Open);

        let last = turn(&o.db, &ada, &root, 1);
        ends(&o.db, &last.id);
        let done = piece(&o.db, &last.id);
        assert_eq!((done.state, done.result.as_deref()), (WorkState::Done, Some("The van is booked for Friday.")));
        assert!(saved(&o.db, &last.id).cards.is_empty(), "you read it there");
    }

    #[tokio::test]
    async fn an_employee_who_tracks_the_work_of_a_plan_takes_its_piece_over() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let root = chat(&o.db, &ada, "Book a van", 30);
        let office = held_office(&o).await;
        plan(&office, &root.id, 0);
        let id = piece(&o.db, &root.id).id;
        let tracked = office.track_work_tool(&root.id, &ada, "", "Move to the new studio", "", &[], "").unwrap();
        assert_eq!(tracked["work"], json!(id));
        assert_eq!((piece(&o.db, &root.id).title.as_str(), piece(&o.db, &root.id).from_plan), ("Move to the new studio", false));
        plan(&office, &root.id, 2);
        ends(&o.db, &root.id);
        assert_eq!(piece(&o.db, &root.id).state, WorkState::Open, "its owner closes it");
    }

    #[tokio::test]
    async fn a_plan_that_stops_is_asked_about_unless_it_is_complete_or_you_settled_its_chat() {
        for case in ["stopped", "sent and settled", "complete", "settled", "a question"] {
            let o = office();
            let ada = employee(&o.db, "Ada", None);
            let root = chat(&o.db, &ada, "Book a van", 30);
            let office = held_office(&o).await;
            plan(&office, &root.id, 1);
            let mut r = saved(&o.db, &root.id);
            match case {
                // You settled it as you sent your message, and Ada worked on after that.
                "sent and settled" => (r.archived_at, r.ended_at) = (Some(r.created_at), Some(r.created_at + chrono::Duration::minutes(5))),
                "settled" => r.archived_at = Some(now() + chrono::Duration::minutes(1)),
                "complete" => r.chat_plan.as_mut().unwrap().completed = 2,
                "a question" => r.chat_plan.as_mut().unwrap().question = Some("Which Friday?".into()),
                _ => (),
            }
            if case == "sent and settled" {
                let mut w = piece(&o.db, &root.id);
                w.created_at = r.created_at;
                o.db.save_work(&w).unwrap();
            }
            o.db.save_run(&r).unwrap();
            office.ask_what_stands_still(now() + chrono::Duration::hours(25)).unwrap();
            let asked = saved(&o.db, &root.id).has_open_card();
            let state = piece(&o.db, &root.id).state;
            let expected = match case {
                "stopped" | "sent and settled" => (true, WorkState::Open),
                "complete" => (false, WorkState::Done),
                "settled" => (false, WorkState::Dropped),
                _ => (false, WorkState::Open),
            };
            assert_eq!((asked, state), expected, "{case}");
        }
    }

    #[tokio::test]
    async fn linked_chats_share_the_work_and_each_reads_what_the_other_said() {
        let o = office();
        let (ada, bo) = (employee(&o.db, "Ada", None), employee(&o.db, "Bo", None));
        let (first, second) = (chat(&o.db, &ada, "Book a van", 60), chat(&o.db, &bo, "Move to the new studio", 50));
        let office = held_office(&o).await;
        plan(&office, &first.id, 1);
        turn(&o.db, &ada, &first, 40);
        let work = piece(&o.db, &first.id);
        assert!(office.link_chats(&first.id, &first.id, true).is_err());
        for _ in 0..2 {
            office.link_chats(&first.id, &second.id, true).unwrap();
        }
        assert_eq!((saved(&o.db, &first.id).linked, saved(&o.db, &second.id).linked), (vec![second.id.clone()], vec![first.id.clone()]));

        let next = turn(&o.db, &bo, &second, 5);
        assert_eq!(next.work.as_deref(), Some(work.id.as_str()), "its next turn is in the work");
        assert!(office.my_work_tool(&next.id, &bo, &work.id).is_ok(), "which Bo can open");
        let read = linked_chats(&o.db, &next).unwrap();
        assert_eq!(read, vec![LinkedChat { what: "Book a van".into(), who: "Ada".into(), settled: false, last: Some("The van is booked for Friday.".into()) }]);

        let shown = office.chat_work(&first.id).unwrap();
        assert_eq!(shown.pieces.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), [work.id.as_str()]);
        assert_eq!(shown.chats.iter().map(|c| (c.run_id.as_str(), c.linked)).collect::<Vec<_>>(), [(second.id.as_str(), true)]);

        office.link_chats(&second.id, &first.id, false).unwrap();
        assert!(saved(&o.db, &first.id).linked.is_empty() && saved(&o.db, &second.id).linked.is_empty());
        let shown = office.chat_work(&first.id).unwrap();
        assert_eq!(shown.chats.iter().map(|c| (c.run_id.as_str(), c.linked)).collect::<Vec<_>>(), [(second.id.as_str(), false)], "they still share the work");
    }

    #[tokio::test]
    async fn the_panel_shows_what_is_under_way_what_is_awaited_and_what_waits_on_you() {
        let o = office();
        let (ada, bo) = (employee(&o.db, "Ada", None), employee(&o.db, "Bo", None));
        let root = chat(&o.db, &ada, "Book a van", 60);
        let office = held_office(&o).await;
        let empty = office.chat_work(&root.id).unwrap();
        assert!(empty.pieces.is_empty() && empty.handoffs.is_empty() && empty.checks.is_empty() && empty.asking.is_empty() && empty.chats.is_empty());

        // A hand-off and a check show with no piece of work at all.
        let handed = RunKind::Asked { parent_run_id: root.id.clone(), asked_by: ada.id.clone(), task: true };
        let handed = saved_run(&o.db, &bo, handed, "Compare the vans.", RunState::Queued, 10, None);
        office.check_later_tool(&root.id, &ada, &json!({ "what": "Is it booked?", "how": "Open the booking.", "inDays": 2 })).unwrap();
        let shown = office.chat_work(&root.id).unwrap();
        assert_eq!(shown.handoffs.iter().map(|h| (h.run_id.as_str(), h.state)).collect::<Vec<_>>(), [(handed.id.as_str(), RunState::Queued)]);
        assert_eq!(shown.checks.len(), 1);

        plan(&office, &root.id, 1);
        let id = piece(&o.db, &root.id).id;
        let mut routine = saved_run(&o.db, &ada, standup("s1"), "Stand-up.", RunState::Succeeded, 5, None);
        routine.work = Some(id.clone());
        routine.cards = vec![Card::new("Pay the deposit?", None, Some("van".into()), CardAsk::Question)];
        o.db.save_run(&routine).unwrap();
        let shown = office.chat_work(&root.id).unwrap();
        assert_eq!(shown.asking.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), [routine.id.as_str()]);
        assert_eq!((shown.checks.len(), shown.handoffs.len(), shown.pieces.len()), (1, 1, 1));

        // A routine set in the chat keeps the piece going, and shows with it.
        let routine = office.schedule_tool(&root.id, &ada, &json!({ "label": "Van price watch", "cron": "0 9 * * 1", "instruction": "Look at the van prices." })).unwrap();
        assert!(routine["work"].as_str().unwrap().contains("\"Book a van\""), "{routine}");
        let routine_id = routine["schedule"]["id"].as_str().unwrap().to_string();
        let on = || o.db.schedule(&routine_id).unwrap().unwrap().0.enabled;
        let shown = office.chat_work(&root.id).unwrap();
        assert_eq!(shown.pieces[0].routines.iter().map(|r| (r.label.as_str(), r.enabled)).collect::<Vec<_>>(), [("Van price watch", true)]);

        // Stopping it drops the checks still to come and turns its routine off, and opening it again brings both back.
        // One you dropped yourself before stays dropped.
        for what in ["Is it paid?", "Is it insured?"] {
            office.check_later_tool(&root.id, &ada, &json!({ "what": what, "how": "Open the booking.", "inDays": 3 })).unwrap();
        }
        let to_come = || o.db.open_checks_in_work(std::slice::from_ref(&id)).unwrap().into_iter().map(|c| c.what).collect::<Vec<_>>();
        let insured = o.db.open_checks_in_work(std::slice::from_ref(&id)).unwrap().into_iter().find(|c| c.what == "Is it insured?").unwrap();
        o.db.save_check(&Check { state: CheckState::Dropped, closed_at: Some(now() - chrono::Duration::hours(1)), ..insured }).unwrap();
        office.set_work_state(&id, WorkState::Dropped).unwrap();
        assert_eq!(piece(&o.db, &root.id).result.as_deref(), Some("Pat stopped it."));
        assert!(to_come().is_empty() && !on());
        let told: Vec<String> = o.db.unread_news(&ada.id).unwrap().into_iter().map(|n| n.text).collect();
        assert_eq!(told, [format!("Pat stopped \"Book a van\" (work id `{id}`). OmegaStar turned off its routine \"Van price watch\". Do no more on it.")]);
        office.set_work_state(&id, WorkState::Open).unwrap();
        assert_eq!(to_come(), ["Is it paid?"]);
        assert!(on() && piece(&o.db, &root.id).stopped_routines.is_empty());
        office.ask_what_stands_still(now() + chrono::Duration::hours(12)).unwrap();
        let open = piece(&o.db, &root.id);
        assert_eq!((open.state, open.result, open.asked_at), (WorkState::Open, None, None));
        office.set_work_state(&id, WorkState::Done).unwrap();
        assert_eq!(office.chat_work(&root.id).unwrap().pieces[0].result.as_deref(), Some("Pat marked it done."));
    }
}
