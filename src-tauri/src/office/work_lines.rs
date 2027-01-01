//! What a chat of yours hears about a piece of work that is in it, written from the piece itself, so nothing rests on an
//! employee remembering to say it: a line when the piece is closed in another run, and a card from OmegaStar that asks
//! what to do with it when it broke or stands still with nothing scheduled in it. The card waits until you answer it, or
//! until the piece moves, or something is scheduled in it, by itself.

use super::*;

/// Most characters under a line, as `notify` allows an employee.
const WHY_CHARS: usize = 140;

/// Most characters under a card that asks about a piece of work: why OmegaStar asks, then what was last said in it.
const ASK_WHY_CHARS: usize = 240;

/// How long a piece of work goes without a move before you are asked what to do with it.
pub(super) const STILL_AFTER: chrono::Duration = chrono::Duration::hours(24);
/// How long a piece you parked on an older card (`OLD_CHOICES`) is left alone before you are asked again.
const PARKED_FOR: chrono::Duration = chrono::Duration::days(7);
/// Most pieces standing still that you are asked about at once, newest first, so a long break or a first start brings no
/// pile of them. Each answer makes room for the next.
const ASKS_AT_ONCE: usize = 3;

/// What you can say to a piece that has stopped or stands still, in the order its card offers them: pick it up now, leave
/// it, it is done, stop it. Leave it, which changes nothing and starts no run, is picked before you choose (`LEAVE`).
const CHOICES: [&str; 4] = ["Pick it up now", "Leave it", "It's done", "Stop it"];
/// The choice of `CHOICES` that changes nothing.
const LEAVE: usize = 1;
/// What an older card offered: carry on, park it for a week, drop it. Answers read a card by its labels (`decided`).
const OLD_CHOICES: [&str; 3] = ["Carry on", "Park it", "Drop it"];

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

/// The piece of work `c` asks you what to do with. None for any other card.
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
    ask(db, thread, &mut work, Asking::Stopped, why, at).map(Some)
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

/// A card for each open piece in a chat of yours that has not moved for STILL_AFTER, with nothing on its way or
/// scheduled in it (`scheduled`), once for each time it stops moving. At most `room` of them.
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
        if scheduled(db, &work.id, &checks, at)? {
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
        let tz = office_zone(db)?;
        let reason = "Nothing is scheduled in it, so OmegaStar is checking with you.";
        let why = match last_said(db, &runs)? {
            Some((who, said_at, said)) => {
                let head = format!("{reason} {who} last said on {}: ", day(said_at, &tz));
                let room = ASK_WHY_CHARS.saturating_sub(head.chars().count()).max(40);
                format!("{head}{}", cut(&said, room))
            }
            None => reason.to_string(),
        };
        lines.push(ask(db, thread, &mut work, Asking::Still { since: day(moved, &tz) }, why, at)?);
    }
    Ok(lines)
}

/// `text` with its first letter a capital. Pure.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A day on the office's calendar (`tz`), as a card says it: "21 Dec".
fn day(t: Ts, tz: &chrono_tz::Tz) -> String {
    t.with_timezone(tz).format("%-d %b").to_string()
}

