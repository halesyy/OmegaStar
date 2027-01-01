// A thread is a report and the replies you exchanged on it (`Thread { root, replies }`). A conversation you
// started is a thread too (a task under the hood), whose root is your first message, and an answer a colleague
// brought back into it is one of its replies. These helpers read one the same way everywhere: the Inbox and its
// Archive, and the conversation screen.
import type { Card, Run, Thread } from "../api/types";

export const isLive = (r: Run): boolean => r.state === "running" || r.state === "queued";
export const didNotFinish = (r: Pick<Run, "state">): boolean => r.state === "failed" || r.state === "lost" || r.state === "cancelled";

/** When a thread last moved: its newest reply (sent or finished) or line put on it since, else the report itself.
 *  Mirrors Rust `threads::activity_at`. */
export function activityAt(t: Thread): string {
  let at = t.root.endedAt ?? t.root.createdAt;
  for (const r of [t.root, ...t.replies]) {
    for (const x of [r.endedAt ?? r.createdAt, ...r.cards.map((c) => c.saidAt)]) if (x && x > at) at = x;
  }
  return at;
}

export const lastReply = (t: Thread): Run | undefined => t.replies[t.replies.length - 1];

/** The newest run that has finished: what the row says and what a reply box answers. */
export function latestFinished(t: Thread): Run {
  for (let i = t.replies.length - 1; i >= 0; i--) if (t.replies[i].endedAt) return t.replies[i];
  return t.root;
}

/** Your questions about the cards `run` holds, oldest first: the replies in its thread you sent from a card (`aboutCard`),
 *  from `run` on. A reply that asks again holds the card itself, so it is its own first question. */
export const askedAbout = (t: Thread, run: Run): Run[] => t.replies.filter((r) => r.aboutCard && r.createdAt >= run.createdAt);

/** Match the prefix from Rust `ask_about_card` and the plural form saved by older builds. */
const ASKED = /", which (?:stays open until I answer it|stay open until I answer them):\n\n/g;

/** What you typed in a question about a run's cards: its prompt from after that line on. A reply that could not resume
 *  its session quotes the report first, so the line is not always at the start, and the last one is yours. */
export function askedText(r: Run): string {
  const last = [...r.prompt.matchAll(ASKED)].pop();
  return last?.index === undefined ? r.prompt : r.prompt.slice(last.index + last[0].length);
}

/** `s` reads as a web address: it names a protocol, or a dot in it runs straight on into more, as in `example.com`. */
const isLink = (s: string): boolean => s.includes("://") || /\.[\p{L}\p{N}]/u.test(s);

/** Your own words ask something: there is a question mark in them that is not inside a link. One that ends a link may be
 *  yours, so it counts. Mirrors Rust `asks`. */
export const asks = (text: string): boolean =>
  text.split(/\s+/).some((w) => w.includes("?") && (!isLink(w.slice(0, w.indexOf("?"))) || !/[\p{L}\p{N}]/u.test(w.slice(w.lastIndexOf("?")))));

/** A conversation you started begins with `r`: a task, or an older build's chat message an answer came back into,
 *  which is one now. Mirrors Rust `threads::talking`. */
export const startedByYou = (r: Run): boolean => r.kind.type === "task" || r.kind.type === "chat";

export const isTask = (t: Thread): boolean => startedByYou(t.root);

/** The employee is answering (a conversation's first message or a later turn is queued or running). */
export const threadBusy = (t: Thread): boolean => isLive(t.root) || t.replies.some(isLive);

/** An Inbox row's threads, oldest first: the one it leads with and the others filed with it. */
export const rowThreads = (t: Thread): Thread[] =>
  [t, ...t.related].sort((a, b) => a.root.createdAt.localeCompare(b.root.createdAt));

/** Where a row sits in the Archive, newest first: the later of when it was archived and when it last moved. Mirrors
 *  Rust `threads::archive_at`. */
export function archiveAt(t: Thread): string {
  let at = activityAt(t);
  for (const x of rowThreads(t)) if (x.root.archivedAt && x.root.archivedAt > at) at = x.root.archivedAt;
  return at;
}

/** You archived something in the row, so Reopen has something to bring back. */
export const wasArchived = (t: Thread): boolean => rowThreads(t).some((x) => !!x.root.archivedAt);

/** An Inbox row that is one schedule's failures in a row. */
export function isStreak(t: Thread): boolean {
  const k = t.root.kind;
  return k.type === "scheduled" && t.related.length > 0
    && t.related.every((x) => x.root.kind.type === "scheduled" && x.root.kind.scheduleId === k.scheduleId && didNotFinish(x.root));
}

/** An Inbox row that is a week of weekly reviews, everyone's in one row. A review waiting on a chore is filed
 *  in the chore's row instead. */
export function isTeamWeek(t: Thread): boolean {
  const k = t.root.kind;
  return k.type === "scheduled" && !!k.review && !choreOpen(t);
}

/** A card waiting on your answer: the run that asked it and its index in the run's `cards`. */
export type OpenCard = { run: Run; index: number; card: Card };

