// The open conversations with where each stands, shared by the Inbox, its badge and the conversation header: one
// read of the office, your marks, and a clock that ticks when a snooze ends and every few minutes.
import { useEffect, useMemo, useState } from "react";
import type { EmployeeView, OrgSnapshot, Thread } from "../../api/types";
import { threadTitle } from "../../lib/format";
import { refreshConversations, useConversations, useOrg } from "../../lib/hooks";
import { pruneMarks, seenSince, useMarks, type Marks } from "../../lib/marks";
import { chatOf, type OpenChat } from "../../lib/active";
import { nextWake, threadStatus, type Status, type StatusContext } from "../../lib/status";
import { conversationOf, isChat, rowThreads, threadFocus } from "../../lib/threads";
import { kindNames } from "../../lib/workTitle";

/** A thread with what the Inbox and the conversation header show about it. `title` names it as the rest of the app
 *  does. */
export type Item = { thread: Thread; employee: EmployeeView; title: string; status: Status };

/** A thread as an item, or null when its employee no longer works here. `filed`: it leads an Inbox row. */
export function toItem(thread: Thread, snap: OrgSnapshot, filed: boolean, ctx: StatusContext): Item | null {
  const employee = snap.employees.find((e) => e.id === thread.root.employeeId);
  if (!employee) return null;
  const title = threadTitle(thread.root, kindNames(thread.root, snap.employees, snap.people));
  return { thread, employee, title, status: threadStatus(thread, filed, ctx) };
}

/** The chats you have not settled, newest first. Related work can belong to a different employee. Chats always open the
 *  actual conversation. */
export function openChats(items: Item[], snap: OrgSnapshot, ctx: StatusContext): OpenChat[] {
  return items.flatMap((item) => rowThreads(item.thread).flatMap((thread) => {
    if (!isChat(thread)) return [];
    const chat = thread === item.thread ? item : toItem(thread, snap, false, ctx);
    return chat ? [chatOf(chat, item.thread)] : [];
  })).sort((a, b) => b.at.localeCompare(a.at));
}

/** One employee's open threads, newest first, so each keeps its place as the others move. */
export const employeeItems = (items: Item[], employeeId: string): Item[] =>
  items.filter((i) => i.employee.id === employeeId).sort((a, b) => b.thread.root.createdAt.localeCompare(a.thread.root.createdAt));

/**
 * Open the latest direct conversation first. If there is none, when their last run needs you, choose the
 * thread that holds it; else the first of their live work that is a conversation; else a thread of theirs that needs
 * you; else what they are working on that has no conversation (a due check, a routine), which opens as its own thread
 * and is listed nowhere else while it runs; else the newest of their open conversations; else null, a new
 * conversation. `items` is null while the office's conversations load.
 */
export function conversationFor(e: EmployeeView, items: Item[] | null): string | null {
  const mine = items ? employeeItems(items, e.id) : [];
  const chat = items?.find((i) => i.employee.id === e.id && isChat(i.thread));
  if (chat) return threadFocus(chat.thread.root.id);
  const waiting = mine.filter((i) => i.status.state === "needsYou");
  const last = e.lastRun;
  if (e.presence === "attention" && last) {
    const holds = waiting.find((i) => [i.thread.root, ...i.thread.replies, ...i.thread.related.map((t) => t.root)].some((r) => r.id === last.id));
    const root = holds?.thread.root.id ?? conversationOf(last) ?? waiting[0]?.thread.root.id;
    if (root) return threadFocus(root);
  }
  const live = e.live.map(conversationOf).find((r) => r !== null);
  if (live) return threadFocus(live);
  const working = e.live.find((r) => r.state === "running");
  const first = waiting[0]?.thread.root.id ?? working?.id ?? mine[0]?.thread.root.id;
  return first ? threadFocus(first) : null;
}

/** How far the clock may fall behind, so a chat leaves Active soon after its day is up. */
const CLOCK_LAG_MS = 5 * 60 * 1000;

/** Now, kept current at the next snooze's end and every few minutes. */
function useWakeClock(marks: Marks): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    // Counted from the last tick: `marks` changes with every chat you read, which would keep putting the next one off.
    const due = Math.min((nextWake(marks, now) ?? Infinity) + 50, now + CLOCK_LAG_MS);
    const h = window.setTimeout(() => setNow(Date.now()), due - Date.now());
    return () => window.clearTimeout(h);
  }, [marks, now]);
  return now;
}

/** Every open thread as an item (null while loading), the context a status is read in, for a conversation the
 *  snapshot does not have, `routines`, the routine each open card on a weekly review names, and `reload` for Try
 *  again. */
export function useStatuses() {
  const { data, error } = useConversations();
  const { snap } = useOrg();
  const marks = useMarks();
  const now = useWakeClock(marks);
  const [since] = useState(seenSince);
  const ctx = useMemo<StatusContext>(() => ({ marks, since, now }), [marks, since, now]);
  const read = useMemo(() => {
    if (!data || !snap) return null;
    const filed = new Set(data.inbox);
    const items = data.threads.flatMap((t) => toItem(t, snap, filed.has(t.root.id), ctx) ?? []);
    return { items, filed };
  }, [data, snap, ctx]);
  return { items: read?.items ?? null, filed: read?.filed ?? null, ctx, routines: data?.routines, error, reload: refreshConversations };
}

/** Forgets the marks of conversations that are no longer open. The shell runs this once. */
export function usePruneMarks() {
  const { data } = useConversations();
  useEffect(() => {
    if (!data) return;
    const ids = (threads: Thread[]) => new Set(threads.map((t) => t.root.id));
    pruneMarks(ids(data.threads), ids(data.threads.flatMap((t) => t.related)));
  }, [data]);
}