/// Whether something will move piece of work `id`, whose open checks are `checks`, by itself: one of those still to come
/// or due and yet to run (`comes_due`), or a routine that keeps it going and is on (`Schedule::work`).
fn scheduled(db: &Store, id: &str, checks: &[Check], at: Ts) -> Result<bool> {
    Ok(comes_due(db, checks, at)? || db.routines_in_work(&[id.to_string()])?.iter().any(|r| r.enabled))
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

/// The last thing said on a piece with these `runs`, to say where it stands: who said it (their first name), when, and the
/// first line of it.
fn last_said(db: &Store, runs: &[Run]) -> Result<Option<(String, Ts, String)>> {
    let said = |r: &Run| r.summary.as_deref().and_then(|s| s.lines().map(|l| threads::unmark(l.trim().trim_start_matches(['#', '>', '-', '*', ' ']))).find(|l| !l.is_empty()));
    let Some((r, at, line)) = runs.iter().filter_map(|r| Some((r, r.ended_at?, said(r)?))).max_by_key(|(_, at, _)| *at) else { return Ok(None) };
    let who = handoffs::colleague_name(db, &r.employee_id)?;
    Ok(Some((who.split_whitespace().next().unwrap_or("They").to_string(), at, line)))
}

/// Why a card asks about a piece of work.
enum Asking {
    /// Nothing was done on it since `since`, a day as a card says it (`day`).
    Still { since: String },
    /// A run on it broke.
    Stopped,
}

/// What is still set to run in piece of work `id`: the labels of the routines that keep it going and are on, and how many
/// checks and waits are still open in it.
fn still_set(db: &Store, id: &str) -> Result<(Vec<String>, usize)> {
    let ids = [id.to_string()];
    let routines = db.routines_in_work(&ids)?.into_iter().filter(|r| r.enabled).map(|r| format!("\"{}\"", r.label)).collect();
    Ok((routines, db.open_checks_in_work(&ids)?.len()))
}

/// `routines` and `checks` (`still_set`) in a few words, "its routine "Weekly count" and 2 checks still to come", with
/// whether that is more than one thing. None when there is nothing.
fn set_words(routines: &[String], checks: usize) -> Option<(String, bool)> {
    let mut parts = vec![];
    match routines.len() {
        0 => {}
        1 => parts.push(format!("its routine {}", routines[0])),
        _ => parts.push(format!("its routines {}", crate::cards::listed(routines))),
    }
    match checks {
        0 => {}
        1 => parts.push("its check still to come".to_string()),
        n => parts.push(format!("its {n} checks still to come")),
    }
    (!parts.is_empty()).then(|| (parts.join(" and "), routines.len() + checks > 1))
}

/// Asks you in `thread` what to do with `work`, and why (`asking`), with `why` under it. Each choice says what it does to
/// the piece, by name: whose turn it starts, and what it leaves running or turns off.
fn ask(db: &Store, thread: Thread, work: &mut Work, asking: Asking, why: String, at: Ts) -> Result<Line> {
    let who = handoffs::colleague_name(db, &thread.root.employee_id)?;
    let who = who.split_whitespace().next().unwrap_or("They");
    let (routines, checks) = still_set(db, &work.id)?;
    let set = set_words(&routines, checks);
    let done = match &set {
        Some((what, many)) => format!("Closes it as done and tells {who}. {} {}.", capitalized(what), if *many { "keep running" } else { "keeps running" }),
        None => format!("Closes it as done and tells {who}."),
    };
    let mut off = vec![];
    if !routines.is_empty() {
        off.push(format!("turns off {}", set_words(&routines, 0).map(|(w, _)| w).unwrap_or_default()));
    }
    if checks > 0 {
        off.push(format!("drops {}", set_words(&[], checks).map(|(w, _)| w).unwrap_or_default()));
    }
    let stop = match off.is_empty() {
        true => format!("Closes it and tells {who} to do no more on it."),
        false => format!("Closes it, {}, and tells {who} to do no more on it.", off.join(", ")),
    };
    let choices = CardAsk::Choices {
        choices: CHOICES.map(String::from).into(),
        recommended: LEAVE,
        details: vec![
            Some(format!("{who} takes a turn on it now and reports back in this chat.")),
            Some("Nothing changes. You are asked again only if it fails, or moves and then stops again.".into()),
            Some(done),
            Some(stop),
        ],
    };
    let title = work.title.trim_end_matches(['.', '?', '!']);
    let message = match &asking {
        Asking::Still { since } => format!("{title}: nothing done since {since}. What next?"),
        Asking::Stopped => format!("{title}: it stopped. What next?"),
    };
    let card = Card::new(&message, Some(why), Some(key(&work.id)), choices);
    (work.asked_at, work.ask_after, work.parked, work.was_settled) = (Some(at), None, false, thread.root.archived_at.is_some());
    work.asked_broken = matches!(asking, Asking::Stopped);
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

/// Settles the cards that ask about a piece of work and no longer need an answer, withdrawn with why: one whose piece has
/// been closed, has moved since it asked, or, asked because it stood still, is now kept going by a routine that is on.
/// Returns the runs it changed, and how many such cards still wait on you.
pub(super) fn settle_asks(db: &Store, at: Ts) -> Result<(Vec<Run>, usize)> {
    let (mut changed, mut open) = (vec![], 0);
    for mut work in db.asked_work()? {
        let Some(mut run) = work.asked_on.as_deref().map(|id| db.run(id)).transpose()?.flatten().map(|r| r.run) else { continue };
        if let Some(c) = run.cards.iter_mut().rev().find(|c| asks_about(c) == Some(work.id.as_str())) {
            if c.waiting() {
                let kept = || -> Result<bool> { Ok(!work.asked_broken && db.routines_in_work(std::slice::from_ref(&work.id))?.iter().any(|r| r.enabled)) };
                let why = if work.state != WorkState::Open {
                    "It was closed."
                } else if db.work_moved_since(&work.id, c.said_at.unwrap_or(at))? {
                    "It moved again by itself."
                } else if kept()? {
                    "A routine keeps it going."
                } else {
                    open += usize::from(c.pending());
                    continue;
                };
                (c.back_at, c.parked, c.discussing) = (None, false, false);
                c.answer = Some(CardAnswer { at, how: AnswerHow::Withdrawn, text: why.into(), held: false });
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
    /// Its employee picks it up now, in a turn of the chat the card is in.
    PickUp,
    /// Nothing changes, and you are not asked again until it moves and then stops again, or a run on it fails.
    Leave,
    /// Closed as done, with what is still set in it left running.
    Done,
    /// Closed, with the routines that keep it going turned off and its checks dropped (`stop_piece`).
    Stop,
    /// Left for a week. Only an older card offered it.
    Park,
}

/// What the choice labelled `label` decides, on a card of today's (`CHOICES`) or an older one (`OLD_CHOICES`). Pure.
fn decision(label: &str) -> Option<Decision> {
    let ([pick, leave, done, stop], [carry, park, drop]) = (CHOICES, OLD_CHOICES);
    Some(match label {
        l if l == pick || l == carry => Decision::PickUp,
        l if l == leave => Decision::Leave,
        l if l == done => Decision::Done,
        l if l == stop || l == drop => Decision::Stop,
        l if l == park => Decision::Park,
        _ => return None,
    })
}

/// Your answer to a card that asks about a piece of work (`asks_about`), for `Office::answer_card` to carry out.
pub(super) struct Decided {
    work: String,
    what: Decision,
}

/// What `reply` to `card` decides about the piece of work it asks about, read by the label of the choice. None for any
/// other card, and for an answer that decides nothing, such as Later or your own words.
pub(super) fn decided(card: &Card, reply: &CardReply) -> Option<Decided> {
    let work = asks_about(card)?.to_string();
    let what = match (reply, &card.ask) {
        (CardReply::Choice { index }, CardAsk::Choices { choices, .. }) => decision(choices.get(*index)?)?,
        // A phone offers No on every choice. Here it changes nothing, as Leave it does: a No never closes anything.
        (CardReply::Reject, _) => Decision::Leave,
        _ => return None,
    };
    Some(Decided { work, what })
}

/// Whether your answer `reply` to `card` needs no run: OmegaStar leaves, closes or stops a piece of work itself, and
/// Later on a card that asks about one only waits. Only Pick it up now and your own words reach its employee.
pub(super) fn needs_no_run(card: &Card, reply: &CardReply) -> bool {
    asks_about(card).is_some() && !matches!(reply, CardReply::Text { .. }) && decided(card, reply).is_none_or(|d| d.what != Decision::PickUp)
}

/// Closes `work` as done by you. What is still set in it keeps running. Its owner hears it (`tell_owner`).
pub(super) fn done_piece(db: &Store, work: &mut Work, ceo: &str, at: Ts) -> Result<()> {
    let owner = work.owner.clone();
    work::close(db, work, WorkState::Done, format!("{ceo} marked it done."), &owner, at)?;
    tell_owner(db, work, ceo, at)
}

/// Closes `work` as stopped by you, so nothing more is done on it: the checks and waits still to come in it are dropped,
/// and the routines that keep it going are turned off and kept in `Work::stopped_routines`, for when it opens again. Its
/// owner hears it (`tell_owner`).
pub(super) fn stop_piece(db: &Store, work: &mut Work, ceo: &str, at: Ts) -> Result<()> {
    let ids = std::slice::from_ref(&work.id);
    for mut c in db.open_checks_in_work(ids)? {
        (c.state, c.closed_at) = (CheckState::Dropped, Some(at));
        db.save_check(&c)?;
    }
    for r in db.routines_in_work(ids)?.into_iter().filter(|r| r.enabled) {
        let Some((mut s, last)) = db.schedule(&r.id)? else { continue };
        s.enabled = false;
        db.save_schedule(&s, last)?;
        work.stopped_routines.push(s.id);
    }
    let owner = work.owner.clone();
    work::close(db, work, WorkState::Dropped, format!("{ceo} stopped it."), &owner, at)?;
    tell_owner(db, work, ceo, at)
}

/// Opens `work`, which you had closed, again: the routines you turned off when you stopped it are on again, counting from
/// `at`, so no slot missed meanwhile fires.
pub(super) fn restart_routines(db: &Store, work: &mut Work, at: Ts) -> Result<()> {
    for id in std::mem::take(&mut work.stopped_routines) {
        if let Some((mut s, _)) = db.schedule(&id)?.filter(|(s, _)| !s.enabled && s.work.as_deref() == Some(work.id.as_str())) {
            s.enabled = true;
            db.save_schedule(&s, at)?;
        }
    }
    Ok(())
}

/// Tells the owner of `work`, which you just closed, as news from OmegaStar at the top of their next run that wakes
/// nobody: that it is done, or stopped with what was turned off, so they do no more on it.
fn tell_owner(db: &Store, work: &Work, ceo: &str, at: Ts) -> Result<()> {
    if db.employee(&work.owner)?.is_none() {
        return Ok(());
    }
    let named = format!("\"{}\" (work id `{}`)", work.title, work.id);
    let text = match work.state {
        WorkState::Done => format!("{ceo} marked {named} done. Anything still set in it keeps running."),
        _ => {
            let routines: Vec<String> = work.stopped_routines.iter().map(|id| db.schedule(id)).collect::<Result<Vec<_>>>()?.into_iter().flatten().map(|(s, _)| format!("\"{}\"", s.label)).collect();
            let off = match routines.len() {
                0 => String::new(),
                1 => format!(" OmegaStar turned off its routine {}.", routines[0]),
                _ => format!(" OmegaStar turned off its routines {}.", crate::cards::listed(&routines)),
            };
            format!("{ceo} stopped {named}.{off} Do no more on it.")
        }
    };
    let from = handoffs::FROM_OMEGASTAR.to_string();
    db.save_news(&News { id: uuid::Uuid::new_v4().to_string(), employee_id: work.owner.clone(), from, text, created_at: at, read_at: None, read_in: None, sent_in: None, task: None })
}

impl Decided {
    /// The piece Pick it up now starts again, which the run it starts belongs to.
    pub(super) fn carries_on(&self) -> Option<&str> {
        (self.what == Decision::PickUp).then_some(self.work.as_str())
    }

    /// Whether it turns routines off, so what shows them reads them again.
    pub(super) fn stops(&self) -> bool {
        self.what == Decision::Stop
    }

    /// What the card says came of it, read before it is carried out, which on Pick it up now is also what the employee
    /// is told, after what OmegaStar asked (`card_reply_text`). Stop it names the routines it turns off.
    pub(super) fn told(&self, db: &Store, ceo: &str) -> Result<String> {
        Ok(match self.what {
            Decision::PickUp => format!(
                "{ceo} says to pick it up now. Open it with `my_work` (id `{}`), see where it stopped, do the next step now, and say here what you did and what comes next. If a routine of yours keeps it going, pass work with this id to that routine with the schedule tool, and say so.",
                self.work
            ),
            Decision::Leave => "Left as it is.".into(),
            Decision::Done => "Marked done.".into(),
            Decision::Stop => {
                let (routines, checks) = still_set(db, &self.work)?;
                let mut said = vec!["Stopped.".to_string()];
                match routines.len() {
                    0 => {}
                    1 => said.push(format!("Its routine {} is off.", routines[0])),
                    _ => said.push(format!("Its routines {} are off.", crate::cards::listed(&routines))),
                }
                match checks {
                    0 => {}
                    1 => said.push("Its check still to come is dropped.".into()),
                    n => said.push(format!("Its {n} checks still to come are dropped.")),
                }
                said.join(" ")
            }
            Decision::Park => "Parked for a week.".into(),
        })
    }

    /// Carries it out on the piece, inside the transaction that saves your answer. Returns the chat to settle again: the
    /// card alone had brought it back.
    pub(super) fn carry_out(&self, db: &Store, ceo: &str, at: Ts) -> Result<Option<String>> {
        let Some(mut work) = db.work(&self.work)? else { return Ok(None) };
        let on = work.asked_on.take();
        let open = work.state == WorkState::Open;
        match self.what {
            Decision::PickUp => (work.asked_at, work.ask_after) = (None, Some(at + STILL_AFTER)),
            // Not asked again until it moves and then stops again (`stood_still`).
            Decision::Leave => (work.asked_at, work.ask_after, work.parked) = (Some(at), None, false),
            Decision::Park => (work.asked_at, work.ask_after, work.parked) = (None, Some(at + PARKED_FOR), true),
            Decision::Done if open => done_piece(db, &mut work, ceo, at)?,
            Decision::Stop if open => stop_piece(db, &mut work, ceo, at)?,
            Decision::Done | Decision::Stop => {}
        }
        db.save_work(&work)?;
        Ok(on.filter(|_| work.was_settled && self.what != Decision::PickUp))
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
        let set = office.check_later_tool(&run.id, e, &json!({ "what": "Is it live?", "how": "Open the store.", "inDays": 5, "work": id })).unwrap();
        let belongs = format!("It belongs to the piece of work \"Android store listing\" (work id `{id}`). If it is for something else, pass work with that piece's id.");
        assert!(set["note"].as_str().unwrap().ends_with(&belongs), "its answer names the piece, so a wrong one shows: {set}");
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
        let asked = "Android store listing: it stopped. What next?";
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

    /// What the card that asks about the piece in `asked` is called, when nothing was done on it since `since`.
    fn asked_still(db: &Store, since: Ts) -> String {
        format!("Android store listing: nothing done since {}. What next?", day(since, &office_zone(db).unwrap()))
    }

    /// What is under that card, when `root`, the chat it began in, said last.
    fn still_why(db: &Store, root: &Run) -> String {
        let said_at = saved(db, &root.id).ended_at.unwrap();
        format!("Nothing is scheduled in it, so OmegaStar is checking with you. Ada last said on {}: Ada did it.", day(said_at, &office_zone(db).unwrap()))
    }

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
        assert_eq!(lines(&o.db, &root.id), line(&asked_still(&o.db, begun_at), &still_why(&o.db, &root)));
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
    async fn your_answer_picks_a_piece_up_leaves_it_closes_it_or_stops_it() {
        let choices = [CardReply::Choice { index: 0 }, CardReply::Choice { index: 1 }, CardReply::Choice { index: 2 }, CardReply::Choice { index: 3 }, CardReply::Reject];
        for reply in choices {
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
            let card = saved(&o.db, &root.id).cards.remove(0);
            let CardAsk::Choices { choices, recommended, details } = &card.ask else { panic!("{:?}", card.ask) };
            assert_eq!((choices.as_slice(), *recommended), (CHOICES.map(String::from).as_slice(), LEAVE), "nothing that starts a run is picked for you");
            assert_eq!(details[0].as_deref(), Some("Ada takes a turn on it now and reports back in this chat."));
            assert_eq!(details[3].as_deref(), Some("Closes it and tells Ada to do no more on it."));

            let sends = reply == CardReply::Choice { index: 0 };
            let sent = office.answer_card(&root.id, 0, reply.clone()).unwrap();
            let (card, work) = (saved(&o.db, &root.id).cards.remove(0), o.db.work(&id).unwrap().unwrap());
            assert!(!card.waiting() && work.asked_on.is_none(), "{reply:?}");
            assert_eq!(sent.len(), usize::from(sends), "{reply:?}");
            assert_eq!(saved(&o.db, &root.id).archived_at.is_some(), !sends, "{reply:?}: only the card had brought the chat back");
            let answered = card.answer.unwrap().text;
            let owner_told = || o.db.unread_news(&ada.id).unwrap().into_iter().map(|n| n.text).collect::<Vec<_>>();
            office.ask_what_stands_still(still + chrono::Duration::days(2)).unwrap();
            match reply {
                CardReply::Choice { index: 0 } => {
                    let asked = format!("OmegaStar asked Pat on a card in this chat: \"{}\"\nPat says to pick it up now. Open it with `my_work` (id `{id}`)", card.message);
                    assert!(sent[0].prompt.contains(&format!("\n{asked}")), "{}", sent[0].prompt);
                    assert!(!sent[0].prompt.contains("Your card"), "Ada did not raise it: {}", sent[0].prompt);
                    assert_eq!((sent[0].reply_to(), sent[0].work.as_deref()), (Some(root.id.as_str()), Some(id.as_str())));
                }
                CardReply::Choice { index: 2 } => {
                    assert_eq!((work.state, work.result.as_deref(), answered.as_str()), (WorkState::Done, Some("Pat marked it done."), "Marked done."));
                    assert_eq!(owner_told(), [format!("Pat marked \"Android store listing\" (work id `{id}`) done. Anything still set in it keeps running.")]);
                    assert_eq!(o.db.unread_news(&bo.id).unwrap().len(), 1, "who waited on it hears");
                }
                CardReply::Choice { index: 3 } => {
                    assert_eq!((work.state, work.result.as_deref(), answered.as_str()), (WorkState::Dropped, Some("Pat stopped it."), "Stopped."));
                    assert_eq!(owner_told(), [format!("Pat stopped \"Android store listing\" (work id `{id}`). Do no more on it.")]);
                    assert_eq!(o.db.unread_news(&bo.id).unwrap().len(), 1, "who waited on it hears");
                }
                // Leave it, and a phone's No, change nothing and close nothing: not asked again until it moves and stops.
                _ => {
                    assert_eq!((work.state, answered.as_str()), (WorkState::Open, "Left as it is."), "{reply:?}");
                    assert!(owner_told().is_empty());
                    assert_eq!(lines(&o.db, &root.id).len(), 1, "left alone");
                    office.ask_what_stands_still(now() + chrono::Duration::days(30)).unwrap();
                    assert_eq!(lines(&o.db, &root.id).len(), 1, "not even a month on");
                    let mut moved = saved_run(&o.db, &ada, standup("s1"), "Stand-up.", RunState::Succeeded, -24 * 31 * 60, None);
                    moved.work = Some(id.clone());
                    o.db.save_run(&moved).unwrap();
                    office.ask_what_stands_still(now() + chrono::Duration::days(33)).unwrap();
                    assert_eq!(lines(&o.db, &root.id).len(), 2, "it moved and stopped again, so you are asked again");
                }
            }
        }
    }

    #[tokio::test]
    async fn an_older_cards_choices_do_what_they_said() {
        for (index, state, result) in [(1, WorkState::Open, "Parked for a week."), (2, WorkState::Dropped, "Stopped.")] {
            let o = office();
            let ada = employee(&o.db, "Ada", None);
            let root = asked(&o.db, &ada);
            let office = held_office(&o).await;
            let id = begun(&office, &root, &ada);
            office.ask_what_stands_still(now() + chrono::Duration::hours(25)).unwrap();
            let mut run = saved(&o.db, &root.id);
            let details = vec![None, None, None];
            run.cards[0].ask = CardAsk::Choices { choices: OLD_CHOICES.map(String::from).into(), recommended: 0, details };
            o.db.save_run(&run).unwrap();

            assert!(office.answer_card(&root.id, 0, CardReply::Choice { index }).unwrap().is_empty());
            let work = o.db.work(&id).unwrap().unwrap();
            assert_eq!((work.state, saved(&o.db, &root.id).cards.remove(0).answer.unwrap().text.as_str()), (state, result));
            if state == WorkState::Open {
                office.ask_what_stands_still(now() + chrono::Duration::days(6)).unwrap();
                assert_eq!(lines(&o.db, &root.id).len(), 1);
                office.ask_what_stands_still(now() + chrono::Duration::days(8)).unwrap();
                assert_eq!(lines(&o.db, &root.id).len(), 2, "asked again once the week is up");
            }
        }
    }

    #[tokio::test]
    async fn a_routine_keeps_its_piece_going_and_stopping_the_piece_turns_it_off() {
        let o = office();
        let ada = employee(&o.db, "Ada", None);
        let root = asked(&o.db, &ada);
        let office = held_office(&o).await;
        let id = begun(&office, &root, &ada);
        let watch = json!({ "label": "Listing watch", "cron": "0 9 * * 1", "instruction": "Look at the store listing." });
        let made = office.schedule_tool(&root.id, &ada, &watch).unwrap();
        let routine = made["schedule"]["id"].as_str().unwrap().to_string();
        assert_eq!(o.db.schedule(&routine).unwrap().unwrap().0.work.as_deref(), Some(id.as_str()), "set in the piece, it keeps the piece going");
        assert!(made["work"].as_str().unwrap().contains("\"Android store listing\""), "its answer names the piece: {made}");

        // Its runs join the piece, and while it is on, nobody is asked whether the piece still moves.
        let kind = RunKind::Scheduled { schedule_id: routine.clone(), slot: now(), label: "Listing watch".into(), quiet: false, model: None, effort: None, review: false, office: false };
        let run = Run::new(&ada.id, kind, "Look.".into(), now());
        assert!(o.db.insert_run(&run, &run.id).unwrap());
        let mut run = saved(&o.db, &run.id);
        assert_eq!(run.work.as_deref(), Some(id.as_str()));
        (run.state, run.started_at, run.ended_at) = (RunState::Succeeded, Some(now()), Some(now()));
        o.db.save_run(&run).unwrap();
        office.ask_what_stands_still(now() + chrono::Duration::days(20)).unwrap();
        assert!(lines(&o.db, &root.id).is_empty());

        // Turned off, it no longer keeps the piece going. A card asked then goes once it is on again.
        let (mut s, last) = o.db.schedule(&routine).unwrap().unwrap();
        s.enabled = false;
        o.db.save_schedule(&s, last).unwrap();
        office.ask_what_stands_still(now() + chrono::Duration::days(21)).unwrap();
        let card = saved(&o.db, &root.id).cards.remove(0);
        let CardAsk::Choices { details, .. } = &card.ask else { panic!() };
        assert_eq!(details[2].as_deref(), Some("Closes it as done and tells Ada."), "an off routine is not running");
        s.enabled = true;
        o.db.save_schedule(&s, last).unwrap();
        office.ask_what_stands_still(now() + chrono::Duration::days(21)).unwrap();
        let card = saved(&o.db, &root.id).cards.remove(0);
        assert_eq!(card.answer.map(|a| (a.how, a.text)), Some((AnswerHow::Withdrawn, "A routine keeps it going.".to_string())));

        // A run on it broke: that card stays, names what Stop turns off, and Stop does turn it off.
        let mut broken = saved_run(&o.db, &ada, RunKind::Manual, "Go on.", RunState::Failed, 0, None);
        broken.work = Some(id.clone());
        o.db.save_run(&broken).unwrap();
        let lines_then = at_end(&o.db, &broken, now());
        assert_eq!(lines_then.len(), 1);
        office.ask_what_stands_still(now() + chrono::Duration::days(22)).unwrap();
        let card = saved(&o.db, &root.id).cards.pop().unwrap();
        assert!(card.waiting(), "a routine does not make up for a run that broke");
        let CardAsk::Choices { details, .. } = &card.ask else { panic!() };
        assert_eq!(details[2].as_deref(), Some("Closes it as done and tells Ada. Its routine \"Listing watch\" keeps running."));
        assert_eq!(details[3].as_deref(), Some("Closes it, turns off its routine \"Listing watch\", and tells Ada to do no more on it."));
        let index = saved(&o.db, &root.id).cards.len() - 1;
        office.answer_card(&root.id, index, CardReply::Choice { index: 3 }).unwrap();
        assert_eq!(saved(&o.db, &root.id).cards[index].answer.as_ref().unwrap().text, "Stopped. Its routine \"Listing watch\" is off.");
        assert!(!o.db.schedule(&routine).unwrap().unwrap().0.enabled);
        assert_eq!(o.db.work(&id).unwrap().unwrap().stopped_routines, [routine]);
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
        office.answer_card(&one.id, 0, CardReply::Choice { index: 3 }).unwrap();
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
