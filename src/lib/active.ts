// What the sidebar lists under Active: every chat you have not settled, and whatever else anyone is working on. Pure.
import type { EmployeeView, OrgSnapshot, Run, Thread } from "../api/types";
import { capitalize } from "./format.ts";
import type { Status } from "./status";
import { activityAt, archivable, chatQuestion, conversationOf, isLive } from "./threads.ts";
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

/** The open chat `chat`, a thread of the Inbox row `row`. */
export function chatOf(chat: Chat, row: Thread): OpenChat {
  const { thread, status } = chat;
  const runs = [thread.root, ...thread.replies];
  return {
    ...chat, question: chatQuestion(runs), paused: runs.some((r) => r.cards.some((c) => c.discussing && !c.answer)),
    settles: archivable(thread, row) && !status.yours, at: activityAt(thread),
  };
}

type ActiveState = "yours" | "discussing" | "working" | "queued" | "open";

/** One line of Active. `id` is the conversation's first run, or the run itself when it is in no conversation. */
export type ActiveRow = { id: string; employee: EmployeeView; title: string; tip: string; state: ActiveState; unread: boolean; settles: boolean };

/** Lines in Active before the open chats left over become "n more". */
const SHOWN = 8;

/** Where each state sits in the list: what waits on you, then what they are doing, then the rest. */
const RANK: Record<ActiveState, number> = { yours: 0, discussing: 0, working: 1, queued: 2, open: 3 };

function stateOf({ status, paused }: OpenChat): ActiveState {
  if (status.state === "working" || status.state === "queued") return status.state;
  return status.yours ? "yours" : paused ? "discussing" : "open";
}

/** Someone is on it, or will be when a slot frees up. */
const going = (state: ActiveState): boolean => state === "working" || state === "queued";

/** When the oldest of `runs` still going was handed over. */
const since = (runs: Run[]): string => runs.filter(isLive).map((r) => r.createdAt).sort()[0] ?? "";

/** Active, in order. A chat you put away until later is left out until it comes back, but work going on in it is listed,
 *  as is work with no chat at all. Work keeps the order it started in, so lines hold still while it runs; the rest is
 *  newest first. Mirrors Rust `Office::active`, which is what a paired phone lists. */
export function activeRows(chats: OpenChat[], { employees, people }: OrgSnapshot): ActiveRow[] {
  const listed = chats.filter((c) => c.status.state !== "snoozed");
  const rows = listed.map((c) => {
    const state = stateOf(c);
    return {
      at: going(state) ? since([c.thread.root, ...c.thread.replies]) : c.at,
      row: { id: c.thread.root.id, employee: c.employee, title: c.title, tip: c.question ?? c.title, state, unread: c.status.unread, settles: c.settles },
    };
  });
  const seen = new Set(rows.map((r) => r.row.id));
  for (const employee of employees) {
    for (const run of employee.live) {
      const id = conversationOf(run) ?? run.id;
      if (seen.has(id)) continue;
      seen.add(id);
      const title = capitalize(workTitle(run, employees, people));
      rows.push({ at: run.createdAt, row: { id, employee, title, tip: title, state: run.state === "running" ? "working" : "queued", unread: false, settles: false } });
    }
  }
  return rows
    .sort((a, b) => RANK[a.row.state] - RANK[b.row.state] || (going(a.row.state) ? a.at.localeCompare(b.at) : b.at.localeCompare(a.at)))
    .map((r) => r.row);
}

/** The lines Active shows, and how many open chats it leaves to the Chats page. What waits on you or is being worked on
 *  always shows. */
export function shownActive(rows: ActiveRow[]): { shown: ActiveRow[]; more: number } {
  const shown = rows.filter((r, i) => i < SHOWN || r.state !== "open");
  return { shown, more: rows.length - shown.length };
}
