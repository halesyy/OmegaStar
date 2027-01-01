//! What a chat of yours hears about a piece of work that is in it, written from the piece itself, so nothing rests on an
//! employee remembering to say it: a line when the piece is closed in another run, and a card that asks whether to carry
//! on when it broke or stands still. The card waits until you answer it, or until the piece moves by itself.

use super::*;

/// Most characters under a line, as `notify` allows an employee.
const WHY_CHARS: usize = 140;

/// How long a piece of work goes without a move before you are asked whether to carry on.
pub(super) const STILL_AFTER: chrono::Duration = chrono::Duration::hours(24);
/// How long a piece you parked is left alone before you are asked again.
const PARKED_FOR: chrono::Duration = chrono::Duration::days(7);
/// Most pieces standing still that you are asked about at once, newest first, so a long break or a first start brings no
/// pile of them. Each answer makes room for the next.
const ASKS_AT_ONCE: usize = 3;

/// What you can say to a piece that has stopped, in the order its card offers them.
const CHOICES: [&str; 3] = ["Carry on", "Park it", "Drop it"];

/// A line put in a conversation, to show once the write that holds it is saved (`Office::show_lines`).
pub(super) struct Line {
    /// The runs it changed.
    changed: Vec<Run>,
    /// The conversation's first message.
    root: String,
    message: String,
    why: String,
}

/// What lines about piece of work `id` are keyed by, so a newer one takes an unseen one's place.
fn key(id: &str) -> String {
    format!("{PREFIX}{id}")
}

const PREFIX: &str = "work:";

/// Whether `c` is a line OmegaStar put on a conversation, one that asks you something included.
fn is_line(c: &Card) -> bool {
    c.key.as_deref().is_some_and(|k| k.starts_with(PREFIX))
}

/// The piece of work `c` asks you whether to carry on with. None for any other card.
pub(super) fn asks_about(c: &Card) -> Option<&str> {
    c.key.as_deref().and_then(|k| k.strip_prefix(PREFIX)).filter(|_| matches!(c.ask, CardAsk::Choices { .. }))
}

/// Your chats in piece of work `work`, whose runs are `runs`: every thread you had a hand in (`conversation_of`) that it
/// began in or that has a turn in it, the one it began in first. Chats with someone who left are left out.
pub(super) fn chats(db: &Store, work: &Work, runs: &[Run]) -> Result<Vec<Thread>> {
    let began = db.run(&work.run_id)?.map(|r| r.run);
    let (mut seen, mut found) = (HashSet::new(), Vec::<Thread>::new());
    for r in began.iter().chain(runs) {
        if !seen.insert(r.thread_root().to_string()) {
            continue;
        }
        let Some(root) = conversation_of(db, r)?.filter(|root| !found.iter().any(|t| t.root.id == *root)) else { continue };
        let thread = Office::thread_in(db, &root)?;
        if db.employee(&thread.root.employee_id)?.is_some() {
            found.push(thread);
        }
    }
    Ok(found)
}

/// The chat of `chats` a line goes to: one still open before one you settled, then the one the piece began in, then the
/// one that moved last.
fn where_to(chats: Vec<Thread>) -> Option<Thread> {
    let rank = |i: usize, t: &Thread| (t.root.archived_at.is_none(), i == 0, threads::activity_at(t));
    chats.into_iter().enumerate().max_by_key(|(i, t)| rank(*i, t)).map(|(_, t)| t)
}

/// Whether `run` is a turn of one of `chats`, where you read what it did.
fn heard_in(db: &Store, run: &Run, chats: &[Thread]) -> Result<bool> {
    let own = conversation_of(db, run)?;
    Ok(own.is_some_and(|root| chats.iter().any(|t| t.root.id == root)))
}

/// The lines the end of `run` puts in the chats that asked for what it closed or broke in, saved inside the
/// transaction that saves `run`: a run ends once, so each is written once, and a crash keeps both or neither. A line
/// that cannot be written is logged and never costs the run its save.
pub(super) fn at_end(db: &Store, run: &Run, at: Ts) -> Vec<Line> {
    if !run.state.is_finished() {
        return vec![];
    }
    db.tx(|| {
        chat_work::plan_finished(db, run, at)?;
        let mut lines = closed_by(db, run, at)?;
        lines.extend(broken_by(db, run, at)?);
        Ok(lines)
    })
    .unwrap_or_else(|e| {
        log!("run {}: telling the conversation its work began in failed: {e}", run.id);
        vec![]
    })
}

/// A line for each piece `run` closed that is in a chat of yours, unless you read it there or `run` told you of it itself.
fn closed_by(db: &Store, run: &Run, at: Ts) -> Result<Vec<Line>> {
    let mut lines = vec![];
    for work in db.work_closed_in(&run.id)? {
        let chats = chats(db, &work, &db.runs_in_work(std::slice::from_ref(&work.id))?)?;
        if heard_in(db, run, &chats)? || told_you(run, &work) {
            continue;
        }
        let Some(thread) = where_to(chats) else { continue };
        let how = if work.state == WorkState::Dropped { "Dropped" } else { "Done" };
        let why = cut(&threads::unmark(work.result.as_deref().unwrap_or("")), WHY_CHARS);
        let news = Card::new(&format!("{how}: {}", work.title), Some(why), Some(key(&work.id)), CardAsk::News);
        lines.push(put(db, thread, news, at)?.0);
    }
    Ok(lines)
}

/// Whether `run`, a run in `work`, raised news of its own that you have or had in front of you. A card that asks you for
/// something does not say the work is closed, and news from a run outside `work` may be about anything.
fn told_you(run: &Run, work: &Work) -> bool {
    let shown = |c: &Card| c.answer.as_ref().is_none_or(|a| !matches!(a.how, AnswerHow::Withdrawn | AnswerHow::Replaced));
    run.work.as_deref() == Some(work.id.as_str()) && run.cards.iter().any(|c| c.ask == CardAsk::News && shown(c))
}

/// The card when `run` broke in an open piece in a chat of yours and nobody else hears of it.
fn broken_by(db: &Store, run: &Run, at: Ts) -> Result<Option<Line>> {
    if !threads::broke(run) || run.limited || !unheard(db, run)? {
        return Ok(None);
    }
    let work = run.work.as_deref().map(|id| db.work(id)).transpose()?.flatten();
    let Some(mut work) = work.filter(|w| w.state == WorkState::Open) else { return Ok(None) };
    let chats = chats(db, &work, &db.runs_in_work(std::slice::from_ref(&work.id))?)?;
    if heard_in(db, run, &chats)? {
        return Ok(None);
    }
    let Some(thread) = where_to(chats) else { return Ok(None) };
    let why = format!("{} was on it, but {}.", handoffs::colleague_name(db, &run.employee_id)?, runs::what_broke(run));
    ask(db, thread, &mut work, "Stopped", why, at).map(Some)
}

