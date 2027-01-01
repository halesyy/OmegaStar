import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { call, errorMessage } from "../../api/client";
import type { EmployeeView, Run, Thread } from "../../api/types";
import { goingOn, isCurrent, type Going } from "../../lib/active";
import { askComposer } from "../../lib/composer";
import { firstName, threadTitle, whenInline } from "../../lib/format";
import { useOrg, useQuery } from "../../lib/hooks";
import { setMark } from "../../lib/marks";
import { chatOnScreen, openChat, openMember } from "../../lib/router";
import { openArchiveOf } from "../../lib/archiveWho";
import { snoozePresets, threadStatus, type Status } from "../../lib/status";
import { toast } from "../../lib/toasts";
import { chatQuestion, isLive, rowThreads, settleHeld, threadFocus } from "../../lib/threads";
import { kindNames } from "../../lib/workTitle";
import { kindIcon } from "../RunRow";
import { Icon, type IconName } from "../Icon";
import { isCut, Popover, tipWhenCut } from "../ui";
import { LaterPreset } from "./LaterMenu";
import { LinkPicker } from "./WorkPanel";
import { newConversationDraft, TEACH_PREFIX } from "./NewConversation";
import { reopen, settleChat, WHERE_ARE_WE } from "./ThreadView";
import { employeeItems, useStatuses, type Item } from "./useStatuses";

/** Where a conversation stands, for its header and its actions: its runs, its state, and whether it can be settled. */
type ThreadState = {
  root: Run | null; runs: Run[]; title: string; status: Status | null; archived: boolean;
  /** Settle can close it: it finished, nothing is running, and no card waits on you (that is answered on the card). */
  canSettle: boolean;
  /** And nothing in it asks you anything either, so Settle is a button of its own rather than a line in the menu. */
  allDone: boolean;
  /** The Inbox row it is in, when it leads one. */
  row: Item | null;
};

/** The thread with `rootId` as its header and actions need it: read on its own (light, no transcripts). */
export function useThreadState(rootId: string | null): ThreadState {
  const { snap } = useOrg();
  const { items, filed, ctx } = useStatuses();
  const q = useQuery<Thread | null>(() => (rootId ? call("thread", { runId: rootId }) : Promise.resolve(null)), [rootId], ["run:updated"]);
  const t = q.data ?? null;
  const root = t?.root ?? null;
  const runs = t ? [t.root, ...t.replies] : [];
  const inRow = rootId ? items?.find((i) => rowThreads(i.thread).some((x) => x.root.id === rootId)) ?? null : null;
  const row = inRow?.thread.root.id === rootId ? inRow : null;
  const own = root ? { root, replies: runs.slice(1), related: [] } : null;
  const status = own ? threadStatus(own, !!(rootId && filed?.has(rootId)), ctx) : row?.status ?? null;
  const canSettle = !!own?.root.endedAt && !own.root.archivedAt && !runs.some(isLive) && !settleHeld(own, inRow?.thread ?? own);
  return {
    root, runs, status, row,
    title: root ? threadTitle(root, kindNames(root, snap?.employees ?? [], snap?.people ?? [])) : row?.title ?? "",
    archived: !!root?.archivedAt,
    canSettle,
    allDone: canSettle && !status?.yours && !chatQuestion(runs),
  };
}

/** Leaving a thread after you snooze it or settle it: call before acting, to fix the employee's next thread still going
 *  while this one is still among the items, then call what it returns to open it (a new conversation when none is left). */
export function useLeave(): (employeeId: string, rootId: string) => () => void {
  const { items } = useStatuses();
  const latest = useRef(items);
  latest.current = items;
  return useCallback((employeeId, rootId) => {
    const mine = employeeItems(latest.current ?? [], employeeId);
    const i = mine.findIndex((x) => x.thread.root.id === rootId);
    const next = i < 0 ? null : mine.slice(i + 1).find(goingOn) ?? mine.slice(0, i).reverse().find(goingOn) ?? null;
    return () => openChat(employeeId, next ? threadFocus(next.thread.root.id) : null, true);
  }, []);
}

/** The longest gap macOS and Windows count as a double-click, unless you change it. */
const DOUBLE_CLICK_MS = 500;
let settledAt = -Infinity;

/** Settles an employee's conversation (`settleChat`) and, when it is the one on screen, moves to their next one. The
 *  second click of a double-click does nothing: by then the next chat has moved up under it. */