/** The card waits on your answer. News waits on nothing: unseen, it holds back no answer and no Archive. Mirrors Rust
 *  `Card::is_open`. */
export const isOpen = (c: Card): boolean => !c.answer && c.ask.type !== "news";

/** A reply in the chat can settle it: an employee's own decision or question. A chore or a to-do is settled by doing it,
 *  and a proposal by its button. Mirrors Rust `Card::takes_words`. */
const takesWords = (c: Card): boolean => !c.proposal && !!c.key?.startsWith("ask:") && ["choices", "items", "question"].includes(c.ask.type);

/** Something you wrote in the thread after `asked` is with this turn, queued or working. A reply that was already waiting
 *  its turn by then answers nothing. Mirrors Rust `Run::has_your_words_since`. */
const hasYourWords = (r: Run, asked: string | null): boolean => isLive(r) && (r.steered ||
  (r.kind.type === "reply" && !r.omegaWrote && !r.aboutCard && !!asked && Date.parse(r.createdAt) > Date.parse(asked)));

/** You wrote in the chat after `run` asked the open card, and its employee is on it: they record your answer on the card
 *  if you gave one. `turns` are the thread's. Mirrors Rust `threads::with_them`. */
export const repliedTo = (turns: Run[], run: Run, c: Card): boolean => isOpen(c) && takesWords(c) && turns.some((r) => r.id !== run.id && hasYourWords(r, c.askedAt ?? run.endedAt));

/** An open card that waits on its employee for now: you wrote in its chat, asked about it, or are talking it over, and
 *  they are on it. It waits on you again once they have replied. It can be answered all along. */
export const withThem = (t: Thread, { run, card }: OpenCard): boolean =>
  repliedTo([t.root, ...t.replies], run, card) ||
  (isOpen(card) && threadBusy(t) && (!!card.discussing || t.replies.some((r) => !!r.aboutCard && isLive(r))));

/** OmegaStar asks it, not an employee: whether to carry on with a piece of work (`work:<id>`), or to finish what a run's
 *  stopped helpers left. Nobody picked an answer. */
export const aboutWork = (c: Card): boolean => c.ask.type === "choices" && !!c.key?.startsWith("work:");
export const fromOffice = (c: Card): boolean => aboutWork(c) || c.proposal?.type === "resume";

/** The card an entry leads with: its first open card that is not a to-do (its to-dos sit under it), else its first
 *  open card, else its first card. */
export function leadOf(cards: OpenCard[]): OpenCard {
  const open = cards.filter((c) => isOpen(c.card));
  return open.find((c) => c.card.ask.type !== "task") ?? open[0] ?? cards[0];
}

/** The cards in a thread you have not answered, news you have not seen included, newest run first. */
export const openCards = (t: Thread): OpenCard[] =>
  [...t.replies].reverse().concat(t.root).flatMap((run) => run.cards.flatMap((card, index) => (card.answer ? [] : [{ run, index, card }])));

/** Chats include conversations started from a background decision, even before the first message. */
export const isChat = (t: Thread): boolean => !t.root.archivedAt && (isTask(t) || !!t.root.steered ||
  t.replies.some((r) => r.aboutCard || (!r.omegaWrote && r.kind.type === "reply")) ||
  openCards(t).some((c) => c.card.discussing));

/** The question a chat waits on you to answer, or null: none is asked, it is settled, or its employee is on it. */
export const waitsOnReply = (t: Thread): string | null => (isChat(t) && !threadBusy(t) ? chatQuestion([t.root, ...t.replies]) : null);

// Older clients sent discussion-only messages with this prefix.
const LEGACY_NOTE = "Shared note (for discussion only)\n";

/** A posted question survives reading and unrelated handoffs. A new user turn clears the previous one. */
export function chatQuestion(runs: Run[]): string | null {
  for (let i = runs.length - 1; i >= 0; i--) {
    const run = runs[i];
    if (run.endedAt && run.chatPlan?.question) return run.chatPlan.question;
    if (run.kind.type === "answered" || run.check || run.prompt?.startsWith(LEGACY_NOTE)) continue;
    if (!run.endedAt || run.cards.some((c) => isOpen(c) && !c.discussing)) return null;
    const line = run.summary?.trim().split("\n").pop()?.trim();
    return line && line.endsWith("?") && asks(line) ? line : null;
  }
  return null;
}

/** A conversation you are in: one going on (not archived, with replies) that you started or typed into. Turns OmegaStar
 *  wrote from a tap alone do not make one. Mirrors Rust `threads::talking`. */
const talking = (t: Thread): boolean =>
  !t.root.archivedAt && t.replies.length > 0 && (isTask(t) || t.replies.some((r) => !r.omegaWrote && !r.aboutCard));

/** A card that `holds` is in `thread`, a thread of the Inbox row `row`, or in another member Archive would file with it.
 *  Another conversation you are in goes on by itself, so a card there does not count, and news never does. */
