// The browser preview's Office: every command and event of src/api/types.ts, answered from the invented office in
// office.ts. Loaded by src/api/client.ts only under `npm run dev` outside Tauri, so production never contains it.
import type { Transport } from "../api/client";
import type {
  Alert, AnswerHow, CallVoice, Card, CardReply, ChatWork, CommandName, Commands, Employee, EmployeeView, EventName, Events, HireProposal, HumanRequest, OrgSnapshot,
  RemoteStatus, Responsibility, Run, RunEvent, RunKind, SidebarAsk, Thread, Work,
} from "../api/types";
import { asksBack } from "../lib/cardAnswers";
import { heldUntil } from "../lib/usage";
import { unmark } from "../lib/format";
import { setMark } from "../lib/marks";
import { COLLAPSE_KEY, NARROW_EXPANDED_KEY } from "../lib/sidebar";
import { storageSet } from "../lib/storage";
import { setTheme } from "../lib/theme";
import { activityAt, archiveAt, conversationOf, isLive, isOpen, startedByYou } from "../lib/threads";
import { toast } from "../lib/toasts";
import { workTitle } from "../lib/workTitle";
import {
  ahead, cannedAnswer, codexStatus, CRAFT, emptyCompanyPage, emptyOffice, firstRunOffice, fullOffice, HOME, inboxMoreOffice, init, iso, largeOffice,
  liveMoreOffice, mk, NOW, onDay, onUbuntu, own, ownsChangeOffice, ownsSection, quietOffice, review, reviewCardsOffice, setupStatus, teamWeekOffice, tool,
  ubuntuOffice, type World,
} from "./office";
import { imageUrl, installTauriShim } from "./pages";
import { routineLines, teamStats, usageWeek } from "./usage";
import pairQr from "./pair-qr.svg";
import bars from "./clips/bars.mp4?url";
import colours from "./clips/colours.mp4?url";
import count from "./clips/count.mp4?url";
import tone from "./clips/tone.m4a?url";

/** What `?preview=` can be. */
const STATES = [
  "full", "empty", "empty-codex", "first-run", "first-run-signed-out", "first-run-no-answer", "first-run-codex", "first-run-codex-signed-out",
  "first-run-codex-no-answer", "first-run-neither", "loading", "loading-boot", "error", "error-boot",
  "update-failed", "usage-limit", "rate-limit", "api-key", "mixed-api-key", "proxy-no-key",
  "first-run-recheck", "first-run-opening", "first-run-error", "slow-saves", "failed-saves", "quiet", "large-org", "inbox-more",
  "live-more", "thread-error", "notes-gone", "live-arrives", "live-ends", "phone-paired", "phone-error", "claude-missing", "star-ask", "phone-ask",
  "review-cards", "team-week", "team-week-two", "team-week-shared", "team-week-news", "team-week-long", "team-week-answered", "team-week-first",
  "owns-change", "claude-office", "codex-office", "codex-provider", "codex-missing",
  "first-run-ubuntu", "empty-ubuntu", "ubuntu-blocked", "ubuntu-allowed",
] as const;
type State = (typeof STATES)[number];

type Handlers = { [K in CommandName]: (args: Commands[K]["args"]) => Commands[K]["ret"] | Promise<Commands[K]["ret"]> };

const OFFICE_ERROR = { code: "io", message: "Couldn't read the office: the database is busy. Close any other copy of OmegaStar and try again." };
const BOOT_ERROR = { code: "io", message: "Couldn't open the office in ~/Library/Application Support/OmegaStar: another copy of OmegaStar has it open." };
const UPDATE_ERROR = { code: "update", message: "Couldn't download the update: the connection timed out." };
const CREATE_ERROR = { code: "io", message: "Couldn't create the office: the folder ~/Library/Application Support/OmegaStar is read-only." };
const LOGIN_ITEM_ERROR = { code: "io", message: "Couldn't turn on start at login: macOS didn't allow it. You can turn it on later in Settings." };
const SAVE_ERROR = { code: "io", message: "Couldn't save: the office folder is read-only." };
const RELAY_ERROR = { code: "io", message: "Couldn't reach OmegaStar's relay: the connection timed out." };
const THREAD_ERROR = { code: "io", message: "Couldn't load this conversation: its transcript file is locked by another program." };
/** What Settings saves through; the slow-saves and failed-saves states slow or fail exactly these. */
const SAVES: CommandName[] = ["save_settings", "set_background", "backup_now"];
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const notFound = (message: string) => ({ code: "notFound", message });
/** What the chat run `id` is in is about. Mirrors Rust `Office::chat_work`. */
function chatWork(w: World, { employees, people }: OrgSnapshot, id: string): ChatWork {
  const run = (x: string) => w.runs.find((r) => r.id === x);
  const rootOf = (r: Run): string => conversationOf(r) ?? r.id;
  const root = rootOf(run(id)!);
  const turns = new Set(w.runs.filter((r) => rootOf(r) === root).map((r) => r.id));
  const pieces = w.pieces.filter((p) => p.runs.some((x) => turns.has(x)));
  const inThem = new Set(pieces.flatMap((p) => p.runs));
  const parent = (r: Run) => (r.kind.type === "delegated" || r.kind.type === "asked" ? r.kind.parentRunId : null);
  const around = w.runs.filter((r) => !turns.has(r.id) && (inThem.has(r.id) || turns.has(parent(r) ?? "")));
  const name = (r: Run) => workTitle(r, employees, people);
  const linked = run(root)?.linked ?? [];
  const chats = [...new Set([...linked, ...around.filter((r) => conversationOf(r)).map(rootOf)])].flatMap((x) => run(x) ?? []);
  return {
    pieces: pieces.map(({ runs: _, ...p }) => p).sort((a, b) => Number(a.state !== "open") - Number(b.state !== "open")),
    handoffs: around.filter(parent).map((r) => ({ runId: r.id, employeeId: r.employeeId, what: name(r), state: r.state, createdAt: r.createdAt })),
    checks: w.checks.filter((c) => c.state === "open" && turns.has(c.runId ?? "")),
    asking: around.filter((r) => r.endedAt && r.cards.some(isOpen)),
    chats: chats.map((r) => ({ runId: r.id, employeeId: r.employeeId, what: r.title ?? name(r), settled: !!r.archivedAt, linked: linked.includes(r.id) })),
  };
}
const never = <T>() => new Promise<T>(() => {});
const DAY = 86_400_000;
/** No phone paired. */
const UNPAIRED: RemoteStatus = { state: "off", deviceName: null, pairedAt: null, lastSeenAt: null, pushOn: true, canRing: false, error: null, code: null, activity: [] };
/** The prompt of a run started with no instruction. Mirrors Rust `DEFAULT_PROMPT`. */
const DEFAULT_PROMPT = "Work toward your objective. Start from your role skill, pick the most valuable next step, do it, and report.";