/// Whether nothing makes up for broken `run`: no later run does the same again (a routine's next slot, an answer
/// delivered again) and nobody is told of it (whoever handed the work over, or you, in the thread you typed in).
fn unheard(db: &Store, run: &Run) -> Result<bool> {
    let once = match &run.kind {
        RunKind::Answered { .. } => run.redelivered >= handoffs::REDELIVERIES,
        RunKind::Manual | RunKind::FollowUp { .. } | RunKind::HireDecided { .. } | RunKind::Unanswered { .. } | RunKind::Reply { card: true, .. } => true,
        // A check or wait runs once for each date it is set for.
        kind => kind.check_id().is_some(),
    };
    if !once {
        return Ok(false);
    }
    // Its hand-off's follow-up says it, unless the check it ran is still open (`handoffs::follow_up`).
    let check = run.check_id().map(|id| db.check(id)).transpose()?.flatten();
    Ok(check.is_some_and(|c| c.state == CheckState::Open) || handoffs::handed_origin(db, run)?.is_none())
}

/// A card for each open piece in a chat of yours that has not moved for STILL_AFTER, with nothing on its way in it, once
/// for each time it stops moving. At most `room` of them.
fn stood_still(db: &Store, at: Ts, room: usize) -> Result<Vec<Line>> {
    let before = at - STILL_AFTER;
    let mut lines = vec![];
    for mut work in db.quiet_work(before)? {
        if lines.len() >= room {
            break;
        }
        if work.ask_after.is_some_and(|t| t > at) {
            continue;
        }
        let ids = std::slice::from_ref(&work.id);
        let checks = db.open_checks_in_work(ids)?;
        if comes_due(db, &checks, at)? {
            continue;
        }
        let runs = db.runs_in_work(ids)?;
        let moved = work::last_moved(&work, runs.iter(), checks.iter());
        if moved > before || work.asked_at.is_some_and(|t| t >= moved) {
            continue;
        }
        let chats = chats(db, &work, &runs)?;
        if waits(db, &chats, &runs)? {
            continue;
        }
        if work.from_plan {
            // Its plan started it, so it ends with the plan, or once you settle the chat after all that was done on it.
            let complete = chats.iter().any(chat_work::plan_complete);
            let settled = chats.iter().all(|t| t.root.archived_at.is_some_and(|a| a >= moved));
            if complete || settled {
                let owner = work.owner.clone();
                let (state, result) = if complete { (WorkState::Done, chat_work::PLAN_COMPLETE) } else { (WorkState::Dropped, "Its chat was settled.") };
                work::close(db, &mut work, state, result.into(), &owner, at)?;
                continue;
            }
        }
        // You may be on it in a chat you linked.
        let linked: Vec<Thread> = chats.iter().map(|t| chat_work::linked_to(db, &t.root)).collect::<Result<Vec<_>>>()?.into_iter().flatten().collect();
        if linked.iter().flat_map(Thread::turns).any(|r| r.ended_at.is_none_or(|t| t > before)) {
            continue;
        }
        let Some(thread) = where_to(chats) else { continue };
        let days = (at - moved).num_days().max(1);
        let why = match last_said(db, &runs)? {
            Some(said) => said,
            None => format!("Nothing has happened on it for {}.", if days == 1 { "a day".into() } else { format!("{days} days") }),
        };
        lines.push(ask(db, thread, &mut work, "Not moving", why, at)?);
    }
    Ok(lines)
}

/// Whether one of these open `checks` is still to come, or came due and has yet to run.
fn comes_due(db: &Store, checks: &[Check], at: Ts) -> Result<bool> {
    if checks.is_empty() {
        return Ok(false);
    }
    // One past its date whose run was made has had its turn.
    let due = db.checks_to_run(at)?;
    Ok(checks.iter().any(|c| c.due_at > at || due.iter().any(|d| d.id == c.id)))
}

/// Whether a piece of work with these `runs`, in these `chats` of yours, waits on something that will move it: a turn of
/// one under way, a card you have not settled, a question to you in a chat still open, or a person's answer.
fn waits(db: &Store, chats: &[Thread], runs: &[Run]) -> Result<bool> {
    if chats.iter().flat_map(Thread::turns).any(|r| !r.state.is_finished() || r.has_open_card()) {
        return Ok(true);
    }
    if runs.iter().flat_map(|r| &r.cards).any(|c| c.is_open() || c.put_off()) {
        return Ok(true);
    }
    if chats.iter().any(|t| t.root.archived_at.is_none() && threads::chat_question(t.turns().rev()).is_some()) {
        return Ok(true);
    }
    let asked = db.requests(&RequestFilter { person_id: None, employee_id: None, state: Some(RequestState::Open) })?;
    Ok(asked.iter().any(|q| runs.iter().any(|r| q.run_id.as_deref() == Some(r.id.as_str()))))
}

/// The last thing said on a piece with these `runs`, as "Ada last said: ...", to say where it stands.
fn last_said(db: &Store, runs: &[Run]) -> Result<Option<String>> {
    let said = |r: &Run| r.summary.as_deref().and_then(|s| s.lines().map(|l| threads::unmark(l.trim().trim_start_matches(['#', '>', '-', '*', ' ']))).find(|l| !l.is_empty()));
    let Some((r, line)) = runs.iter().filter_map(|r| Some((r, r.ended_at?, said(r)?))).max_by_key(|(_, at, _)| *at).map(|(r, _, line)| (r, line)) else { return Ok(None) };
    let who = handoffs::colleague_name(db, &r.employee_id)?;
    let who = who.split_whitespace().next().unwrap_or("They");
    Ok(Some(cut(&format!("{who} last said: {line}"), WHY_CHARS)))
}