export function useSettle() {
  const leave = useLeave();
  return useCallback(async (employeeId: string, rootId: string, title: string) => {
    if (performance.now() - settledAt < DOUBLE_CLICK_MS) return;
    settledAt = performance.now();
    const go = leave(employeeId, rootId);
    if (await settleChat(rootId, title) && chatOnScreen(employeeId, threadFocus(rootId))) go();
  }, [leave]);
}

/** Where a conversation stands when its talk does not say it: put away until later, or settled. Nothing otherwise:
 *  working, up next and needing you are said once, in the reply itself. */
export function QuietState({ s }: { s: ThreadState }) {
  if (s.status?.state === "snoozed") return <span className="convo-state">Later, until {whenInline(s.status.snoozedUntil)}</span>;
  if (s.archived) return <span className="convo-state">Settled</span>;
  return null;
}

/** A word for where a conversation stands, as the menu lists it, and its colour. */
const WORD: Record<Going, { word: string; tone: string }> = {
  needsYou: { word: "Needs you", tone: "status-attn" },
  working: { word: "Working", tone: "status-live" },
  queued: { word: "Up next", tone: "" },
};

/**
 * The conversation's title, which opens a menu of the employee's current conversations (each with where it stands), New
 * conversation, and their earlier conversations (the Archive, showing only theirs), where one goes by itself once it is
 * finished, read and quiet for a day. `rootId` is the open conversation, listed whatever its state, or null for a new one.
 */
export function ConversationPicker({ e, rootId, title }: { e: EmployeeView; rootId: string | null; title: string }) {
  const { items, ctx } = useStatuses();
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const focus = rootId ? threadFocus(rootId) : null;
  const list: { focus: string; title: string; icon: ReturnType<typeof kindIcon>; going: Going | null }[] = employeeItems(items ?? [], e.id)
    .filter((i) => isCurrent(i, ctx.now) || threadFocus(i.thread.root.id) === focus)
    .map((i) => ({ focus: threadFocus(i.thread.root.id), title: i.title, icon: kindIcon(i.thread.root), going: goingOn(i) }));
  if (focus && !list.some((x) => x.focus === focus)) list.unshift({ focus, title, icon: "chat", going: null });
  const go = (f: string | null) => { setOpen(false); openChat(e.id, f); };
  // A title too long for the header is cut with an ellipsis, so its whole text is the button's tooltip instead.
  const words = useRef<HTMLSpanElement>(null);
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const el = words.current;
    if (!el) return;
    const check = () => setCut(isCut(el));
    check();
    const ro = new ResizeObserver(check);
    ro.observe(el);
    return () => ro.disconnect();
  }, [title]);
  return (
    <>
      <h1 className="convo-title">
        <button ref={anchor} type="button" className="convo-pick" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)} data-tip={cut ? undefined : `Conversations with ${firstName(e.name)}`}>
          <span ref={words} className="trunc" title={cut ? title : undefined}>{title}</span>
          <Icon name="chevronDown" size={16} className="convo-pick-chev" />
        </button>
      </h1>
      <Popover anchor={anchor} open={open} onClose={() => setOpen(false)} width={320} align="start">
        <div className="menu convo-menu" role="menu" aria-label={`Conversations with ${firstName(e.name)}`}>
          {list.map((x) => {
            const at = x.going && WORD[x.going];
            return (
              <button key={x.focus} type="button" role="menuitemradio" aria-checked={x.focus === focus} className="menu-item" onClick={() => go(x.focus)}>
                <Icon name={x.icon} size={14} />
                <span className="grow trunc" onPointerEnter={tipWhenCut}>{x.title}</span>
                {at ? <span className={`convo-menu-state ${at.tone}`}>{at.word}</span> : null}
              </button>
            );
          })}
          {list.length ? <div className="menu-sep" /> : null}
          <button type="button" role="menuitemradio" aria-checked={focus === null} className="menu-item" onClick={() => go(null)}>
            <Icon name="plus" size={14} /><span className="grow">New conversation</span>
          </button>
          <button type="button" role="menuitem" className="menu-item" onClick={() => { setOpen(false); openArchiveOf(e.id); }}>
            <Icon name="archive" size={14} /><span className="grow">Earlier conversations</span>
          </button>
        </div>
      </Popover>
    </>
  );
}

type Entry = { label: string; icon: IconName; onSelect: () => void; hint?: string; keep?: boolean };

/**
 * Everything else you can do with a conversation, in one menu: ask where things stand, teach a new task, attach files,
 * link it to another chat about the same thing, put it away until later (or wake it), settle it with E (or reopen it), and open the employee's own page. A new
 * conversation (`rootId` null) has only what fits before its first message.
 */