function worldFor(state: State): World {
  switch (state) {
    case "empty": return emptyOffice();
    case "empty-codex": case "empty-ubuntu": {
      const w = emptyOffice();
      w.settings.harness = "codex";
      w.setup = setupStatus(w.company, "missing");
      return state === "empty-ubuntu" ? onUbuntu(w, false) : w;
    }
    case "first-run": case "first-run-opening": case "first-run-error": return firstRunOffice();
    case "first-run-signed-out": return firstRunOffice("signed-out", "missing");
    case "first-run-no-answer": return firstRunOffice("no-answer", "missing");
    case "first-run-codex": return firstRunOffice("missing");
    case "first-run-codex-signed-out": return firstRunOffice("missing", "signed-out");
    case "first-run-codex-no-answer": return firstRunOffice("missing", "no-answer");
    case "first-run-neither": case "first-run-recheck": return firstRunOffice("missing", "missing");
    case "first-run-ubuntu": return onUbuntu(firstRunOffice("missing"), false);
    case "ubuntu-blocked": return ubuntuOffice(false);
    case "ubuntu-allowed": return ubuntuOffice(true);
    case "quiet": return quietOffice();
    case "large-org": return largeOffice();
    case "inbox-more": return inboxMoreOffice();
    case "live-more": return liveMoreOffice();
    case "review-cards": return reviewCardsOffice({ count, bars, colours, tone });
    case "team-week": return teamWeekOffice("ask");
    case "team-week-two": return teamWeekOffice("two");
    case "team-week-shared": return teamWeekOffice("shared");
    case "team-week-news": return teamWeekOffice("news");
    case "team-week-long": return teamWeekOffice("long");
    case "team-week-answered": return teamWeekOffice("answered");
    case "team-week-first": return teamWeekOffice("first");
    case "owns-change": return ownsChangeOffice();
    default: {
      const w = fullOffice();
      if (state === "usage-limit") {
        const fiveHour = { percent: 100, resetsAt: ahead(52), resetsText: null };
        const accounts = w.usage.accounts.map(a => ({ ...a, fiveHour }));
        w.usage = { ...w.usage, accounts, fiveHour, heldUntil: fiveHour.resetsAt };
      }
      if (state === "rate-limit") w.usage = { ...w.usage, heldUntil: ahead(13), heldForRateLimit: true };
      if (state === "claude-office" || state === "api-key") {
        w.employees = w.employees.map(e => e.harness === "codex" ? { ...e, harness: null, model: null } : e);
      }
      if (state === "api-key" || state === "mixed-api-key") {
        w.usage = { ...w.usage, fiveHour: null, sevenDay: null, subscription: false, accounts: [] };
      }
      if (state === "star-ask" || state === "phone-ask") w.update = null;
      if (state === "claude-missing") w.setup = setupStatus(w.company, "missing");
      if (state === "codex-office") w.settings.harness = "codex";
      if (state === "codex-provider") {
        w.settings.harness = "codex";
        w.setup.codex = { ...w.setup.codex, account: { signedIn: true, email: null, plan: null, provider: "Northwind Gateway" } };
        w.usage = { ...w.usage, codex: { accounts: [], fiveHour: null, sevenDay: null, note: "A custom model provider reports no limits." } };
      }
      if (state === "codex-missing") w.setup.codex = codexStatus("missing");
      if (state === "proxy-no-key") {
        w.settings.proxy = { url: "http://127.0.0.1:8317", apiKey: "preview-key", managementKey: "" };
        w.usage = { ...w.usage, fiveHour: null, sevenDay: null, observedAt: null, accounts: [], proxyIssue: "Add the CLI proxy's management key in Settings to see its accounts' usage limits." };
      }
      return w;
    }
  }
}

/** `at`, set on this browser's clock like every preview time, moved to the same clock time in the office's zone
 *  `zone`, the clock the office's schedules keep to. */
function onOfficeClock(at: string, zone: string | null): string {
  if (!zone || zone === Intl.DateTimeFormat().resolvedOptions().timeZone) return at;
  const d = new Date(at);
  const wall = Date.UTC(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes());
  const parts = new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric" }).formatToParts(new Date(wall));
  const p = Object.fromEntries(parts.map((x) => [x.type, Number(x.value)]));
  const offset = Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute) - wall;
  return new Date(wall - offset).toISOString();
}

/** The path at `slot` of a card (`file`, `files/<n>` or `item/<n>`), as Rust's `Card::file_at` finds it. */
function fileAt(card: Card | undefined, slot: string): string | null {
  const [where, n] = slot.split("/");
  if (!card) return null;
  if (where === "file" && n === undefined) return card.file;
  if (where === "files") return card.files[Number(n)]?.path ?? null;
  if (where === "item" && card.ask.type === "items") return card.ask.items[Number(n)]?.file ?? null;
  return null;
}