/// Asks you in `thread` whether to carry on with `work`, which `how` ("Not moving", "Stopped"), with `why` under it.
fn ask(db: &Store, thread: Thread, work: &mut Work, how: &str, why: String, at: Ts) -> Result<Line> {
    let who = handoffs::colleague_name(db, &thread.root.employee_id)?;
    let who = who.split_whitespace().next().unwrap_or("They");
    let choices = CardAsk::Choices {
        choices: CHOICES.map(String::from).into(),
        recommended: 0,
        details: vec![
            Some(format!("{who} picks it up again now.")),
            Some("Leave it as it is. OmegaStar asks you again in a week.".into()),
            Some("Close it. Nothing more is done on it.".into()),
        ],
    };
    let card = Card::new(&format!("{how}: {}. Carry on?", work.title.trim_end_matches(['.', '?', '!'])), Some(why), Some(key(&work.id)), choices);
    (work.asked_at, work.ask_after, work.parked, work.was_settled) = (Some(at), None, false, thread.root.archived_at.is_some());
    let (line, on) = put(db, thread, card, at)?;
    work.asked_on = Some(on);
    db.save_work(work)?;
    Ok(line)
}

/// Puts `card` on the newest finished turn of `thread` and brings the conversation back to the Inbox. An earlier line
/// about the same piece still waiting there gives way to it. While the first message is still being worked on, that run
/// holds the line and its end keeps it (`keep`). Returns the line, and the run it is on.
fn put(db: &Store, thread: Thread, card: Card, at: Ts) -> Result<(Line, String)> {
    let root = thread.root.id.clone();
    let mut turns: Vec<Run> = thread.into_turns().collect();
    let on = turns.iter().rposition(|r| r.state.is_finished()).unwrap_or(0);
    let card = Card { said_at: Some(at), ..card };
    let mut changed = vec![];
    for (i, r) in turns.iter_mut().enumerate() {
        let before = r.clone();
        for c in r.cards.iter_mut().filter(|c| c.waiting() && c.key == card.key) {
            r.needs_you.retain(|m| *m != c.message);
            (c.back_at, c.parked) = (None, false);
            c.answer = Some(CardAnswer { at, how: AnswerHow::Replaced, text: card.message.clone(), held: false });
        }
        if i == on {
            r.cards.push(card.clone());
            r.needs_you.push(card.message.clone());
        }
        if i == on || i == 0 {
            r.archived_at = None;
        }
        if *r != before {
            db.save_run(r)?;
            changed.push(r.clone());
        }
    }
    let on = turns.swap_remove(on).id;
    Ok((Line { changed, root, message: card.message, why: card.why.unwrap_or_default() }, on))
}

/// Settles the cards that ask about a piece of work and no longer need an answer: one whose piece has been closed, or
/// has moved since it asked, is withdrawn. Returns the runs it changed, and how many such cards still wait on you.
pub(super) fn settle_asks(db: &Store, at: Ts) -> Result<(Vec<Run>, usize)> {
    let (mut changed, mut open) = (vec![], 0);
    for mut work in db.asked_work()? {
        let Some(mut run) = work.asked_on.as_deref().map(|id| db.run(id)).transpose()?.flatten().map(|r| r.run) else { continue };
        if let Some(c) = run.cards.iter_mut().rev().find(|c| asks_about(c) == Some(work.id.as_str())) {
            if c.waiting() {
                if work.state == WorkState::Open && !db.work_moved_since(&work.id, c.said_at.unwrap_or(at))? {
                    open += usize::from(c.pending());
                    continue;
                }
                (c.back_at, c.parked, c.discussing) = (None, false, false);
                c.answer = Some(CardAnswer { at, how: AnswerHow::Withdrawn, text: String::new(), held: false });
                let message = c.message.clone();
                run.needs_you.retain(|m| *m != message);
                db.save_run(&run)?;
                changed.push(run);
            } else {
                // You answered in your own words, or settled the chat while you discussed it: that closes the card, not
                // the piece, so you are asked again if nothing comes of it.
                let settled = c.answer.as_ref().is_some_and(|a| a.how == AnswerHow::Settled);
                (work.asked_at, work.ask_after) = (None, Some(at + if settled { PARKED_FOR } else { STILL_AFTER }));
            }
        }
        work.asked_on = None;
        db.save_work(&work)?;
    }
    Ok((changed, open))
}

/// What your answer to a card that asks about a piece of work does to the piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    CarryOn,
    Park,
    Drop,
}

/// Your answer to a card that asks about a piece of work (`asks_about`), for `Office::answer_card` to carry out.
pub(super) struct Decided {
    work: String,
    what: Decision,
}

/// What `reply` to `card` decides about the piece of work it asks about. None for any other card, and for an answer that
/// decides nothing, such as Later or your own words.
pub(super) fn decided(card: &Card, reply: &CardReply) -> Option<Decided> {
    let what = match reply {
        CardReply::Choice { index: 0 } => Decision::CarryOn,
        CardReply::Choice { index: 1 } => Decision::Park,
        // A phone offers No on every choice: it means drop it, here too.
        CardReply::Choice { index: 2 } | CardReply::Reject => Decision::Drop,
        _ => return None,
    };
    Some(Decided { work: asks_about(card)?.to_string(), what })
}

/// Whether your answer `reply` to `card` needs no run: OmegaStar parks or drops a piece of work itself, and Later on a
/// card that asks about one only waits.
pub(super) fn needs_no_run(card: &Card, reply: &CardReply) -> bool {
    asks_about(card).is_some() && !matches!(reply, CardReply::Choice { index: 0 } | CardReply::Text { .. })
}

/// Closes `work` as dropped by you, with the checks and waits still to come in it: nothing more is done on it.
pub(super) fn drop_piece(db: &Store, work: &mut Work, ceo: &str, at: Ts) -> Result<()> {
    for mut c in db.open_checks_in_work(std::slice::from_ref(&work.id))? {
        (c.state, c.closed_at) = (CheckState::Dropped, Some(at));
        db.save_check(&c)?;
    }
    let owner = work.owner.clone();
    work::close(db, work, WorkState::Dropped, format!("{ceo} dropped it."), &owner, at)?;
    Ok(())
}

impl Decided {
    /// The piece Carry on starts again, which the run it starts belongs to.
    pub(super) fn carries_on(&self) -> Option<&str> {
        (self.what == Decision::CarryOn).then_some(self.work.as_str())
    }

    /// What the card says came of it, which on Carry on is also what the employee is told.
    pub(super) fn told(&self, ceo: &str) -> String {
        match self.what {
            Decision::CarryOn => format!("{ceo} says to carry on. Open it with `my_work` (id `{}`), see where it stopped, do the next step now, and say here what you did and what comes next.", self.work),
            Decision::Park => "Parked for a week.".into(),
            Decision::Drop => "Dropped.".into(),
        }
    }