export function ConversationMenu({ e, rootId, s }: { e: EmployeeView; rootId: string | null; s: ThreadState | null }) {
  const name = firstName(e.name);
  const leave = useLeave();
  const settle = useSettle();
  const anchor = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [later, setLater] = useState(false);
  const [linking, setLinking] = useState(false);
  useEffect(() => {
    if (open) requestAnimationFrame(() => list.current?.querySelector<HTMLButtonElement>("button")?.focus());
  }, [open, later]);
  const close = () => { setOpen(false); setLater(false); setLinking(false); };
  const draft = rootId ? `thread:${rootId}` : newConversationDraft(e.id);
  const busy = !!s?.runs.some(isLive);
  const snoozed = s?.status?.state === "snoozed";

  const recap = async () => {
    if (!rootId) return;
    try { await call("reply_to_run", { runId: rootId, text: WHERE_ARE_WE, archive: false, attachments: [] }); } catch (err) { toast(errorMessage(err), "err"); }
  };
  const snooze = (until: Date) => {
    if (!rootId) return;
    const go = leave(e.id, rootId);
    setMark(rootId, { snoozedUntil: until.toISOString() });
    go();
  };

  const entries: (Entry | "sep")[] = [];
  if (rootId && s?.root) entries.push({ label: "Where are we?", icon: "checklist", onSelect: () => void recap() });
  if (!busy) entries.push({ label: "Teach a new task", icon: "teach", onSelect: () => askComposer(draft, { type: "prefill", text: TEACH_PREFIX }) });
  entries.push({ label: "Attach files", icon: "paperclip", onSelect: () => askComposer(draft, { type: "attach" }) });
  if (rootId && s?.root) {
    entries.push({ label: "Link to another chat", icon: "link", keep: true, onSelect: () => setLinking(true) });
    entries.push("sep");
    if (s.archived) entries.push({ label: "Reopen", icon: "undo", onSelect: () => void reopen(rootId) });
    else {
      entries.push(snoozed
        ? { label: "Wake now", icon: "clock", onSelect: () => setMark(rootId, { snoozedUntil: undefined }) }
        : { label: "Later", icon: "clock", keep: true, onSelect: () => setLater(true) });
      // When all is done, Settle is the button beside this menu.
      if (s.canSettle && !s.allDone) entries.push({ label: "Settle", icon: "check", hint: "E", onSelect: () => void settle(e.id, rootId, s.title) });
    }
  }
  entries.push("sep", { label: `Open ${name}'s page`, icon: "org", onSelect: () => openMember(e.id) });

  const presets = later ? snoozePresets(new Date()) : [];
  return (
    <>
      <button ref={anchor} type="button" className="btn btn-ghost btn-icon btn-sm" aria-label="More" data-tip="More" aria-haspopup="menu" aria-expanded={open} onClick={() => (open ? close() : setOpen(true))}>
        <Icon name="more" size={16} />
      </button>
      <Popover anchor={anchor} open={open} onClose={close} width={linking ? 300 : 248}>
        {linking && rootId ? <LinkPicker rootId={rootId} linked={s?.root?.linked ?? []} onDone={close} /> : <div
          ref={list} className="menu" role="menu" aria-label={later ? "Bring it back" : "Conversation"} data-esc-stop
          onKeyDown={(ev) => {
            if (ev.key !== "ArrowDown" && ev.key !== "ArrowUp") return;
            ev.preventDefault();
            const btns = [...(list.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
            const i = btns.indexOf(document.activeElement as HTMLButtonElement);
            btns[(i + (ev.key === "ArrowDown" ? 1 : btns.length - 1)) % btns.length]?.focus();
          }}
        >
          {later ? presets.map((p) => <LaterPreset key={p.label} preset={p} onPick={() => { close(); snooze(p.until); }} />) : entries.map((it, i) => it === "sep" ? (i > 0 ? <div key={`sep-${i}`} className="menu-sep" /> : null) : (
            <button key={it.label} type="button" role="menuitem" className="menu-item" onClick={() => { if (!it.keep) close(); it.onSelect(); }}>
              <Icon name={it.icon} size={14} />
              <span className="grow">{it.label}</span>
              {it.hint ? <kbd className="kbd">{it.hint}</kbd> : it.keep ? <Icon name="chevronRight" size={13} className="faint" /> : null}
            </button>
          ))}
        </div>}
      </Popover>
    </>
  );
}