export function previewTransport(): Transport {
  const params = new URLSearchParams(location.search);
  const state: State = STATES.find((s) => s === params.get("preview")) ?? "full";
  const w = worldFor(state);
  let remote: RemoteStatus = state === "phone-paired"
    ? {
        state: "session", deviceName: "Maren's iPhone", pairedAt: iso(NOW - 3 * DAY), lastSeenAt: iso(NOW - 2 * 60_000), pushOn: true, canRing: params.get("calls") !== "silent", error: null, code: null,
        activity: [
          { at: iso(NOW - 2 * 60_000), what: "connected" },
          { at: iso(NOW - 3 * 3_600_000), what: "reply_to_run" },
          { at: iso(NOW - 3 * 3_600_000 - 40_000), what: "answer_card" },
          { at: iso(NOW - 3 * 3_600_000 - 90_000), what: "connected" },
        ],
      }
    : UNPAIRED;
  // `?calls=` turns calls on, with their voice at that state: `fetching`, `failed` or `ready`. `silent` is ready too, for
  // a phone that has not said where to ring it.
  const VOICE_BYTES = 179_000_000;
  const callsAt = params.get("calls");
  let voice: CallVoice = callsAt === "fetching" ? { state: "fetching", done: 60_000_000, total: VOICE_BYTES }
    : callsAt === "failed" ? { state: "failed", message: "The download stopped. Check your internet and try again." }
    : callsAt ? { state: "ready" }
    : { state: "missing", total: VOICE_BYTES };
  if (callsAt) w.settings.calls = { ...w.settings.calls, on: true };
  /** The sidebar's one-time asks that are due, until either of a card's buttons answers it: in `phone-ask` both, the
   *  phone app first, and in `star-ask` the star alone. */
  let asks: SidebarAsk[] = state === "phone-ask" ? ["phone", "star"] : state === "star-ask" ? ["star"] : [];
  // `?backup=` makes automatic backups fail for longer than the copies they keep cover (daily, keeping 3), so the Inbox
  // leads with OmegaStar's alert: `stale-long` with the last good backup 4 days ago, `never` with none.
  const failing = params.get("backup");
  if (failing === "stale-long" || failing === "never") {
    const none = failing === "never";
    w.settings.backup = { ...w.settings.backup, frequency: "daily", keep: 3, dir: none ? w.settings.backup.dir : "/Volumes/Travel/OmegaStar" };
    w.backup = {
      ...w.backup, lastAttemptAt: iso(NOW), checkedAt: null,
      lastError: none ? "Not enough free disk space for a backup: it needs about 2.4 GB." : "The drive Travel isn't connected, so OmegaStar can't reach the backup folder. Connect it and backups carry on by themselves.",
      lastAt: none ? null : onDay(-4, 3), lastFile: none ? null : w.backup.lastFile, lastBytes: none ? null : w.backup.lastBytes,
    };
  }
  /** Each alert kind you archived, beside the last good backup it was archived at (Rust's `archived_alerts`). */
  const archivedAlerts = new Map<string, string | null>();
  /** What `Office::alerts` shows: the backup alert once backups have failed for longer than the copies kept cover, or
   *  at once when there never was a good one (`backup::alert`), unless archived since that last good backup. */
  function alerts(): Alert[] {
    const { frequency, keep } = w.settings.backup;
    const b = w.backup;
    const step = { off: 0, hourly: 3_600_000, daily: DAY, weekly: 7 * DAY }[frequency];
    if (!step || !b.lastError) return [];
    const since = b.lastAt ? iso(Date.parse(b.lastAt) + keep * step) : b.lastAttemptAt;
    if (!since || (b.lastAt && Date.now() <= Date.parse(since))) return [];
    const a: Alert = { kind: "backup", since, lastAt: b.lastAt, error: b.lastError };
    return archivedAlerts.has(a.kind) && archivedAlerts.get(a.kind) === a.lastAt ? [] : [a];
  }

  installTauriShim((at) => {
    const [runId, card, ...slot] = at.split("/");
    const path = fileAt(w.runs.find((r) => r.id === runId)?.cards[Number(card)], slot.join("/"));
    return (path && w.media[path]) || "";
  });
  const theme = params.get("theme");
  if (theme === "light" || theme === "dark" || theme === "system") setTheme(theme, false);
  // The sidebar at every size: collapsed is the rail everywhere, expanded the full sidebar everywhere (src/lib/sidebar.ts).
  const sidebar = params.get("sidebar");
  if (sidebar) {
    storageSet(COLLAPSE_KEY, sidebar === "collapsed" ? "1" : "0");
    storageSet(NARROW_EXPANDED_KEY, sidebar === "collapsed" ? "0" : "1");
  }
  // What counts as new is the last day, so the same threads are unread on every load.
  storageSet("omega.shelvesSince", iso(NOW - DAY));
  if (w.runs.some((r) => r.id === "board-1")) setMark("board-1", { snoozedUntil: onDay(1, 9) });

  // ---------------------------------------------------------------- events

  const subs = new Map<EventName, Set<(payload: never) => void>>();
  function emit<E extends EventName>(name: E, payload: Events[E]) {
    const copy = structuredClone(payload);
    setTimeout(() => subs.get(name)?.forEach((h) => (h as (p: Events[E]) => void)(copy)), 0);
  }
  const emitRun = (r: Run) => emit("run:updated", r);
  function append(runId: string, events: RunEvent[]) {
    (w.events[runId] ??= []).push(...events);
    emit("run:event", { runId, events });
  }

  // ---------------------------------------------------------------- reading the world

  const byId = (id: string) => w.runs.find((r) => r.id === id);
  function need(id: string): Run {
    const r = byId(id);
    if (!r) throw notFound("That run could not be found.");
    return r;
  }
  const rootOf = (r: Run): string => (r.kind.type === "reply" ? r.kind.toRunId : r.kind.type === "answered" && r.kind.thread ? r.kind.thread : r.id);
  function threadOf(rootId: string, related = true): Thread {
    const root = need(rootId);
    const replies = w.runs.filter((r) => r.id !== rootId && rootOf(r) === rootId).sort((a, b) => a.createdAt.localeCompare(b.createdAt));
    return { root, replies, related: related ? (w.related[rootId] ?? []).filter(byId).map((id) => threadOf(id, false)) : [] };
  }
  /** Files a conversation at `at`, or brings it back when that is null. The cards you are talking over close with it and
   *  come back with it, as Rust `Office::settle_chat` does it. */
  function file(root: Run, at: string | null) {
    const { replies } = threadOf(root.id, false);
    const was = root.archivedAt;
    root.archivedAt = at;
    for (const r of [root, ...replies]) {
      for (const c of r.cards) {
        if (at && isOpen(c) && c.discussing) c.answer = { at, how: "settled", text: "", held: false };
        else if (!at && c.answer?.how === "settled" && c.answer.at === was) c.answer = null;
      }
      emitRun(r);
    }
  }
  // Conversations, the replies to reports and the checks on requests run beside the work an employee is given.
  const workLane = (r: Run) => !["task", "reply", "chat", "answered", "replyCheck", "nudge", "unanswered", "waitLook"].includes(r.kind.type);

  function view(e: Employee): EmployeeView {
    const mine = w.runs.filter((r) => r.employeeId === e.id);
    const live = mine.filter(isLive).sort((a, b) => Number(b.state === "running") - Number(a.state === "running") || a.createdAt.localeCompare(b.createdAt));
    const ended = mine.filter((r) => r.endedAt).sort((a, b) => b.endedAt!.localeCompare(a.endedAt!));
    const lastRun = ended.find(workLane) ?? null;
    const attention = !!lastRun && (lastRun.state === "failed" || lastRun.state === "lost" || lastRun.denials.length > 0);
    const fires = w.schedules.filter((s) => s.employeeId === e.id && s.enabled && s.nextFire).map((s) => s.nextFire!).sort();
    return {
      ...e, live, lastRun, working: live.filter((r) => r.state === "running").length,
      presence: live.some((r) => r.state === "running") ? "working" : live.length ? "queued" : attention ? "attention" : "idle",
      nextFire: fires[0] ?? null, lastWorkedAt: ended[0]?.endedAt ?? null, status: w.status[e.id] ?? { number: null, score: null, lastReport: null, next: null },
    };
  }
  /** The last whole message of `r`, as far as the app keeps one: a message held back goes. */
  function lastSaid(r: Run): string | null {
    const said: string[] = [];
    for (const ev of w.events[r.id] ?? []) {
      if (ev.type === "text") said.push(ev.text);
      else if (ev.type === "heldBack") said.pop();
    }
    return said.pop()?.trim().slice(0, 240) ?? null;
  }
  /** What `e` is on, what is up next and what they last finished, by the rules of the app's `Office::work`. */
  function workOf(e: Employee): Work {
    const { live } = view(e);
    const people = w.people.map((p) => ({ ...p, openRequests: 0 }));
    const what = (r: Run) => byId(rootOf(r))?.title ?? workTitle(r, w.employees.map(view), people);
    const listed = new Set(live.map(rootOf));
    const recent = w.runs
      .filter((r) => r.employeeId === e.id && r.endedAt && r.state !== "cancelled" && r.kind.type !== "replyCheck" && r.kind.type !== "waitLook")
      .sort((a, b) => b.endedAt!.localeCompare(a.endedAt!))
      .filter((r) => !listed.has(rootOf(r)) && listed.add(rootOf(r)));
    const ran = new Set(w.runs.flatMap((r) => (r.kind.type === "scheduled" ? [r.kind.scheduleId] : [])));
    const next = w.settings.paused ? [] : [
      ...w.schedules.filter((s) => s.employeeId === e.id && s.enabled && s.nextFire).map((s) => ({ what: s.label, at: s.nextFire! })),
      ...w.checks.filter((c) => c.employeeId === e.id && c.state === "open" && !ran.has(`check:${c.id}`)).map((c) => ({ what: `${c.wait ? "Waiting for" : "Check"}: ${c.what}`, at: c.dueAt })),
    ].sort((a, b) => a.at.localeCompare(b.at));
    return {
      jobs: live.map((r) => ({ runId: r.id, what: what(r), state: r.state, startedAt: r.startedAt, said: lastSaid(r) })),
      next: next.slice(0, 3),
      recent: recent.slice(0, 3).map((r) => ({ runId: r.id, what: what(r), at: r.endedAt!, state: r.state })),
    };
  }
  function snapshot(): OrgSnapshot {
    if (!w.company) throw notFound("There is no company yet.");
    return {
      company: w.company, employees: w.employees.map(view),
      people: w.people.map((p) => ({ ...p, openRequests: w.requests.filter((r) => r.personId === p.id && r.state === "open").length })),
      asks,
    };
  }

  // ---------------------------------------------------------------- work that moves

  let n = 0;
  const nextId = (prefix: string) => `${prefix}-${++n}`;
  // performance.now, not Date: the screenshot script holds the clock still, and a re-check must still be "later".
  const loadedAt = performance.now();

  function finish(r: Run, text: string) {
    if (r.state !== "running") return;
    const at = Date.now();
    append(r.id, [{ type: "text", text }, { type: "result", ok: true, text, turns: 4, durationMs: at - Date.parse(r.startedAt ?? r.createdAt) }]);
    Object.assign(r, { state: "succeeded", endedAt: iso(at), summary: text, turns: 4, durationMs: at - Date.parse(r.startedAt ?? r.createdAt), costUsd: 0.21, contextTokens: 24_000 });
    emitRun(r);
  }

  /** Streams `text` into `r`, `step` words every `every` ms, then finishes it. `from`: how many words are already in. */
  function stream(r: Run, text: string, every: number, from = 0, step = 2) {
    const words = text.match(/\S+\s*/g) ?? [];
    let i = from;
    const timer = window.setInterval(() => {
      if (r.state !== "running") return window.clearInterval(timer);
      if (i >= words.length) {
        window.clearInterval(timer);
        finish(r, text);
        return;
      }
      append(r.id, [{ type: "textDelta", text: words.slice(i, i + step).join("") }]);
      i += step;
    }, every);
  }

  /** Your words into a working run: taken at its next step a few seconds later, as a real run takes them. */
  function steer(r: Run, text: string) {
    const id = `m${Date.now()}`;
    append(r.id, [{ type: "user", text, id }]);
    window.setTimeout(() => append(r.id, [{ type: "heard", id }]), 6000);
  }

  /** A run you started: it waits a moment, starts, reads its notes, thinks a while, checks a second file, and answers.
   *  The pause is long enough for the work line to reach its ad (Sponsor.tsx), and the second file arrives while the
   *  ad is on show. */
  function respond(r: Run, text = cannedAnswer(r.prompt)) {
    w.runs.unshift(r);
    w.events[r.id] = [];
    emitRun(r);
    window.setTimeout(() => {
      if (r.state !== "queued") return;
      Object.assign(r, { state: "running", startedAt: iso(Date.now()) });
      emitRun(r);
      append(r.id, [init(9), { type: "toolCall", id: "r1", tool: "Read", brief: "notes/fernbrook.md" }]);
      window.setTimeout(() => append(r.id, [{ type: "toolResult", id: "r1", ok: true, brief: "36 lines" }]), 1200);
      window.setTimeout(() => append(r.id, [{ type: "toolCall", id: "r2", tool: "Read", brief: "notes/team.md" }]), 7200);
      window.setTimeout(() => append(r.id, [{ type: "toolResult", id: "r2", ok: true, brief: "18 lines" }]), 8400);
      window.setTimeout(() => { if (r.state === "running") stream(r, text, 90); }, 12_000);
    }, 700);
    return r;
  }
  function newRun(employeeId: string, kind: RunKind, prompt: string, o: Partial<Run> = {}): Run {
    const r = mk(nextId("run"), employeeId, kind, prompt, { state: "queued", ...o });
    r.createdAt = iso(Date.now());
    return r;
  }

  /** The live work in the busy office: Juniper's reply streaming, her sub-agent reading, and Otto checking billing. */
  function startLive(billingMs = 40_000) {
    const plan = byId("plan-2");
    const billing = byId("billing-1");
    if (!plan || !billing) return;
    const draft = "Here's the draft. It goes out on **30 January**, 30 days before the change.\n\n> **Subject:** Your Studio plan from 1 March\n>\n> Hi {first name},\n>\n> From 1 March the Studio plan moves from $29 to $34 a month. It's our first change in two years, and it pays for the waitlists and text reminders you asked for.\n>\n> If you're on an annual plan, nothing changes until your renewal date.\n>\n> Questions? Just reply. Mae and the team read every one.\n\nTwo things before it goes:\n\n1. Otto is checking the billing side now. I'll fold his answer in when it's back.\n2. I'd like Harriet to see it before the board update. Shall I send it to her on Friday?";
    const words = draft.match(/\S+\s*/g) ?? [];
    const start = Math.floor(words.length * 0.42);
    w.events[plan.id].push({ type: "textDelta", text: words.slice(0, start).join("") });
    stream(plan, draft, 700, start, 1);
    planDraft = { words, start };

    const activities = ["Reading billing/annual-plans.md", "Searching for \"$29\" in getting-started/", "Reading getting-started/choose-a-plan.md", "Checking 3 articles against the new price"];
    let step = 0;
    const sub = window.setInterval(() => {
      step++;
      if (plan.state !== "running") return window.clearInterval(sub);
      if (step > activities.length) {
        window.clearInterval(sub);
        append(plan.id, [{ type: "taskEnded", taskId: "task-help", outcome: "done", toolUses: 14, tokens: 31_200, durationMs: 64_000 + step * 6000 }]);
        return;
      }
      append(plan.id, [{ type: "taskProgress", taskId: "task-help", activity: activities[step - 1], lastTool: step % 2 ? "Grep" : "Read", toolUses: 7 + step * 2, tokens: 18_400 + step * 3_100, durationMs: 64_000 + step * 6000 }]);
    }, 6000);

    window.setTimeout(() => append(billing.id, [{ type: "toolResult", id: "b3", ok: true, brief: "2 to change, 0 to destroy" }]), 2500);
    window.setTimeout(() => append(billing.id, tool("b4", "Read", "web/src/pages/pricing.tsx", "140 lines")), 6000);
    window.setTimeout(() => finish(billing, "Two places hard-code $29: the pricing page and the upgrade screen. Both now read the price from billing. The new price ID is ready in the infrastructure config; it goes live with one change on 1 March, and annual plans keep their old price ID until renewal."), billingMs);
  }
  // Live work streams in every busy state; in live-more, Otto's delegated check finishes a few seconds in.
  let planDraft: { words: string[]; start: number } | null = null;
  if (state !== "loading" && state !== "loading-boot" && state !== "quiet") startLive(state === "live-more" ? 6000 : undefined);

  /** live-arrives: three seconds in, Juniper asks Mae to update the help centre, and Mae starts on it. */
  function arriveLive() {
    const plan = need("plan-2");
    const task = "Update the three help-centre articles that quote $29 so they say $34 from 1 March.";
    window.setTimeout(() => {
      const help = mk("help-1", "mae", { type: "delegated", parentRunId: plan.id }, task, { state: "running", end: iso(Date.now()) });
      help.createdAt = help.startedAt = iso(Date.now());
      w.runs.unshift(help);
      w.events[help.id] = [init(9), { type: "text", text: "Three articles quote the Studio price. Starting with choose-a-plan." }];
      emitRun(help);
      append(plan.id, [...tool("q9", "mcp__omega__delegate", "Mae: update the help-centre articles that quote $29", "Delegated to Mae"), { type: "delegated", childRunId: help.id, employeeId: "mae", task }]);
      window.setTimeout(() => append(help.id, [{ type: "toolCall", id: "h1", tool: "Read", brief: "help-centre/billing/choose-a-plan.md" }]), 1500);
    }, 3000);
  }

  /** live-ends: everything live finishes in turn: the sub-agent at 2.5 s, Otto's billing check at 4 s, Juniper's
   *  reply at 6.5 s, and the runs waiting to start get going and finish by 8 s, so nothing is live after that. */
  function endLive() {
    const plan = need("plan-2");
    const billing = need("billing-1");
    window.setTimeout(() => append(plan.id, [{ type: "taskEnded", taskId: "task-help", outcome: "done", toolUses: 14, tokens: 31_200, durationMs: 88_000 }]), 2500);
    window.setTimeout(() => finish(billing, "Two places hard-code $29: the pricing page and the upgrade screen. Both now read the price from billing."), 4000);
    window.setTimeout(() => {
      if (plan.state !== "running") return;
      const { words, start } = planDraft!;
      append(plan.id, [{ type: "textDelta", text: words.slice(start).join("") }]);
      finish(plan, words.join(""));
    }, 6500);
    window.setTimeout(() => {
      for (const r of w.runs.filter((x) => x.state === "queued")) {
        Object.assign(r, { state: "running", startedAt: iso(Date.now()) });
        emitRun(r);
        finish(r, "Done. Nothing else to report.");
      }
    }, 8000);
  }
  if (state === "live-arrives") arriveLive();
  if (state === "live-ends") endLive();

  let toasted = false;
  function toastsOnce() {
    if (toasted || params.get("toasts") !== "1") return;
    toasted = true;
    window.setTimeout(() => {
      toast("Sent to Otto: Upgrade Saturday night.", "ok", { label: "Undo", run: () => {} });
      toast("Archived. Also filed 2 related runs", "neutral", { label: "Undo", run: () => {} });
      toast("Couldn't reach staging.fernbrook.app. Rafi tries again at 1:00 am.", "err");
    }, 400);
  }

  // ---------------------------------------------------------------- cards

  function answerOf(c: Card, a: Exclude<CardReply, { type: "ask" | "later" }>): { how: AnswerHow; text: string } {
    switch (a.type) {
      case "choice": return { how: "tapped", text: c.ask.type === "choices" ? c.ask.choices[a.index] ?? "" : "" };
      case "items": {
        const ticked = c.ask.type === "items" ? c.ask.items.filter((i) => a.picks.some((p) => p.id === i.id && p.tick)).map((i) => i.text) : [];
        return { how: "tapped", text: c.ask.type === "items" ? `${c.ask.verb} ${ticked.join(", ")}` : "" };
      }
      case "done": return { how: "tapped", text: "Done" };
      case "dismiss": return { how: "dismissed", text: "" };
      case "reject": case "cant": return { how: "rejected", text: a.type === "cant" ? "Can't" : "No" };
      case "text": return { how: "typed", text: a.text };
      case "seen": return { how: "tapped", text: "" };
    }
  }

  function answerCard({ runId, card, answer }: Commands["answer_card"]["args"]): Run[] {
    const r = need(runId);
    const c = r.cards[card];
    if (!c) throw notFound("That card is gone.");
    const root = need(rootOf(r));
    if (answer.type === "ask") return [respond(newRun(r.employeeId, { type: "reply", toRunId: root.id, label: root.title ?? "Report", task: startedByYou(root), card: true }, `About your card "${c.message}", which stays open until I answer it:\n\n${answer.text}`, { aboutCard: true }))];
    if (answer.type === "later") {
      Object.assign(c, { backAt: answer.until, parked: c.timesBack > 0 });
      w.inbox = w.inbox.filter((id) => id !== root.id);
      emitRun(r);
      return [];
    }
    const held = answer.type !== "seen" && r.cards.some((x, i) => i !== card && isOpen(x));
    c.answer = { at: iso(Date.now()), ...answerOf(c, answer), held };
    c.discussing = false;
    if (!held && answer.type !== "seen") for (const x of r.cards) if (x.answer) x.answer.held = false;
    emitRun(r);
    // A written answer that asks a question keeps the conversation in Chats.
    if (asksBack(answer)) {
      root.steered = true;
      emitRun(root);
      return [];
    }
    const pending = (t: Thread) => t.replies.concat(t.root).some((x) => x.cards.some((card) => !card.answer));
    if (!pending(threadOf(root.id)) && !startedByYou(root) && !root.repliedAt) {
      root.archivedAt = iso(Date.now());
      w.inbox = w.inbox.filter((id) => id !== root.id);
      emitRun(root);
    }
    // The week's reviews are one row: once none of them asks anything, the row files itself, as the app does.
    const lead = Object.entries(w.related).find(([, ids]) => ids.includes(root.id))?.[0];
    if (lead && w.inbox.includes(lead)) {
      const week = [lead, ...w.related[lead]].map((id) => threadOf(id));
      if (!week.some(pending)) {
        const l = need(lead);
        l.archivedAt = iso(Date.now());
        w.inbox = w.inbox.filter((id) => id !== lead);
        emitRun(l);
      }
    }
    return [];
  }

  // ---------------------------------------------------------------- requests and people

  function request(id: string): HumanRequest {
    const r = w.requests.find((x) => x.id === id);
    if (!r) throw notFound("That request could not be found.");
    return r;
  }
  const changed = () => emit("org:changed", null);

  function hire(draft: Commands["hire"]["args"]["draft"]): Employee {
    const slug = draft.name.toLowerCase().replace(/[^a-z]+/g, "-").replace(/^-|-$/g, "") || "new-hire";
    // What you wrote they own starts their page, and nothing is kept beside it.
    const e: Employee = { ...draft, objective: "", id: slug, slug, chatSession: "", hiredAt: iso(Date.now()) };
    w.employees.push(e);
    if (draft.objective.trim()) w.files[`${e.id}/@own/what-you-own.md`] = `# What ${draft.name.split(" ")[0]} owns\n\n${draft.objective.trim()}\n`;
    w.skills[e.id] = [own(slug, `${draft.name.split(" ")[0]}'s role: ${draft.title}`, iso(Date.now()), ["SKILL.md"], { role: true }), CRAFT(iso(Date.now()))];
    w.schedules.push({ ...review(e.id), nextFire: onDay(7, 16) });
    changed();
    return e;
  }

  /** What Juniper answers when you ask from the Hire sheet, picked by a word in the ask: "bill" extends Mae, "ad"
   *  hires Wes, "invoice" extends Ines, "help" extends Mae as a close call,
   *  "support" or "ticket" needs nobody new (see COVERED), and "payroll" fails. Anything else gets the billing answer. */
  const COVERED = "I read who owns what.\n\n**Mae** already answers studios' `support` tickets within a day, so nobody new is needed.";
  function hireAnswer(want: string, runId: string): HireProposal | null {
    if (/payroll/i.test(want)) return null;
    const duty = (name: string, outcome: string, measure: string, skills: string[], decides: string, asksFirst: string): Responsibility =>
      ({ id: nextId("resp"), name, outcome, measure, skills, routines: [], decides, asksFirst, since: iso(Date.now()) });
    const base = { id: nextId("prop"), employeeId: "juniper", runId, state: "open" as const, note: null, hiredId: null, createdAt: iso(Date.now()), resolvedAt: null, missingSkills: [] as string[] };
    const draft = (name: string, title: string, managerId: string, description: string, objective: string, hue: number) => ({
      name, title, description, objective, managerId, skills: { builtins: true, keys: [] }, clearance: "supervised" as const, allowRules: [],
      harness: null, model: null, effort: null, browser: true, autoTidy: true, workspaces: [], hue,
    });
    if (/\bads?\b|advert/i.test(want)) return {
      ...base,
      draft: draft("Wes Hartley", "Paid Ads Lead", "theo", "Plans, writes and runs the paid ads for the March launch.", "Bring in trial signups from paid ads through the March launch, at a cost per signup you've agreed.", 160),
      reason: "Nobody runs ads today, and Theo is at his limit with 7 things waiting on you.",
      extend: {
        employeeId: "theo", after: duty("Paid ads", "Trial signups from paid ads through the March launch.", "Trial signups from ads", ["brand-voice"], "Ad wording within the brand voice.", "Any spend, and every new ad before it runs."),
        why: "Theo would add ads to signups, the blog and the newsletter.", hireWhy: "Nobody runs ads today, and Theo is at his limit with 7 things waiting on you.", pick: "hire", close: false, applied: false,
      },
    };
    if (/invoice/i.test(want)) return {
      ...base,
      draft: draft("Lena Brook", "Accounts Assistant", "ines", "Sends every studio its invoice on the 1st.", "Every studio invoiced on the 1st.", 120),
      reason: "Ines already does the month-end close and knows every studio's plan.",
      extend: {
        employeeId: "ines", after: duty("Invoices out", "Every studio invoiced on the 1st, with none missed.", "Invoices sent on the 1st", ["spreadsheets"], "Sending invoices at each studio's usual price.", "A new price, a discount or a write-off."),
        why: "Ines already does the month-end close and knows every studio's plan.", hireWhy: "Invoicing is a few hours a month, too little for a role of its own.", pick: "extend", close: false, applied: false,
      },
    };
    if (/help/i.test(want)) return {
      ...base,
      draft: draft("Cal Brennan", "Help Centre Writer", "mae", "Keeps the help centre in step with each release.", "Every help article matches the app within a week of a release.", 280),
      reason: "Mae answers the questions these articles cover, so she knows which ones matter.",
      extend: {
        employeeId: "mae", after: duty("Help centre", "Every help article matches the app within a week of a release.", "Articles updated within a week of a release", ["help-centre", "ticket-triage"], "Rewording an article and replacing its screenshots.", "Removing an article or adding a new one."),
        why: "Mae answers the questions these articles cover, so she knows which ones matter.", hireWhy: "A writer would be quicker with screenshots, but has little to do between releases.", pick: "extend", close: true, applied: false,
      },
    };
    return {
      ...base,
      draft: draft("Sol Arden", "Billing Support", "mae", "Answers studio owners' billing questions.", "Every billing question answered within a day.", 200),
      reason: "Mae already answers support and has the refunds skill.",
      extend: {
        employeeId: "mae", after: duty("Billing questions", "Every studio owner's billing question gets an answer within a day.", "Billing questions answered within a day", ["ticket-triage", "refunds"], "Refunds up to $50, and explaining any charge on an invoice.", "Anything about a chargeback, or changing a studio's plan."),
        why: "Mae already answers support and has the refunds skill.", hireWhy: "A second person on the same inbox as Mae.", pick: "extend", close: false, applied: false,
      },
    };
  }

  // ---------------------------------------------------------------- every command

  const h: Handlers = {
    setup_status: () => {
      // first-run-recheck: the checks while the page opens find no Claude Code; any check from half a second on (a
      // re-check you ask for) finds it, signed in. Timed, not counted: React's dev mode runs the first check twice.
      if (state === "first-run-recheck" && performance.now() - loadedAt > 500) w.setup = { ...firstRunOffice("ready", "missing").setup, background: w.setup.background };
      // first-run-ubuntu: the same, for a check after you ran the command.
      if (state === "first-run-ubuntu" && performance.now() - loadedAt > 500) onUbuntu(w, true);
      return { ...w.setup, company: w.company };
    },
    complete_setup: ({ companyName, ceoName, title, harness }) => {
      if (state === "first-run-opening") return never();
      if (state === "first-run-error") throw CREATE_ERROR;
      w.company = { name: companyName, ceoName, title: title ?? "CEO", email: null, reportsTo: null };
      w.setup.company = w.company;
      w.settings.harness = harness;
      w.companyPage = w.companyPage || emptyCompanyPage(companyName);
      return w.company;
    },
    update_company: ({ name, ceoName, title, reportsTo, image }) => {
      w.company = { ...w.company!, name, ceoName, title, reportsTo, image };
      changed();
      return w.company;
    },
    set_background: ({ enabled }) => {
      if (state === "first-run-error") throw LOGIN_ITEM_ERROR;
      w.setup.background = enabled;
      return { ...w.setup, company: w.company };
    },
    org: () => {
      toastsOnce();
      return snapshot();
    },
    answer_ask: ({ ask }) => {
      asks = asks.filter((a) => a !== ask);
      changed();
      return null;
    },
    models: ({ harness }) => harness === "codex" ? [
      { id: "gpt-5.5", name: "GPT-5.5" }, { id: "gpt-5.5-codex", name: "GPT-5.5-Codex" }, { id: "gpt-5.4-mini", name: "GPT-5.4-Mini" },
    ] : [
      { id: "claude-opus-5-5", name: "Opus 5.5" }, { id: "claude-fable-5-2", name: "Fable 5.2" }, { id: "claude-sonnet-5-5", name: "Sonnet 5.5" },
      { id: "claude-haiku-5-5", name: "Haiku 5.5" }, { id: "claude-fable-5-1", name: "Fable 5.1" }, { id: "claude-opus-5", name: "Opus 5" },
    ],
    importable_skills: () => ({ skillsDir: `${HOME}/.claude/skills`, catalog: w.catalog.filter((s) => s.source !== "plugin"), unreadable: 0, error: null }),
    hire: ({ draft }) => hire(draft),
    update_employee: async ({ employeeId, before, draft, owns }) => {
      const current = w.employees.find((e) => e.id === employeeId);
      if (!current) throw notFound("Employee not found.");
      if ((Object.keys(before) as (keyof typeof before)[]).some((k) => JSON.stringify(before[k]) !== JSON.stringify(current[k]))) {
        throw { code: "conflict", message: "Open their profile again to see the latest version." };
      }
      if (owns) await h.save_skill_file({ employeeId, skill: "@own", file: "what-you-own.md", ...owns });
      const employee = { ...current, ...draft };
      w.employees = w.employees.map((e) => (e.id === employeeId ? employee : e));
      changed();
      return employee;
    },
    let_go: ({ employeeId }) => {
      w.employees = w.employees.filter((e) => e.id !== employeeId);
      w.schedules = w.schedules.filter((s) => s.employeeId !== employeeId);
      changed();
      return null;
    },
    schedules: ({ employeeId }) => w.schedules.filter((s) => s.employeeId === employeeId).map((s) => ({ ...s, nextFire: s.nextFire && onOfficeClock(s.nextFire, w.settings.timeZone) })),
    run_now: ({ employeeId, instruction }) => respond(newRun(employeeId, { type: "manual" }, instruction ?? DEFAULT_PROMPT), "Done. Nothing urgent turned up; the details are in my notes."),
    cancel_run: ({ runId }) => {
      const r = need(runId);
      Object.assign(r, { state: "cancelled", endedAt: iso(Date.now()) });
      emitRun(r);
      return null;
    },
    start_task: ({ employeeId, text, attachments }) => {
      const label = text.split("\n")[0].slice(0, 60);
      const r = respond(newRun(employeeId, { type: "task", label, from: null, context: "" }, text, { attachments: attachments.map((a) => a.name) }));
      w.open.unshift(r.id);
      return r;
    },
    open_attachment: () => null,
    read_image: ({ path }) => imageUrl(path),
    open_image: () => null,
    open_report_path: () => null,
    report_file: ({ path }) => {
      const text = state === "notes-gone" ? undefined : w.textFiles[path.replace(/^~\//, `${HOME}/`)];
      if (text === undefined) throw notFound(`Nothing is at ${path} any more.`);
      return text;
    },
    runs: ({ employeeId, limit }) => w.runs.filter((r) => !employeeId || r.employeeId === employeeId).sort((a, b) => b.createdAt.localeCompare(a.createdAt)).slice(0, limit),
    search_runs: ({ query, limit }) => {
      const q = query.toLowerCase();
      return w.runs.filter((r) => [r.prompt, r.summary ?? "", ...r.cards.map((c) => c.message)].some((t) => t.toLowerCase().includes(q))).slice(0, limit);
    },
    queue_hold: ({ runId }) => {
      const r = need(runId);
      const provider = w.employees.find((e) => e.id === r.employeeId)?.harness ?? w.settings.harness;
      const until = heldUntil(provider, w.usage, Date.now());
      return until ? { until, rateLimit: provider === "claude" && w.usage.heldForRateLimit } : null;
    },
    usage_week: ({ starts }) => usageWeek(w, starts),
    routine_lines: ({ employeeId }) => routineLines(w, employeeId),
    week_reviews: () => w.runs.filter((r) => r.kind.type === "scheduled" && r.kind.review && Date.parse(r.createdAt) > Date.now() - 8 * DAY).sort((a, b) => a.createdAt.localeCompare(b.createdAt)),
    team_stats: ({ includeNumbers }) => teamStats(w, includeNumbers),
    run_detail: ({ runId }) => {
      const run = need(runId);
      return { run, events: w.events[runId] ?? [], children: w.runs.filter((r) => (r.kind.type === "delegated" || r.kind.type === "asked") && r.kind.parentRunId === runId) };
    },
    archived: () => {
      const roots = new Set([...w.archive, ...w.open.filter((id) => byId(id)?.archivedAt)]);
      const threads = [...roots].filter(byId).map((id) => threadOf(id)).sort((a, b) => archiveAt(b).localeCompare(archiveAt(a)));
      // Rust's `answered_review_routines`: the routine of each card you answered on a weekly review, news left out.
      const answered = (r: { runId: string; card: number }) => { const c = byId(r.runId)?.cards[r.card]; return !!c?.answer && c.ask.type !== "news"; };
      return { threads, routines: (w.cardRoutines ?? []).filter(answered) };
    },
    conversations: () => {
      const threads = w.open.filter((id) => byId(id) && !byId(id)!.archivedAt).map((id) => threadOf(id)).sort((a, b) => activityAt(b).localeCompare(activityAt(a)));
      const open = (r: { runId: string; card: number }) => { const c = byId(r.runId)?.cards[r.card]; return !!c && !c.answer; };
      return { threads, inbox: w.inbox.filter((id) => threads.some((t) => t.root.id === id)), routines: (w.cardRoutines ?? []).filter(open) };
    },
    thread: ({ runId }) => threadOf(rootOf(need(runId)), false),
    set_archived: ({ runId, archived }) => {
      const root = rootOf(need(runId));
      const ids = [root, ...(w.related[root] ?? [])];
      const at = iso(Date.now());
      for (const id of ids) file(need(id), archived ? at : null);
      if (!archived && !w.open.includes(root)) w.open.unshift(root);
      return ids;
    },
    unarchive_runs: ({ runIds }) => {
      for (const id of runIds) file(need(id), null);
      return null;
    },
    retry_run: ({ runId }) => {
      const r = need(runId);
      const root = need(rootOf(r));
      const kind: RunKind = startedByYou(root) ? { type: "reply", toRunId: root.id, label: root.title ?? "Conversation", task: true, card: false } : r.kind;
      return respond(newRun(r.employeeId, kind, r.prompt, { omegaWrote: true }), "Done this time. The connection held, and everything checks out.");
    },
    reply_to_run: ({ runId, text, archive, attachments }) => {
      const root = need(rootOf(need(runId)));
      // A turn still working takes your words at its next step, as the app's does.
      const replies = threadOf(root.id, false).replies;
      const latest = replies[replies.length - 1] ?? root;
      if (latest.state === "running" && !attachments.length) {
        steer(latest, text);
        latest.steered = true;
        emitRun(latest);
        return latest;
      }
      root.repliedAt = iso(Date.now());
      if (archive) file(root, iso(Date.now()));
      if (!w.open.includes(root.id)) w.open.unshift(root.id);
      return respond(newRun(root.employeeId, { type: "reply", toRunId: root.id, label: root.title ?? "Report", task: startedByYou(root), card: false }, text, { attachments: attachments.map((a) => a.name) }));
    },
    approve_blocked: ({ runId, rules, always }) => {
      const r = need(runId);
      const e = w.employees.find((x) => x.id === r.employeeId);
      if (always && e) {
        e.allowRules = [...new Set([...e.allowRules, ...rules])];
        changed();
      }
      const root = need(rootOf(r));
      root.archivedAt = iso(Date.now());
      emitRun(root);
      return respond(newRun(r.employeeId, r.kind, r.prompt, { allowOnce: always ? [] : rules, omegaWrote: true }), "Done. The draft campaign is ready to schedule for 30 January.");
    },
    set_discussion: ({ runId, discussing }) => {
      const r = need(runId);
      if (!r.cards.some(isOpen)) throw { code: "conflict", message: "That decision is already closed." };
      for (const c of r.cards.filter(isOpen)) c.discussing = discussing;
      emitRun(r);
      return r;
    },
    answer_card: answerCard,
    card_file: ({ runId, card, slot }) => {
      const path = fileAt(need(runId).cards[card], slot ?? "file");
      const text = path ? w.textFiles[path] : undefined;
      if (text === undefined) throw notFound("That file is no longer there.");
      return text;
    },
    save_card_file: ({ runId, card, base, text }) => {
      const r = need(runId);
      const c = r.cards[card];
      if (!c?.file) throw notFound("That card shows no file.");
      if (c.answer) throw { code: "conflict", message: "That card was already answered." };
      if (isLive(r)) throw { code: "conflict", message: "It is still working, so edit the file when it finishes." };
      if (w.textFiles[c.file] !== base) throw { code: "conflict", message: "The file changed since you opened it, so your text was not saved. Copy it, then press Edit again." };
      if (text === base) return null;
      w.textFiles[c.file] = text;
      c.edited = true;
      emitRun(r);
      return null;
    },
    save_card_item: ({ runId, card, item, base, text }) => {
      const r = need(runId);
      const c = r.cards[card];
      const i = c?.ask.type === "items" ? c.ask.items.find((x) => x.id === item) : undefined;
      const words = text.trim();
      if (!i) throw notFound("That card has no such item.");
      if (c.answer && !c.parked) throw { code: "conflict", message: "That card was already answered." };
      if (isLive(r)) throw { code: "conflict", message: "It is still working, so edit the item when it finishes." };
      if (i.text !== base) throw { code: "conflict", message: "The item changed since you opened it, so your text was not saved. Copy it, then press Edit again." };
      if (!words) throw { code: "invalid", message: "There is no text to save. To leave this one out, press Cancel and untick it." };
      if ([...words].length > 2000) throw { code: "invalid", message: `An item is at most 2000 characters, and this has ${[...words].length}. Shorten it, then save it again.` };
      if (words === base) return null;
      const file = i.file ? w.textFiles[i.file]?.split(base) : undefined;
      if (i.file && file?.length === 2) w.textFiles[i.file] = file.join(words);
      Object.assign(i, { text: words, edited: true });
      emitRun(r);
      return null;
    },
    card_media: () => {
      throw notFound("The preview plays a card's file from its address.");
    },
    parked_runs: () => w.runs.filter((r) => r.cards.some((c) => c.parked)),
    chat_work: ({ runId }) => chatWork(w, snapshot(), runId),
    link_chats: ({ runId, other, linked }) => {
      const [a, b] = [need(rootOf(need(runId))), need(rootOf(need(other)))];
      for (const [x, y] of [[a, b], [b, a]]) {
        x.linked = (x.linked ?? []).filter((id) => id !== y.id).concat(linked ? y.id : []);
        emitRun(x);
      }
      return null;
    },
    set_work_state: ({ id, state }) => {
      const p = w.pieces.find((x) => x.id === id);
      if (!p) throw notFound("That piece of work is gone.");
      Object.assign(p, { state, closedAt: state === "open" ? null : iso(Date.now()), result: state === "open" ? null : `${w.company?.ceoName ?? "You"} ${state === "done" ? "marked it done" : "dropped it"}.` });
      changed();
      return null;
    },
    employee_work: ({ employeeId }) => {
      const e = w.employees.find((x) => x.id === employeeId);
      if (!e) throw notFound("employee not found");
      return workOf(e);
    },
    employee_skills: ({ employeeId }) => w.skills[employeeId] ?? [],
    checks: ({ employeeId }) => w.checks.filter((c) => c.employeeId === employeeId),
    drop_check: ({ checkId }) => {
      const c = w.checks.find((x) => x.id === checkId);
      if (!c) throw notFound("That check is gone.");
      Object.assign(c, { state: "dropped", closedAt: iso(Date.now()) });
      changed();
      return c;
    },
    tidy: ({ employeeId }) => respond(newRun(employeeId, { type: "tidy", reason: "manual", signature: [], plan: null }, "Tidy your skills and notes."), "Tidied: nothing big to change. Merged one repeated rule."),
    approve_tidy: ({ runId }) => {
      const r = need(runId);
      const turns = threadOf(r.id, false).replies;
      if (turns.some(isLive)) throw { code: "conflict", message: "wait for their answer: the plan may change" };
      if (turns.concat(r).some((x) => x.cards.some(isOpen))) throw { code: "conflict", message: "Answer the card first, or dismiss it." };
      r.approvedAt = r.archivedAt = iso(Date.now());
      w.inbox = w.inbox.filter((id) => id !== rootOf(r));
      emitRun(r);
      return respond(newRun(r.employeeId, { type: "tidy", reason: "approved", signature: [], plan: r.proposed }, "Make the changes Maren approved."), "Done. weekly-report is split in two, and old-launch-checklist is retired.");
    },
    read_skill_file: ({ employeeId, skill, file }) => {
      const text = w.files[`${employeeId}/${skill}/${file}`];
      if (text === undefined) throw notFound(`${skill}/${file} doesn't exist yet.`);
      return text;
    },
    save_skill_file: ({ employeeId, skill, file, base, text }) => {
      const key = `${employeeId}/${skill}/${file}`;
      const before = w.files[key] ?? null;
      if (before !== base) throw { code: "conflict", message: "This file changed while you were editing it, in the same place as your change. Copy your text, press Cancel, then Edit, and redo your change." };
      w.files[key] = text;
      const rev = { id: nextId("rev"), runId: null, at: iso(Date.now()), skill, file, change: before === null ? "added" as const : "modified" as const, before, after: text };
      (w.revisions[employeeId] ??= []).unshift(rev);
      changed();
      return rev;
    },
    company_page: () => ({ text: w.companyPage, findings: [] }),
    save_company_page: ({ text }) => {
      w.companyPage = text;
      return { text, findings: [] };
    },
    skill_history: ({ employeeId }) => w.revisions[employeeId] ?? [],
    revert_revision: ({ revisionId }) => {
      const [employeeId, rev] = Object.entries(w.revisions).flatMap(([id, all]) => all.map((r) => [id, r] as const)).find(([, r]) => r.id === revisionId) ?? [];
      if (!employeeId || !rev) throw notFound("That change could not be found.");
      const key = `${employeeId}/${rev.skill}/${rev.file}`;
      if (rev.before === null) delete w.files[key];
      else w.files[key] = rev.before;
      changed();
      return { ...rev, id: nextId("rev"), at: iso(Date.now()), before: rev.after, after: rev.before };
    },
    promote_skill: ({ skill }) => {
      const info = { id: `user:${skill}`, name: skill, description: "Copied from an employee's skills.", source: "user" as const };
      w.catalog.push(info);
      return info;
    },
    import_skills: ({ employeeId, skillIds }) => respond(newRun(employeeId, { type: "organize", imported: skillIds.map((id) => ({ id, name: id.split(":").pop() ?? id })), settled: false }, "Organize the skills Maren imported for you."), "Organized them into my own skills."),
    staged_imports: ({ employeeId }) => w.staged[employeeId] ?? [],
    organize: ({ employeeId }) => {
      const staged = w.staged[employeeId] ?? [];
      w.staged[employeeId] = [];
      return respond(newRun(employeeId, { type: "organize", imported: staged.map((s) => ({ id: `user:${s.name}`, name: s.name })), settled: false }, "Organize the skills Maren imported for you."), "Organized them into my own skills.");
    },
    revert_run: () => ({ undone: 2, kept: [] }),
    import_originals: ({ runId }) => w.originals[runId] ?? [],
    remove_originals: ({ names }) => names,
    settle_originals: ({ runId }) => {
      const r = need(runId);
      if (r.kind.type === "organize") r.kind = { ...r.kind, settled: true };
      emitRun(r);
      return r;
    },
    add_person: ({ draft }) => {
      const p = { ...draft, id: nextId("person"), addedAt: iso(Date.now()) };
      w.people.push(p);
      changed();
      return p;
    },
    update_person: ({ person }) => {
      w.people = w.people.map((p) => (p.id === person.id ? person : p));
      changed();
      return person;
    },
    remove_person: ({ personId }) => {
      w.people = w.people.filter((p) => p.id !== personId);
      changed();
      return null;
    },
    requests: ({ personId, employeeId, state: s }) => w.requests.filter((r) => (!personId || r.personId === personId) && (!employeeId || r.employeeId === employeeId) && (!s || r.state === s)),
    resolve_request: ({ requestId, state: s, response }) => {
      const r = request(requestId);
      Object.assign(r, { state: s, response, resolvedAt: iso(Date.now()) });
      if (r.delivery?.watch) r.delivery.watch.phase = { type: "stopped", at: iso(Date.now()) };
      emit("request:updated", r);
      return r;
    },
    watch_request: ({ requestId, action }) => {
      const r = request(requestId);
      const watch = r.delivery?.watch;
      if (watch) {
        const at = iso(Date.now());
        if (action === "check") watch.lastCheckedAt = at;
        if (action === "nudge") watch.nudgedAt = at;
        if (action === "stop") watch.phase = { type: "stopped", at };
        if (action === "resume") watch.phase = { type: "watching" };
      }
      emit("request:updated", r);
      return r;
    },
    proposals: () => w.proposals,
    approve_proposal: ({ proposalId, draft, note }) => {
      const p = w.proposals.find((x) => x.id === proposalId);
      if (!p) throw notFound("That proposal is gone.");
      const e = hire(draft);
      Object.assign(p, { state: "approved", note, hiredId: e.id, resolvedAt: iso(Date.now()) });
      emit("proposal:updated", p);
      return e;
    },
    extend_proposal: ({ proposalId, note }) => {
      const p = w.proposals.find((x) => x.id === proposalId);
      if (!p) throw notFound("That proposal is gone.");
      const x = p.extend;
      const e = x && w.employees.find((m) => m.id === x.employeeId);
      if (!x || !e) throw notFound("This proposal only offers a hire.");
      // As Rust's put_own_section: the section goes onto their page, over the one it widens or at its end.
      const key = `${e.id}/@own/what-you-own.md`;
      const label = (id: string) => w.schedules.find((sc) => sc.id === id)?.label ?? id;
      const page = w.files[key] ?? `# What ${e.name.split(" ")[0]} owns\n`;
      const was = x.before ? ownsSection(x.before, label) : null;
      w.files[key] = was && page.includes(was) ? page.replace(was, ownsSection(x.after, label)) : `${page.trimEnd()}\n\n${ownsSection(x.after, label)}\n`;
      Object.assign(p, { state: "approved", note, resolvedAt: iso(Date.now()), extend: { ...x, applied: true } });
      emit("proposal:updated", p);
      changed();
      return e;
    },
    ask_hire: ({ want }) => {
      const r = newRun("juniper", { type: "manual" }, `${w.company?.ceoName ?? "You"} asked from the Hire sheet: "${want}"`);
      const covered = /support|ticket/i.test(want);
      const p = covered ? null : hireAnswer(want, r.id);
      respond(r, p ? `I suggested ${p.extend?.pick === "extend" ? "extending a role" : "a hire"}.` : "I couldn't finish.");
      window.setTimeout(() => {
        if (covered) return finish(r, COVERED);
        if (!p) {
          Object.assign(r, { state: "failed", endedAt: iso(Date.now()), error: "The run stopped before it answered." });
          emitRun(r);
          return;
        }
        w.proposals.unshift(p);
        emit("proposal:updated", p);
      }, 3500);
      return r;
    },
    // As the office decides it: the run's proposal, else its last line once it ended well, else failed once it stopped.
    hire_ask: ({ runId }) => {
      const r = w.runs.find((x) => x.id === runId);
      if (!r) throw notFound("run not found");
      const proposal = w.proposals.find((p) => p.runId === runId);
      if (proposal) return { at: "proposed", proposal };
      if (r.state === "queued" || r.state === "running") return { at: "working" };
      if (r.state !== "succeeded") return { at: "failed" };
      // Its last line with words as plain text, as the office's `plain_line` reads it: a heading, quote or list mark
      // only with a space after it, `[words](link)` as its words (a link may hold one pair of brackets), and emphasis
      // and code marks as `unmark` drops them.
      const plain = (l: string) => unmark(l.trim().replace(/^(?:(?:#{1,6}|[-*+])\s+|>\s*)+/, "").replace(/\[([^[\]]*)\]\((?:[^()]|\([^()]*\))*\)/g, "$1")).trim();
      const line = (r.summary ?? "").split("\n").map(plain).filter((l) => /[\p{Alphabetic}\p{N}]/u.test(l)).pop() ?? null;
      return { at: "answered", line };
    },
    decline_proposal: ({ proposalId, note }) => {
      const p = w.proposals.find((x) => x.id === proposalId);
      if (!p) throw notFound("That proposal is gone.");
      Object.assign(p, { state: "declined", note, resolvedAt: iso(Date.now()) });
      emit("proposal:updated", p);
      return p;
    },
    settings: () => w.settings,
    save_settings: ({ settings, keepPaused }) => {
      w.settings = keepPaused ? { ...settings, paused: w.settings.paused } : settings;
      changed();
      emit("alerts:updated", null);
      return w.settings;
    },
    open_data_dir: () => null,
    backup_status: () => w.backup,
    backup_now: () => {
      w.backup = { ...w.backup, running: true };
      window.setTimeout(() => {
        w.backup = { ...w.backup, running: false, lastAt: iso(Date.now()), lastAttemptAt: iso(Date.now()), lastError: null };
        emit("backup:updated", w.backup);
        emit("alerts:updated", null);
      }, 1800);
      emit("backup:updated", w.backup);
      return w.backup;
    },
    alerts: () => alerts(),
    archive_alert: ({ kind }) => {
      const a = alerts().find((x) => x.kind === kind);
      if (a) {
        archivedAlerts.set(a.kind, a.lastAt);
        emit("alerts:updated", null);
      }
      return alerts();
    },
    pick_backup_dir: () => `${HOME}/Backups/OmegaStar`,
    open_backup_dir: () => null,
    remote_status: () => remote,
    remote_pair_start: () => {
      if (state === "phone-error") throw RELAY_ERROR;
      const code = { qr: pairQr, link: "omegastar://pair?v=1&relay=relay.example.com&room=preview&key=preview", expiresAt: iso(Date.now() + 5 * 60_000) };
      remote = { ...remote, state: "pairing", code };
      emit("remote:updated", remote);
      return code;
    },
    remote_pair_cancel: () => {
      remote = { ...remote, state: remote.deviceName ? "online" : "off", code: null };
      emit("remote:updated", remote);
      return null;
    },
    remote_unpair: () => {
      remote = UNPAIRED;
      emit("remote:updated", remote);
      return null;
    },
    remote_set_push: ({ on }) => {
      remote = { ...remote, pushOn: on };
      emit("remote:updated", remote);
      return remote;
    },
    calls_status: () => voice,
    calls_fetch: () => {
      voice = { state: "fetching", done: 0, total: VOICE_BYTES };
      emit("calls:updated", voice);
      return null;
    },
    usage_limits: () => w.usage,
    refresh_usage: () => {
      w.usage = { ...w.usage, observedAt: iso(Date.now()) };
      emit("usage:updated", w.usage);
      return w.usage;
    },
    use_signed_in_account: () => {
      w.usage = { ...w.usage, accountIssue: null };
      emit("usage:updated", w.usage);
      return w.company!;
    },
    // With `dictated=1` every message was just dictated with Vibe Typer, so sending one plays its reward.
    last_dictation: () => (params.get("dictated") === "1" ? Date.now() : null),
    check_update: () => w.update,
    // A real update restarts the app, so it never answers.
    install_update: () => (state === "update-failed" ? Promise.reject(UPDATE_ERROR) : never<null>()),
  };

  return {
    async invoke(name, args) {
      if (state === "loading-boot" || (state === "loading" && name !== "setup_status")) return never();
      if (state === "error-boot" && name === "setup_status") throw BOOT_ERROR;
      if (state === "error" && name !== "setup_status") throw OFFICE_ERROR;
      if (state === "thread-error" && name === "thread") throw THREAD_ERROR;
      if (state === "slow-saves" && SAVES.includes(name)) await wait(1500);
      if (state === "failed-saves" && SAVES.includes(name)) { await wait(600); throw SAVE_ERROR; }
      await wait(0);
      const run = h[name] as (a: typeof args) => Commands[typeof name]["ret"] | Promise<Commands[typeof name]["ret"]>;
      return structuredClone(await run(args));
    },
    listen(name, handler) {
      let set = subs.get(name);
      if (!set) subs.set(name, (set = new Set()));
      set.add(handler as (payload: never) => void);
      return Promise.resolve(() => void set.delete(handler as (payload: never) => void));
    },
  };
}