const heldBy = (thread: Thread, row: Thread, holds: (c: Card) => boolean): boolean =>
  rowThreads(row).filter((x) => x.root.id !== thread.root.id && !talking(x)).concat(thread)
    .some((x) => openCards(x).some((c) => isOpen(c.card) && holds(c.card)));

/** A card to answer holds up settling `thread`. One you are talking over does not: it closes with the chat, neither a
 *  yes nor a no. Mirrors Rust `Office::settle_chat`. */
export const settleHeld = (thread: Thread, row: Thread): boolean => heldBy(thread, row, (c) => !c.discussing);

/** Archive in the Inbox can file `thread`, a thread of its row `row`, now: it is not working and no card holds it up. One
 *  you are talking over holds it too, so only Settle in the chat closes that. Mirrors Rust
 *  `Office::set_archived`. */
export const archivable = (thread: Thread, row: Thread): boolean => !threadBusy(thread) && !heldBy(thread, row, () => true);

/** What a card is about, so the same question from anyone is one decision: its key, or for a chore asked
 *  before keys, `chore:<subject>`. Mirrors Rust `Card::topic`. */
export const topic = (c: Card): string | null => c.key ?? (c.ask.type === "chore" ? `chore:${c.ask.subject}` : null);

/** Older runs included the opening of the page and assumed you were editing it. Keep the stored report intact. */
const responsibilitiesChanged = "'s responsibilities changed during a background run. Review them on their profile.";
export const reviewResponsibilities = (flag: string) => flag.endsWith(responsibilitiesChanged);
const oldResponsibilities = / changed what they own in a run nobody was watching while you were also changing it, so it was not put back: ".*" Check it on their profile\.$/;

/** What needs you in a run that is not a card: flags OmegaStar raised. Mirrors Rust `Run::flags`. */
export const flags = (r: Run): string[] => r.needsYou
  .filter((m) => !r.cards.some((c) => c.message === m))
  .map((m) => m.replace(oldResponsibilities, responsibilitiesChanged));

/** A tidy's bigger changes, waiting for your OK. */
export const tidyAsks = (r: Run): r is Run & { proposed: string } => r.kind.type === "tidy" && !!r.proposed && !r.approvedAt && !r.archivedAt;

/** Those changes keep the thread in the Inbox: the tidy finished and brought them to you. One that was stopped is
 *  filed, with its card, and shows as a proposal whenever something else brings it back. Mirrors Rust
 *  `threads::asks_you`. */
export const proposalWaits = (t: Thread): boolean => t.root.state === "succeeded" && tidyAsks(t.root);

/** Blocked on a tool you could allow (a tidy trying a command it may not run is not). */
export const blocked = (r: Run): boolean => r.denials.length > 0 && r.kind.type !== "tidy";

/** The thread's newest finished run was blocked on a tool you could allow, and no later turn (the retry you allowed)
 *  is on its way yet. Mirrors Rust `threads::asks_you`. */
export function blockedNow(t: Thread): boolean {
  const r = lastReply(t);
  return blocked(latestFinished(t)) && !(r && !r.endedAt);
}

/** Broke for a reason you can act on: not the usage limit, which OmegaStar waits out and retries itself. */
export const broken = (r: Run): boolean => (r.state === "failed" || r.state === "lost") && !r.limited;

/** A routine's run started it. */
export const scheduled = (t: Thread): boolean => t.root.kind.type === "scheduled";

/** A schedule's failures in a row before they need you. Mirrors Rust `threads::STREAK`. */
export const STREAK = 3;

/** Some run in an Inbox row has a chore waiting on you. */
const choreOpen = (t: Thread): boolean =>
  rowThreads(t).some((x) => openCards(x).some((c) => c.card.ask.type === "chore"));

/** An Inbox row that is everyone waiting on the same chore. */
export const isChoreRow = (t: Thread): boolean => t.related.length > 0 && choreOpen(t);

/** The conversation route's `focus` segment that selects a thread: `#/chat/<employee>/thread~<root run id>`. */
export const threadFocus = (rootId: string): string => `thread~${rootId}`;
export const parseThreadFocus = (focus: string | null): string | null =>
  focus && focus.startsWith("thread~") ? focus.slice("thread~".length) : null;

/** The check `r` does: a due check's own run (a scheduled run whose schedule is `check:<check id>`), or its turn in the
 *  conversation it was set in. Null for any other run. */
export function checkOf(r: Run): string | null {
  const own = r.kind.type === "scheduled" && r.kind.scheduleId.startsWith("check:") ? r.kind.scheduleId.slice("check:".length) : null;
  return own ?? r.check;
}

/** The first run of the conversation `r` is a turn of: a conversation you started, the thread a reply is in, or the
 *  conversation an answer came back into. Null for anything else, an older build's chat included. */
export function conversationOf(r: Run): string | null {
  switch (r.kind.type) {
    case "task": return r.id;
    case "reply": return r.kind.toRunId;
    case "answered": return r.kind.thread ?? null;
    default: return null;
  }
}