    /// Carries it out on the piece, inside the transaction that saves your answer. Returns the chat to settle again: the
    /// card alone had brought it back.
    pub(super) fn carry_out(&self, db: &Store, ceo: &str, at: Ts) -> Result<Option<String>> {
        let Some(mut work) = db.work(&self.work)? else { return Ok(None) };
        let on = work.asked_on.take();
        match self.what {
            Decision::CarryOn => (work.asked_at, work.ask_after) = (None, Some(at + STILL_AFTER)),
            Decision::Park => (work.asked_at, work.ask_after, work.parked) = (None, Some(at + PARKED_FOR), true),
            Decision::Drop if work.state == WorkState::Open => drop_piece(db, &mut work, ceo, at)?,
            Decision::Drop => {}
        }
        db.save_work(&work)?;
        Ok(on.filter(|_| work.was_settled && self.what != Decision::CarryOn))
    }
}

/// Gives `run`, about to be saved over its stored copy, the lines put on that copy while it worked.
pub(super) fn keep(db: &Store, run: &mut Run) {
    let Ok(Some(stored)) = db.run(&run.id) else { return };
    for c in stored.run.cards.into_iter().filter(is_line) {
        if run.cards.iter().any(|x| x.key == c.key && x.message == c.message) {
            continue;
        }
        if c.pending() {
            run.needs_you.push(c.message.clone());
        }
        run.cards.push(c);
    }
}

/// `text` in at most `max` characters: the whole sentences that fit, else cut at a word. Pure.
fn cut(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: Vec<char> = text.chars().take(max + 1).collect();
    let ends = |i: usize| matches!(head[i], '。' | '！' | '？') || (matches!(head[i], '.' | '!' | '?') && head.get(i + 1) == Some(&' '));
    if let Some(i) = (0..max).rev().find(|&i| ends(i)) {
        return head[..=i].iter().collect();
    }
    let word = (1..max).rev().find(|&i| head[i] == ' ').unwrap_or(max - 1);
    let kept: String = head[..word].iter().collect();
    format!("{}…", kept.trim_end_matches([' ', ',', ';', ':']))
}

impl Office {
    /// Withdraws the cards about pieces of work that moved on by themselves (`settle_asks`), then asks you about the ones
    /// that stand still (`stood_still`). Not while you paused the office: then nothing is meant to move.
    pub(super) fn ask_what_stands_still(&self, at: Ts) -> Result<()> {
        let (settled, lines) = {
            let db = self.db();
            if db.settings()?.is_some_and(|s| s.paused) {
                return Ok(());
            }
            db.tx(|| {
                let (settled, open) = settle_asks(&db, at)?;
                Ok((settled, stood_still(&db, at, ASKS_AT_ONCE.saturating_sub(open))?))
            })?
        };
        for r in &settled {
            self.sink().run_updated(r);
        }
        self.show_lines(lines);
        Ok(())
    }

