// Where each conversation stands, worked out in one place. The Inbox, its badge and the conversation header all
// read what `threadStatus` returns and decide nothing themselves. Pure.
import type { Thread } from "../api/types";
import type { Mark, Marks } from "./marks";
import { toolName } from "./rules.ts";
import { activityAt, blockedNow, broken, chatQuestion, flags, isChat, isLive, isTask, lastReply, latestFinished, openCards, proposalWaits, rowThreads, scheduled, STREAK, threadBusy, waitsOnReply, withThem } from "./threads.ts";

/** What a conversation is waiting on: you, the employee (working, or queued for a free slot), a time (snoozed),
 *  nothing ever again (done), or nothing right now (idle). */
type State = "needsYou" | "working" | "queued" | "snoozed" | "done" | "idle";

/** Where one conversation stands. */
export type Status = {
  state: State;
  /** Something in this row waits on you: a decision, a question to answer in its chat, or a material update. */
  inbox: boolean;
  /** It moved since you last looked, or its snooze ended. */
  unread: boolean;
  /** It asks you something now, read or not: a question, a card, a flag, a blocked tool, or a run that broke. */
  yours: boolean;
  /** Another conversation filed in its row waits on you, whatever this one does: it asks you something, broke, or is a
   *  chat with a reply you have not read. */
  relatedWaits: boolean;
  /** Why it needs you, as one line; null unless `state` is needsYou. */
  reason: string | null;
  /** When its snooze ends, while it is snoozed. */
  snoozedUntil: string | null;
};

/** What reading a status takes besides the conversation: your marks, when activity started counting as new
 *  (`seenSince`), and now in ms since the epoch. */
export type StatusContext = { marks: Marks; since: string; now: number };

/** What the state reads, worked out once per conversation. */
type Facts = {
  /** You archived it. */
  done: boolean;
  snoozed: boolean;
  /** The employee is on it. */
  busy: boolean;
  /** Everything in flight waits for a free slot. */
  queued: boolean;
  /** It is yours to act on until you mark it done: an Inbox row, or an answered thread. */
  waiting: boolean;
  unread: boolean;
  /** It asks you something: a card, a flag, a blocked tool, or a run that broke. */
  flagged: boolean;
};

/** A conversation's state: the first rule that matches. */
const RULES: [State, (f: Facts) => boolean][] = [
  ["done", (f) => f.done],
  ["snoozed", (f) => f.snoozed],
  ["queued", (f) => f.busy && f.queued],
  ["working", (f) => f.busy],
  ["needsYou", (f) => f.waiting && (f.unread || f.flagged)],
  ["idle", () => true],
];

const stateOf = (f: Facts): State => RULES.find(([, when]) => when(f))![0];
const ms = (iso: string | null | undefined): number => (iso ? Date.parse(iso) : 0);

/** Who spoke last in a thread: the employee once its newest run (the report, or your last reply) has ended. */
function lastSpeaker(t: Thread): "you" | "them" {
  return (lastReply(t) ?? t.root).endedAt ? "them" : "you";
}

/** The question a chat ends on, or null. */
const questionIn = (t: Thread): string | null => (isChat(t) ? chatQuestion([t.root, ...t.replies]) : null);

/** The thread asks you something: a question it ends on, a card anywhere in it, a tidy's proposed changes you have not
 *  approved, or its newest finished run flagged something or was blocked (with no retry on its way). Mirrors Rust
 *  `threads::asks_you`. */
const asksYou = (t: Thread): boolean =>
  !!questionIn(t) || openCards(t).some((c) => c.card.ask.type !== "news" && !withThem(t, c.card)) || proposalWaits(t) || flags(latestFinished(t)).length > 0 || blockedNow(t);

/** Another conversation in the row `t` leads waits on you. A schedule's failures do once `STREAK` of them are in a row, as
 *  in the Inbox (`decisions`). */
function relatedWaits(t: Thread, { marks, since, now }: StatusContext): boolean {
  const failures = rowThreads(t).filter((x) => scheduled(x) && broken(x.root)).length;
  return t.related.some((x) => {
    if (x.root.archivedAt || threadBusy(x)) return false;
    return asksYou(x) || (broken(latestFinished(x)) && (!scheduled(x) || failures >= STREAK)) ||
      (isChat(x) && lastSpeaker(x) === "them" && unseen(x, marks[x.root.id] ?? {}, since, now));
  });
}

