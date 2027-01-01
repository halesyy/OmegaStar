// What is active: the sidebar's list of your recent chats, those that wait on you and whatever anyone is working on, and
// which of an employee's conversations are current rather than earlier ones. Pure.
import type { EmployeeView, OrgSnapshot, Run, Thread } from "../api/types";
import { capitalize } from "./format.ts";
import type { Status } from "./status";
import { activityAt, archiveAt, chatQuestion, conversationOf, isChat, isLive, rowThreads, settleHeld, threadBusy, threadFocus } from "./threads.ts";
import { workTitle } from "./workTitle.ts";

/** An open chat, as Active and the Chats page read it. */
export type OpenChat = Chat & {
  question: string | null;
  /** A decision in it is paused while you discuss it. */
  paused: boolean;
  /** Settle can close it now: nothing in it is running or waits on you. */
  settles: boolean;
  /** When it last moved. */
  at: string;
};

type Chat = { thread: Thread; employee: EmployeeView; title: string; status: Status };

/** A decision in one of `runs` is paused while you discuss it. */
const discussed = (runs: Run[]): boolean => runs.some((r) => r.cards.some((c) => c.discussing && !c.answer));

/** The open chat `chat`, a thread of the Inbox row `row`. */
export function chatOf(chat: Chat, row: Thread): OpenChat {
  const { thread, status } = chat;
  const runs = [thread.root, ...thread.replies];
  return {
    ...chat, question: chatQuestion(runs), paused: discussed(runs),
    settles: !threadBusy(thread) && !settleHeld(thread, row) && !status.yours, at: activityAt(thread),
  };
}

/** Why a conversation is still going: someone is on it, or it waits on you, a decision you are discussing included. */
export type Going = "needsYou" | "discussing" | "working" | "queued";

/** Where a conversation still going stands, or null once it is finished as far as anyone knows. It stands for its whole
 *  Inbox row, so one filed with it that waits on you or is being worked on counts too. Work in one you put away until
 *  later counts, as it does in the sidebar. */
export function goingOn({ thread, status }: Pick<Chat, "thread" | "status">): Going | null {
  const away = status.state === "snoozed";
  if (status.state === "needsYou" || (!away && status.relatedWaits)) return "needsYou";
  const runs = rowThreads(thread).filter((t) => !t.root.archivedAt).flatMap((t) => [t.root, ...t.replies]);
  const live = runs.filter(isLive);
  if (live.length) return live.some((r) => r.state === "running") ? "working" : "queued";
  return !away && discussed(runs) ? "discussing" : null;
}

/** How long a finished chat you have read stays current after it last moved: you may still be talking in it. */
const RECENT_MS = 24 * 60 * 60 * 1000;

const isRecent = (at: string, now: number): boolean => now - Date.parse(at) < RECENT_MS;

/** A conversation still going, or whose row holds a chat that moved in the last day, rather than an earlier one. */
export function isCurrent(c: Pick<Chat, "thread" | "status">, now: number): boolean {
  if (goingOn(c)) return true;
  return c.status.state !== "snoozed" && rowThreads(c.thread).some((t) => isChat(t) && isRecent(activityAt(t), now));
}

/** The Archive with the conversations that finished without being settled, so one that leaves an employee's list is
 *  here. News you have not archived is in the Inbox's updates as well; one put away until later is in Later instead. */
export function withFinished(archived: Thread[], open: Pick<Chat, "thread" | "status">[], now: number): Thread[] {
  const listed = new Set(archived.flatMap(rowThreads).map((t) => t.root.id));
  const finished = open.filter((c) => c.status.state === "idle" && !isCurrent(c, now) && !listed.has(c.thread.root.id)).map((c) => c.thread);
  return [...archived, ...finished].sort((a, b) => archiveAt(b).localeCompare(archiveAt(a)));
}

/** Where a line of Active stands. `read`: a finished chat, there while it is recent or on screen. */
type ActiveState = "yours" | "discussing" | "unread" | "read" | "working" | "queued";

/** One line of Active. `id` is the conversation's first run, or the run itself when it is in no conversation. */
export type ActiveRow = { id: string; employee: EmployeeView; title: string; tip: string; state: ActiveState; settles: boolean };

/** Where each state sits in the list: your chats, then what they are doing. A reply keeps its place as you read it. */
const RANK: Record<ActiveState, number> = { yours: 0, discussing: 0, unread: 0, read: 0, working: 1, queued: 2 };

function stateOf({ status, paused }: OpenChat): ActiveState {
  if (status.state === "working" || status.state === "queued") return status.state;
  return status.yours ? "yours" : paused ? "discussing" : status.unread ? "unread" : "read";
}

/** Someone is on it, or will be when a slot frees up. */
const going = (state: ActiveState): boolean => state === "working" || state === "queued";

/** When the oldest of `runs` still going was handed over. */
const since = (runs: Run[]): string => runs.filter(isLive).map((r) => r.createdAt).sort()[0] ?? "";

/** Active, in order. A finished chat you have read leaves it by itself a day after it last moved, except the one on
 *  screen (`focus`), which leaves when you do. One you put away until later is left out until it comes back, but work
 *  going on in it is listed, as is work with no chat at all. Work keeps the order it started in, so lines hold still while
 *  it runs; the rest is newest first. A paired phone lists every finished chat: Rust `Office::active` cannot tell which
 *  you have read. */
export function activeRows(chats: OpenChat[], { employees, people }: OrgSnapshot, focus: string | null, now: number): ActiveRow[] {
  const rows = chats.filter((c) => c.status.state !== "snoozed").flatMap((c) => {
    const { id } = c.thread.root;
    const state = stateOf(c);
    if (state === "read" && !isRecent(c.at, now) && threadFocus(id) !== focus) return [];
    return [{
      at: going(state) ? since([c.thread.root, ...c.thread.replies]) : c.at,
      row: { id, employee: c.employee, title: c.title, tip: c.question ?? c.title, state, settles: c.settles },
    }];
  });
  const seen = new Set(rows.map((r) => r.row.id));
  for (const employee of employees) {
    for (const run of employee.live) {
      const id = conversationOf(run) ?? run.id;
      if (seen.has(id)) continue;
      seen.add(id);
      const title = capitalize(workTitle(run, employees, people));
      rows.push({ at: run.createdAt, row: { id, employee, title, tip: title, state: run.state === "running" ? "working" : "queued", settles: false } });
    }
  }
  return rows
    .sort((a, b) => RANK[a.row.state] - RANK[b.row.state] || (going(a.row.state) ? a.at.localeCompare(b.at) : b.at.localeCompare(a.at)))
    .map((r) => r.row);
}