    /// Shows lines just saved: their runs on every screen, and a desktop notification for each unless you are in that
    /// conversation now, where it shows anyway.
    pub(super) fn show_lines(&self, lines: Vec<Line>) {
        for l in lines {
            for r in &l.changed {
                self.sink().run_updated(r);
            }
            if !self.in_live_conversation(&l.root, now()).unwrap_or(false) {
                self.sink().notify(&l.message, &l.why);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::fixtures::{program, saved_run, task, Told};
    use crate::office::fixtures::{employee, held_office, office, saved, standup, Office0};

    /// The office on `o`'s store with a Claude Code that waits for `go`, then prints `answer`, and what it tells your
    /// desktop.
    async fn opened(o: &Office0) -> (Office, Arc<Told>) {
        let claude = o.dir.join("claude");
        let script = "#!/bin/sh\nd=\"$(dirname \"$0\")\"\ni=0\nwhile [ ! -f \"$d/go\" ] && [ $i -lt 600 ]; do sleep 0.05; i=$((i+1)); done\ncat \"$d/answer\"\n";
        program(&claude, script);
        let settings = AppSettings { claude_path: Some(claude.display().to_string()), ..o.db.settings().unwrap().unwrap_or_default() };
        o.db.set_settings(&settings).unwrap();
        let told = Arc::new(Told::default());
        let office = Office::open(o.dir.clone(), told.clone(), Build::new("0.0.0".into())).await.unwrap();
        *lock(&office.0.account) = Some((now(), None));
        for e in o.db.employees().unwrap() {
            own_skills::scaffold_role_skill(&office.skills_dir(&e.id), &e, &[]).unwrap();
        }
        (office, told)
    }

    /// How a run's Claude Code ends: well, or broken with `error`.
    fn result(error: Option<&str>) -> String {
        json!({ "type": "result", "subtype": "success", "is_error": error.is_some(), "num_turns": 1, "duration_ms": 900, "result": error.unwrap_or("Done.") }).to_string()
    }

    /// Waits until run `id` is in a state `is` accepts.
    async fn until(office: &Office, id: &str, is: impl Fn(RunState) -> bool) {
        for _ in 0..600 {
            if is(office.run(id).unwrap().state) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let run = office.run(id).unwrap();
        panic!("run {id} is still {:?}: {:?}", run.state, run.error);
    }

    /// Queues a run of `e`'s, does `during` while it works, then lets it end as `answer` says, and gives it back.
    async fn works(office: &Office, dir: &Path, e: &Employee, kind: RunKind, work: Option<&str>, answer: &str, during: impl FnOnce(&Run)) -> Run {
        let _ = fs::remove_file(dir.join("go"));
        fs::write(dir.join("answer"), answer).unwrap();
        let mut run = Run::new(&e.id, kind, "Go on.".into(), now());
        run.work = work.map(String::from);
        assert!(office.db().insert_run(&run, &run.id).unwrap());
        office.pump();
        until(office, &run.id, |s| s == RunState::Running).await;
        during(&run);
        fs::write(dir.join("go"), "").unwrap();
        until(office, &run.id, |s| s != RunState::Running).await;
        // Its end tells the desktop just after it saves the run.
        tokio::time::sleep(Duration::from_millis(100)).await;
        office.run(&run.id).unwrap()
    }

    /// A conversation you started with `e` two days ago, in the Archive.
    fn asked(db: &Store, e: &Employee) -> Run {
        let mut root = saved_run(db, e, task("The listing"), "Get the Android listing live.", RunState::Succeeded, 2880, None);
        root.archived_at = Some(now());
        db.save_run(&root).unwrap();
        root
    }

    /// The piece of work "Android store listing", begun in run `run` of `e`'s.
    fn begun(office: &Office, run: &Run, e: &Employee) -> String {
        office.track_work_tool(&run.id, e, "", "Android store listing", "", &[], "").unwrap()["work"].as_str().unwrap().to_string()
    }

    /// The lines on run `id`: each with what it says, and whether you have still to see it.
    fn lines(db: &Store, id: &str) -> Vec<(String, String, bool)> {
        saved(db, id).cards.iter().filter(|c| is_line(c)).map(|c| (c.message.clone(), c.why.clone().unwrap(), c.pending())).collect()
    }

    /// One unseen line.
    fn line(message: &str, why: &str) -> Vec<(String, String, bool)> {
        vec![(message.into(), why.into(), true)]
    }

    #[tokio::test]
    async fn work_closed_in_a_routine_says_so_once_in_the_conversation_that_asked_for_it() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let root = asked(&o.db, &ada);
        let reply = RunKind::Reply { to_run_id: root.id.clone(), label: "The listing".into(), task: true, card: false };
        let turn = saved_run(&o.db, &ada, reply, "And the price?", RunState::Succeeded, 2000, Some(&root.id));
        let (office, told) = opened(&o).await;
        let id = begun(&office, &root, &ada);

        let ran = works(&office, &o.dir, &ada, standup("s1"), None, &result(None), |run| {
            office.work_done_tool(&run.id, &ada, &id, "The `listing` is live. It has five screenshots.", false).unwrap();
            assert!(lines(&o.db, &turn.id).is_empty(), "not before the run that closed it ends");
        })
        .await;

        assert_eq!((ran.state, ran.error), (RunState::Succeeded, None));
        assert_eq!(lines(&o.db, &turn.id), line("Done: Android store listing", "The listing is live. It has five screenshots."), "on the newest finished turn");
        assert!(lines(&o.db, &root.id).is_empty() && lines(&o.db, &ran.id).is_empty());
        assert_eq!(saved(&o.db, &root.id).archived_at, None, "the conversation is back in the Inbox");
        assert_eq!(saved(&o.db, &turn.id).needs_you, vec!["Done: Android store listing".to_string()]);
        assert_eq!(*lock(&told.0), vec!["The listing is live. It has five screenshots.".to_string()]);

        drop(office);
        let (_office, told) = opened(&o).await;
        assert_eq!(lines(&o.db, &turn.id).len(), 1, "a restart does not say it again");
        assert!(lock(&told.0).is_empty());
    }

    #[tokio::test]
    async fn work_closed_in_its_own_conversation_or_begun_by_a_routine_gets_no_line() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let root = asked(&o.db, &ada);
        let routine = saved_run(&o.db, &ada, standup("s1"), "Stand-up.", RunState::Succeeded, 2000, None);
        let (office, told) = opened(&o).await;
        let (here, routines) = (begun(&office, &root, &ada), begun(&office, &routine, &ada));

        let reply = RunKind::Reply { to_run_id: root.id.clone(), label: "The listing".into(), task: true, card: false };
        let turn = works(&office, &o.dir, &ada, reply, None, &result(None), |run| {
            office.work_done_tool(&run.id, &ada, &here, "It is live.", false).unwrap();
        })
        .await;
        let sweep = works(&office, &o.dir, &ada, standup("s2"), None, &result(None), |run| {
            office.work_done_tool(&run.id, &ada, &routines, "Swept.", false).unwrap();
        })
        .await;

        for id in [&root.id, &turn.id, &routine.id, &sweep.id] {
            assert!(lines(&o.db, id).is_empty());
        }
        assert!(lock(&told.0).is_empty());
    }

    #[tokio::test]
    async fn a_colleague_who_came_to_own_it_drops_it_and_the_conversation_hears_why() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let bo = employee(&o.db, "Bo", None);
        let root = asked(&o.db, &ada);
        let (office, _) = opened(&o).await;
        let id = begun(&office, &root, &ada);
        office.track_work_tool(&root.id, &ada, &id, "", "Bo", &[], "").unwrap();

        let asks = RunKind::Asked { parent_run_id: root.id.clone(), asked_by: ada.id.clone(), task: true };
        works(&office, &o.dir, &bo, asks, Some(&id), &result(None), |run| {
            office.work_done_tool(&run.id, &bo, &id, &format!("Abandonné: le café a fermé. {}", "é".repeat(200)), true).unwrap();
        })
        .await;

        assert_eq!(lines(&o.db, &root.id), line("Dropped: Android store listing", "Abandonné: le café a fermé."));
    }

    #[tokio::test]
    async fn a_run_that_told_you_itself_leaves_nothing_to_add() {
        for card_first in [true, false] {
            let o = office();
            let ada = employee(&o.db, "Ada", None);
            let root = asked(&o.db, &ada);
            let (office, _) = opened(&o).await;
            let id = begun(&office, &root, &ada);

            works(&office, &o.dir, &ada, standup("s1"), Some(&id), &result(None), |run| {
                let news = || office.ask_card(&run.id, &ada, Card::new("The listing is live", None, Some("ask:listing".into()), CardAsk::News), false).unwrap();
                if card_first {
                    news();
                }
                office.work_done_tool(&run.id, &ada, &id, "The listing is live.", false).unwrap();
                if !card_first {
                    news();
                }
            })
            .await;
            assert!(lines(&o.db, &root.id).is_empty(), "card first: {card_first}");
        }
    }

    #[tokio::test]
    async fn a_card_that_asks_you_for_something_does_not_count_as_telling_you() {
        for case in ["a chore", "a question"] {
            let o = office();
            let ada = employee(&o.db, "Ada", None);
            let root = asked(&o.db, &ada);
            let (office, _) = opened(&o).await;
            let id = begun(&office, &root, &ada);

            works(&office, &o.dir, &ada, standup("s1"), Some(&id), &result(None), |run| {
                if case == "a chore" {
                    office.raise_chrome_chore(&run.id, "It could not open the page.").unwrap();
                } else {
                    office.ask_card(&run.id, &ada, Card::new("Which plan is the studio on?", None, Some("ask:plan".into()), CardAsk::Question), false).unwrap();
                }
                office.work_done_tool(&run.id, &ada, &id, "The listing is live.", false).unwrap();
            })
            .await;
            assert_eq!(lines(&o.db, &root.id), line("Done: Android store listing", "The listing is live."), "{case}");
        }
    }

    #[tokio::test]
    async fn a_line_on_a_turn_days_old_brings_its_conversation_up_as_new() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let root = asked(&o.db, &ada);
        let (office, _) = opened(&o).await;
        let id = begun(&office, &root, &ada);
        let before = now();

        works(&office, &o.dir, &ada, standup("s1"), None, &result(None), |run| {
            office.work_done_tool(&run.id, &ada, &id, "It is live.", false).unwrap();
        })
        .await;
        let root = saved(&o.db, &root.id);
        assert!(root.ended_at.unwrap() < before);
        let thread = Thread::new(root, vec![]);
        let activity = threads::activity_at(&thread);
        assert!(activity >= before);
        assert_eq!(thread.root.cards[0].said_at, Some(activity));
    }