/** A snooze that has ended and you have not looked at since: snoozing means "remind me". */
function woke(mark: Mark, now: number): boolean {
  return !!mark.snoozedUntil && ms(mark.snoozedUntil) <= now && ms(mark.seenAt) < ms(mark.snoozedUntil);
}

/** Activity after this is new to you. */
const seenFloor = (mark: Mark, since: string): number => Math.max(ms(mark.seenAt), ms(since));

/** It moved since you last looked, or its snooze ended. */
const unseen = (t: Thread, mark: Mark, since: string, now: number): boolean => ms(activityAt(t)) > seenFloor(mark, since) || woke(mark, now);

/** Why a thread needs you, as one line. */
function threadReason(t: Thread, mark: Mark, now: number): string {
  const r = latestFinished(t);
  const card = openCards(t).find((c) => c.card.ask.type !== "news" && !withThem(t, c.card));
  if (card) return card.card.message;
  if (proposalWaits(t)) return "Proposes skill changes";
  const flag = flags(r)[0];
  if (flag) return flag;
  if (blockedNow(t)) return `Blocked on ${toolName(r.denials[0].tool)}`;
  if (broken(r)) return "Didn't finish";
  if (woke(mark, now)) return "Snooze ended";
  return t.replies.length || isTask(t) ? "New reply" : "New report";
}

/** Where a thread stands. `filed`: it leads an Inbox row (`Conversations.inbox`). What makes it a row, before Later,
 *  mirrors Rust `Office::inbox`, which is what a paired phone lists, but for the chats that wait on your reply and the
 *  cards you are talking over: a phone keeps those in its chats. */
export function threadStatus(t: Thread, filed: boolean, { marks, since, now }: StatusContext): Status {
  const mark = marks[t.root.id] ?? {};
  const busy = threadBusy(t);
  const answered = !busy && lastSpeaker(t) === "them";
  const done = !!t.root.archivedAt;
  const waiting = !done && (filed || answered || openCards(t).some((c) => !isLive(c.run)));
  const inbox = !done && rowThreads(t).some((x) => {
    if (x.root.archivedAt) return false;
    const r = latestFinished(x);
    return openCards(x).some((c) => !withThem(x, c.card) && !isLive(c.run)) || !!waitsOnReply(x) ||
      proposalWaits(x) || flags(r).length > 0 || blockedNow(x) || (broken(r) && (filed || x.root.kind.type !== "scheduled"));
  });
  const unread = waiting && answered && unseen(t, mark, since, now);
  const snoozed = !done && ms(mark.snoozedUntil) > now;
  const live = [t.root, ...t.replies].filter(isLive);
  const asking = asksYou(t) || broken(latestFinished(t));
  const state = stateOf({ done, snoozed, busy, queued: live.every((r) => r.state === "queued"), waiting, unread, flagged: asking });
  return {
    state,
    inbox: inbox && !snoozed,
    unread,
    yours: asking && !busy && !done,
    relatedWaits: relatedWaits(t, { marks, since, now }),
    reason: state === "needsYou" ? questionIn(t) || threadReason(t, mark, now) : null,
    snoozedUntil: snoozed ? mark.snoozedUntil! : null,
  };
}

/** Later's choices from `now`: in 3 hours, tomorrow at 9:00 am, and next week, the Monday after tomorrow at 9:00 am. */
export function snoozePresets(now: Date): { label: string; until: Date }[] {
  const at9 = (days: number) => new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, 9, 0, 0, 0);
  const toMonday = ((8 - now.getDay()) % 7 || 7) + (now.getDay() === 0 ? 7 : 0);
  return [
    { label: "In 3 hours", until: new Date(now.getTime() + 3 * 3_600_000) },
    { label: "Tomorrow", until: at9(1) },
    { label: "Next week", until: at9(toMonday) },
  ];
}

/** When the next snooze ends, in ms since the epoch, or null when none is pending. */
export function nextWake(marks: Marks, now: number): number | null {
  let next: number | null = null;
  for (const m of Object.values(marks)) {
    const t = ms(m.snoozedUntil);
    if (t > now && (next === null || t < next)) next = t;
  }
  return next;
}