    #[tokio::test]
    async fn in_a_conversation_you_are_in_the_line_shows_with_no_desktop_notification() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let mut root = asked(&o.db, &ada);
        root.replied_at = Some(now());
        o.db.save_run(&root).unwrap();
        let (office, told) = opened(&o).await;
        let id = begun(&office, &root, &ada);

        works(&office, &o.dir, &ada, standup("s1"), None, &result(None), |run| {
            office.work_done_tool(&run.id, &ada, &id, "It is live.", false).unwrap();
        })
        .await;
        assert_eq!(lines(&o.db, &root.id), line("Done: Android store listing", "It is live."));
        assert!(lock(&told.0).is_empty());
    }

    #[tokio::test]
    async fn a_first_message_still_being_worked_on_keeps_the_line_through_its_end() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let bo = employee(&o.db, "Bo", None);
        let (office, _) = opened(&o).await;
        fs::write(o.dir.join("answer"), result(None)).unwrap();
        let root = Run::new(&ada.id, task("The listing"), "Get the listing live.".into(), now());
        assert!(o.db.insert_run(&root, &root.id).unwrap());
        office.pump();
        until(&office, &root.id, |s| s == RunState::Running).await;
        let id = begun(&office, &root, &ada);
        office.track_work_tool(&root.id, &ada, &id, "", "Bo", &[], "").unwrap();
        let mut closing = saved_run(&o.db, &bo, standup("s1"), "Stand-up.", RunState::Running, 0, None);
        office.work_done_tool(&closing.id, &bo, &id, "It is live.", false).unwrap();
        (closing.state, closing.ended_at) = (RunState::Succeeded, Some(now()));
        o.db.tx(|| {
            o.db.save_run(&closing)?;
            Ok(at_end(&o.db, &closing, now()))
        })
        .unwrap();
        assert_eq!(saved(&o.db, &root.id).state, RunState::Running);

        fs::write(o.dir.join("go"), "").unwrap();
        until(&office, &root.id, |s| s == RunState::Succeeded).await;
        assert_eq!(lines(&o.db, &root.id), line("Done: Android store listing", "It is live."));
        assert_eq!(saved(&o.db, &root.id).needs_you, vec!["Done: Android store listing".to_string()]);
    }

    #[tokio::test]
    async fn work_closed_just_before_omegastar_stopped_is_said_once_when_it_starts_again() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let (finished, cut_off) = (asked(&o.db, &ada), asked(&o.db, &ada));
        let closing: Vec<Run> = (0..2).map(|i| saved_run(&o.db, &ada, standup(&format!("s{i}")), "Stand-up.", RunState::Running, 1, None)).collect();
        // Opening settles what was running, so both go back to work once the pieces are begun.
        let (office, _) = opened(&o).await;
        let works = [begun(&office, &finished, &ada), begun(&office, &cut_off, &ada)];
        for (run, id) in closing.iter().zip(&works) {
            o.db.save_run(run).unwrap();
            office.work_done_tool(&run.id, &ada, id, "It is live.", false).unwrap();
        }
        drop(office);
        // The first had its answer when OmegaStar stopped, the second carries on.
        let dir = o.dir.join("runs").join(&closing[0].id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(TRANSCRIPT), result(None) + "\n").unwrap();
        let _ = fs::remove_file(o.dir.join("go"));
        fs::write(o.dir.join("answer"), result(None)).unwrap();

        let (office, told) = opened(&o).await;
        assert_eq!(lines(&o.db, &finished.id), line("Done: Android store listing", "It is live."));
        assert!(lines(&o.db, &cut_off.id).is_empty(), "its run is not over");
        fs::write(o.dir.join("go"), "").unwrap();
        office.pump();
        until(&office, &closing[1].id, |s| s == RunState::Succeeded).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(lines(&o.db, &cut_off.id), line("Done: Android store listing", "It is live."));
        assert_eq!(lock(&told.0).len(), 2);
    }

    /// Sets `e` a check on piece `id`, five days out, from run `run`, and gives back the kind of the run it makes.
    fn check_set(office: &Office, run: &Run, e: &Employee, id: &str) -> RunKind {
        office.check_later_tool(&run.id, e, &json!({ "what": "Is it live?", "how": "Open the store.", "inDays": 5, "work": id })).unwrap();
        let check = office.db().open_checks_in_work(&[id.to_string()]).unwrap().remove(0);
        standup(&format!("check:{}", check.id))
    }

    #[tokio::test]
    async fn a_check_that_breaks_says_what_stopped_and_what_comes_of_it_later_takes_its_place() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let root = asked(&o.db, &ada);
        let (office, told) = opened(&o).await;
        let id = begun(&office, &root, &ada);
        let check = check_set(&office, &root, &ada, &id);

        works(&office, &o.dir, &ada, check, Some(&id), &result(Some("ENOSPC: No space left on device, write")), |_| ()).await;
        let why = "Ada was on it, but the disk is full.";
        let asked = "Stopped: Android store listing. Carry on?";
        assert_eq!(lines(&o.db, &root.id), line(asked, why));
        assert!(saved(&o.db, &root.id).has_open_card(), "it waits for your answer");
        assert_eq!(saved(&o.db, &root.id).archived_at, None);
        assert_eq!(*lock(&told.0), vec![why.to_string()]);

        works(&office, &o.dir, &ada, standup("s1"), None, &result(None), |run| {
            office.work_done_tool(&run.id, &ada, &id, "It is live.", false).unwrap();
        })
        .await;
        let said = [(asked.to_string(), why.to_string(), false), ("Done: Android store listing".to_string(), "It is live.".to_string(), true)];
        assert_eq!(lines(&o.db, &root.id), said);
        assert_eq!(saved(&o.db, &root.id).needs_you, vec!["Done: Android store listing".to_string()], "one line to read");
    }

    #[tokio::test]
    async fn a_run_that_goes_again_or_is_heard_of_elsewhere_says_nothing_when_it_breaks() {
        let limit = r#"{"type":"result","subtype":"success","is_error":true,"num_turns":1,"duration_ms":530,"result":"You have hit your limit.","api_error_status":429,"api_error":"usage_limit_reached"}"#;
        let broken = result(Some("It broke."));
        for case in ["usage limit", "stopped by you", "routine", "hand-off", "own conversation"] {
            let o = office();
            let ada = employee(&o.db, "Ada", None);
            let bo = employee(&o.db, "Bo", None);
            let root = asked(&o.db, &ada);
            let (office, _) = opened(&o).await;
            let id = begun(&office, &root, &ada);
            let (who, kind) = match case {
                "routine" => (&ada, standup("s1")),
                "hand-off" => (&bo, RunKind::Asked { parent_run_id: root.id.clone(), asked_by: ada.id.clone(), task: true }),
                "own conversation" => (&ada, RunKind::Reply { to_run_id: root.id.clone(), label: "The listing".into(), task: true, card: true }),
                _ => (&ada, check_set(&office, &root, &ada, &id)),
            };
            let ran = works(&office, &o.dir, who, kind, Some(&id), if case == "usage limit" { limit } else { &broken }, |run| {
                if case == "stopped by you" {
                    office.cancel_run(&run.id).unwrap();
                }
            })
            .await;
            let state = match case {
                "usage limit" => RunState::Queued,
                "stopped by you" => RunState::Cancelled,
                _ => RunState::Failed,
            };
            assert_eq!(ran.state, state, "{case}");
            for r in std::iter::once(root.id.clone()).chain(o.db.runs_in_work(&[id]).unwrap().into_iter().map(|r| r.id)) {
                assert!(lines(&o.db, &r).is_empty(), "{case}");
            }
        }
    }

    #[test]
    fn a_limit_that_never_lifted_and_an_answer_still_to_come_again_say_nothing() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let bo = employee(&o.db, "Bo", None);
        let root = asked(&o.db, &ada);
        let work = Work { id: "w1".into(), ..Work::new("Android store listing".into(), &ada.id, &root.id, now()) };
        o.db.save_work(&work).unwrap();
        let answered = RunKind::Answered { asked_run_id: "gone".into(), from: bo.id.clone(), task: true, chat: false, thread: None };
        let said = |kind: RunKind, limited: bool, redelivered: u32| {
            let mut run = saved_run(&o.db, &ada, kind, "Go on.", RunState::Failed, 0, None);
            (run.work, run.limited, run.redelivered) = (Some("w1".into()), limited, redelivered);
            at_end(&o.db, &run, now()).len()
        };
        assert_eq!(said(RunKind::Manual, true, 0), 0);
        assert_eq!(said(RunKind::Manual, false, 0), 1);
        assert_eq!(said(answered.clone(), false, handoffs::REDELIVERIES - 1), 0);
        assert_eq!(said(answered, false, handoffs::REDELIVERIES), 1);
    }

    /// What the card that asks about the piece in `asked` is called.
    const ASKED: &str = "Not moving: Android store listing. Carry on?";

    #[tokio::test]
    async fn work_that_stands_still_for_a_day_asks_once_and_waits_until_it_moves_again() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let root = asked(&o.db, &ada);
        let (office, told) = opened(&o).await;
        let id = begun(&office, &root, &ada);
        let begun_at = now();
        let after = |hours: i64| begun_at + chrono::Duration::hours(hours);

        office.tick(after(23)).unwrap();
        assert!(lines(&o.db, &root.id).is_empty());
        office.tick(after(25)).unwrap();
        assert_eq!(lines(&o.db, &root.id), line(ASKED, "Ada last said: Ada did it."));
        assert_eq!(saved(&o.db, &root.id).archived_at, None);
        drop(office);
        let (office, _) = opened(&o).await;
        for hours in [26, 24 * 9] {
            office.tick(after(hours)).unwrap();
            assert_eq!((lines(&o.db, &root.id).len(), lock(&told.0).len()), (1, 1), "once, a restart between or not, and it stays");
            assert!(saved(&o.db, &root.id).has_open_card());
        }

        // A question about the card moves nothing. Anything else made in the piece does, and the card goes.
        let mut moved = saved_run(&o.db, &ada, standup("s1"), "Stand-up.", RunState::Succeeded, -24 * 9 * 60, None);
        (moved.work, moved.about_card) = (Some(id), true);
        o.db.save_run(&moved).unwrap();
        office.tick(after(24 * 9 + 1)).unwrap();
        assert!(saved(&o.db, &root.id).has_open_card());
        moved.about_card = false;
        o.db.save_run(&moved).unwrap();
        office.tick(after(24 * 9 + 2)).unwrap();
        let card = saved(&o.db, &root.id).cards.remove(0);
        assert_eq!(card.answer.map(|a| a.how), Some(AnswerHow::Withdrawn));
        assert!(saved(&o.db, &root.id).needs_you.is_empty());
        office.tick(after(24 * 9 + 23)).unwrap();
        assert_eq!(lines(&o.db, &root.id).len(), 1, "23 hours after it moved");
        office.tick(after(24 * 9 + 26)).unwrap();
        assert_eq!(lines(&o.db, &root.id).len(), 2, "it stopped again, so you are asked again");
    }

    #[tokio::test]
    async fn your_answer_carries_a_piece_on_parks_it_or_drops_it() {
        for (reply, sends) in [(CardReply::Choice { index: 0 }, true), (CardReply::Choice { index: 1 }, false), (CardReply::Choice { index: 2 }, false), (CardReply::Reject, false)] {
            let o = office();
            let ada = employee(&o.db, "Ada", None);
            let bo = employee(&o.db, "Bo", None);
            let root = asked(&o.db, &ada);
            let office = held_office(&o).await;
            let id = begun(&office, &root, &ada);
            office.track_work_tool(&root.id, &ada, &id, "", "", &["Bo"], "").unwrap();
            let still = now() + chrono::Duration::hours(25);
            office.ask_what_stands_still(still).unwrap();
            assert_eq!(saved(&o.db, &root.id).archived_at, None, "{reply:?}");

            let sent = office.answer_card(&root.id, 0, reply.clone()).unwrap();
            let (card, work) = (saved(&o.db, &root.id).cards.remove(0), o.db.work(&id).unwrap().unwrap());
            assert!(!card.waiting() && work.asked_on.is_none(), "{reply:?}");
            assert_eq!(sent.len(), usize::from(sends), "{reply:?}");
            assert_eq!(saved(&o.db, &root.id).archived_at.is_some(), !sends, "{reply:?}: only the card had brought the chat back");
            office.ask_what_stands_still(still + chrono::Duration::days(2)).unwrap();
            match reply {
                CardReply::Choice { index: 0 } => {
                    assert!(sent[0].prompt.contains(&format!("Your card: \"{ASKED}\"\nPat says to carry on. Open it with `my_work` (id `{id}`)")), "{}", sent[0].prompt);
                    assert_eq!((sent[0].reply_to(), sent[0].work.as_deref()), (Some(root.id.as_str()), Some(id.as_str())));
                }
                CardReply::Choice { index: 1 } => {
                    assert_eq!((work.state, card.answer.unwrap().text.as_str()), (WorkState::Open, "Parked for a week."));
                    assert_eq!(lines(&o.db, &root.id).len(), 1, "left alone");
                    office.ask_what_stands_still(now() + chrono::Duration::days(8)).unwrap();
                    assert_eq!(lines(&o.db, &root.id).len(), 2, "and asked about again once the week is up");
                }
                _ => {
                    assert_eq!((work.state, work.result.as_deref()), (WorkState::Dropped, Some("Pat dropped it.")));
                    assert_eq!(o.db.unread_news(&bo.id).unwrap().len(), 1, "who waited on it hears");
                    assert_eq!(lines(&o.db, &root.id).len(), 1);
                }
            }
        }
    }

    #[tokio::test]
    async fn a_pile_of_still_work_is_asked_about_a_few_at_a_time() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let roots: Vec<Run> = (0..ASKS_AT_ONCE + 2).map(|_| asked(&o.db, &ada)).collect();
        let office = held_office(&o).await;
        for root in &roots {
            begun(&office, root, &ada);
        }
        let open = || roots.iter().filter(|r| saved(&o.db, &r.id).has_open_card()).count();
        let mut at = now() + chrono::Duration::days(3);
        office.ask_what_stands_still(at).unwrap();
        assert_eq!(open(), ASKS_AT_ONCE);
        at += chrono::Duration::hours(1);
        office.ask_what_stands_still(at).unwrap();
        assert_eq!(open(), ASKS_AT_ONCE);
        let one = roots.iter().find(|r| saved(&o.db, &r.id).has_open_card()).unwrap();
        office.answer_card(&one.id, 0, CardReply::Choice { index: 2 }).unwrap();
        office.ask_what_stands_still(at).unwrap();
        assert_eq!(open(), ASKS_AT_ONCE, "an answer makes room for the next");
    }

    #[tokio::test]
    async fn a_line_goes_to_the_chat_still_open_in_the_piece() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let (began, other) = (asked(&o.db, &ada), asked(&o.db, &ada));
        o.db.save_run(&Run { archived_at: None, ..saved(&o.db, &other.id) }).unwrap();
        let (office, _) = opened(&o).await;
        let id = begun(&office, &began, &ada);
        office.my_work_tool(&other.id, &ada, &id).unwrap();
        works(&office, &o.dir, &ada, standup("s1"), None, &result(None), |run| {
            office.work_done_tool(&run.id, &ada, &id, "It is live.", false).unwrap();
        })
        .await;
        assert_eq!(lines(&o.db, &other.id), line("Done: Android store listing", "It is live."));
        assert!(lines(&o.db, &began.id).is_empty() && saved(&o.db, &began.id).archived_at.is_some(), "the one you settled is left alone");
    }

    #[tokio::test]
    async fn work_waiting_on_something_says_nothing() {
        for case in ["a check", "your card", "your card in its chat", "your card, later", "a queued run", "a turn", "paused", "closed", "a routine's"] {
            let o = office();
            let ada = employee(&o.db, "Ada", None);
            let root = asked(&o.db, &ada);
            let (office, _) = opened(&o).await;
            let start = if case == "a routine's" { saved_run(&o.db, &ada, standup("s0"), "Stand-up.", RunState::Succeeded, 60, None) } else { root.clone() };
            let id = begun(&office, &start, &ada);
            let at = now() + chrono::Duration::hours(25);
            let mut run = saved_run(&o.db, &ada, standup("s1"), "Stand-up.", RunState::Succeeded, 0, None);
            run.work = Some(id.clone());
            match case {
                "a check" => {
                    check_set(&office, &root, &ada, &id);
                }
                "your card" | "your card, later" => {
                    let mut card = Card::new("Which price?", None, Some("price".into()), CardAsk::Question);
                    card.back_at = (case == "your card, later").then(|| at + chrono::Duration::days(1));
                    run.cards.push(card);
                }
                "your card in its chat" => {
                    let card = Card::new("Which price?", None, Some("price".into()), CardAsk::Question);
                    o.db.save_run(&Run { cards: vec![card], ..saved(&o.db, &root.id) }).unwrap();
                }
                "a queued run" => {
                    run.state = RunState::Queued;
                    run.not_before = Some(at + chrono::Duration::days(1));
                }
                "a turn" => {
                    let reply = RunKind::Reply { to_run_id: root.id.clone(), label: "The listing".into(), task: true, card: false };
                    let mut turn = saved_run(&o.db, &ada, reply, "And the price?", RunState::Queued, 0, Some(&root.id));
                    turn.not_before = Some(at + chrono::Duration::days(1));
                    o.db.save_run(&turn).unwrap();
                }
                "paused" => {
                    office.set_paused(true).unwrap();
                }
                "closed" => {
                    office.work_done_tool(&root.id, &ada, &id, "It is live.", false).unwrap();
                }
                _ => (),
            }
            o.db.save_run(&run).unwrap();

            office.ask_what_stands_still(at).unwrap();
            for r in [&root.id, &start.id, &run.id] {
                assert!(lines(&o.db, r).is_empty(), "{case}");
            }
        }
    }

    #[test]
    fn a_result_is_cut_at_a_sentence_or_a_word() {
        assert_eq!(cut("It is live.", 20), "It is live.");
        assert_eq!(cut("It is live. It has five screenshots.", 20), "It is live.");
        assert_eq!(cut("Version 1.2 is out, with screenshots", 22), "Version 1.2 is out…");
        assert_eq!(cut("Terminé. Le café a rouvert ses portes", 12), "Terminé.");
        assert_eq!(cut("完成。上架了新的截图", 6), "完成。");
        assert_eq!(cut("上架了新的截图和说明文字", 6), "上架了新的…");
    }
}
