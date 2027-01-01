import { Fragment, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { call, errorMessage } from "../api/client";
import type { Alert, BriefRow, Card, CardReply, CardRoutine, EmployeeView, HireProposal, NewAttachment, OrgSnapshot, PersonView, Run, Thread } from "../api/types";
import { usePendingAnswers } from "../lib/cardAnswers";
import type { CardDecision, Decision, Group } from "../lib/decisions";
import { dateLong, firstName, listNames, plural, shortAge, taskLabel, threadTitle, whenInline, whenShort } from "../lib/format";
import { useQuery, useThread } from "../lib/hooks";
import { lastMoved, useMarkSeen } from "../lib/marks";
import { navigate, openChat, openMember } from "../lib/router";
import { reviewDraft } from "../lib/reviewDrafts";
import { toolName } from "../lib/rules";
import { toast } from "../lib/toasts";
import { aboutWork, activityAt, archivable, askedAbout, askedText, didNotFinish, fromOffice, isLive, isOpen, isTeamWeek, latestFinished, leadOf, reviewResponsibilities, rowThreads, STREAK, threadBusy, threadFocus, wasArchived, type OpenCard } from "../lib/threads";
import { asksWhat, count, routineOf, saidLines, weekAsks, yesFor } from "../lib/teamWeek";
import { kindNames } from "../lib/workTitle";
import { TidyProposal } from "../components/TidyProposal";
import { BlockedCard } from "../components/BlockedCard";
import { Icon, LogoMark, type IconName } from "../components/Icon";
import { Markdown } from "../components/Markdown";
import { ProposalActions, ProposalRecord, hireTitle } from "../components/ProposalCard";
import { extendeeName, pickedWay, wayOptions } from "../components/HireWays";
import { Avatar, tipWhenCut } from "../components/ui";
import { CardImages } from "../components/conversation/CardImages";
import { CardLink, webUrl } from "../components/conversation/CardLink";
import { CardList, CardProposal, CardView, CardWork, ChoiceRows, choiceOptions, filesAreChoices, OwnWords } from "../components/conversation/CardView";
import { lines } from "../components/conversation/RowHistory";
import { ThreadView, useRetry } from "../components/conversation/ThreadView";
import { WeekRows } from "../components/conversation/WeekRows";
import { WhatIChanged } from "../components/conversation/WhatIChanged";
import type { Item } from "../components/conversation/useStatuses";
import { sentence } from "./settings/rows";

// ---------------------------------------------------------------- the model: what each row is and needs

/** One row of the list: something OmegaStar itself needs you for, a hire proposal, a decision (with the group of one
 *  employee's cards it is in), a run holding cards you parked, or a line of the Archive under its day. */
export type Row =
  | { kind: "alert"; id: string; a: Alert }
  | { kind: "hire"; id: string; p: HireProposal }
  | { kind: "decision"; id: string; d: Decision<Item>; group: Group<Item> | null }
  | { kind: "parked"; id: string; run: Run }
  | { kind: "archived"; id: string; item: Item; day: string };

/** What an Inbox entry can do to the threads it is about. */
export type ItemActions = {
  /** Archive it. */
  done: () => void;
  /** Reply and archive it in one go. */
  sendDone: (text: string, attachments: NewAttachment[]) => Promise<void>;
  /** Answer the card at `index` of `run`'s cards. */
  answer: (run: Run, index: number, reply: CardReply) => Promise<void>;
  /** Answer these cards together once the Undo window has passed, settling the entries `ids`. */
  answerMany: (picks: { card: OpenCard; reply: CardReply }[], ids: string[]) => Promise<void>;
};

const handOff = (r: Run): boolean => r.kind.type === "asked" || r.kind.type === "delegated" || r.kind.type === "answered";

/** A thread's own name: its title, a routine's label or a conversation's name. Null for a hand-off with no title of
 *  its own, which the Inbox names by who it is for or from, as "for Bo". */
function ownName(r: Run, employees: EmployeeView[], people: PersonView[]): string | null {
  // A run you started by hand is named by what you asked, not "Manual run".
  if (r.kind.type === "manual" && !r.title) return taskLabel(r.prompt, r.attachments);
  const names = kindNames(r, employees, people);
  const title = threadTitle(r, names);
  return handOff(r) && !r.title ? null : title;
}

/** What an entry is about rather than how it came: the thread's own name, and on a hand-off who it is for (or, for an
 *  answer that came back, who it is from), as "Pricing page for Bo". */
function topic(t: Thread, employees: EmployeeView[], people: PersonView[]): string {
  const r = t.root;
  const names = kindNames(r, employees, people);
  const them = handOff(r) ? names.asker ?? names.manager : undefined;
  const other = them ? `${r.kind.type === "answered" ? "from" : "for"} ${them}` : null;
  return [ownName(r, employees, people), other].filter(Boolean).join(" ") || threadTitle(r, names);
}

/** The first line of what a run said, or why it said nothing. */
const firstLine = (r: Run): string => lines(r.summary)[0] ?? (didNotFinish(r) ? r.error ?? "Didn't finish" : "No report");

/** A list of first names, as "Ada, Bo and Cy". */
function names(ids: string[], employees: EmployeeView[]): string {
  const ns = [...new Set(ids)].flatMap((id) => employees.find((x) => x.id === id) ?? []).map((x) => firstName(x.name));
  return listNames(ns);
}

/** Everyone whose review is in a team's week, by first name. */
const weekNames = (week: Thread, employees: EmployeeView[]) => names(rowThreads(week).map((t) => t.root.employeeId), employees);

/** An alert's row id: one per kind, since each kind shows once at most. */
export const alertId = (a: Alert) => `alert:${a.kind}`;

/** Days between two dates on the calendar: "today", "yesterday", "4 days ago". */
function daysAgo(iso: string, now = new Date()): string {
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const n = Math.round((day(now) - day(new Date(iso))) / 86_400_000);
  return n <= 0 ? "today" : n === 1 ? "yesterday" : `${n} days ago`;
}

/** When the last good backup was, as the backup alert says it: "Last good backup 4 days ago", or "No backup yet". */
const lastGood = (lastAt: string | null) => (lastAt ? `Last good backup ${daysAgo(lastAt)}` : "No backup yet");

/** OmegaStar's own avatar, on what it needs you for: its mark on the sidebar's ultramarine. */
const OmegaAvatar = ({ size }: { size: number }) => (
  <span className="irow-noav omega-av" aria-hidden><LogoMark size={Math.round(size * 0.78)} /></span>
);

/** A card decision in the team's week, which the Inbox shows as the whole week with the card on top; else null. */
const weekCard = (d: Decision<Item>): CardDecision<Item> | null => (d.type === "card" && isTeamWeek(d.item.thread) ? d : null);

/** A decision as the Inbox titles it, and one line on why. Where OmegaStar writes the title it asks the decision;
 *  a card's question, a flagged line and a reply are the employee's own words. */
function ask(d: Decision<Item>, who: string, employees: EmployeeView[], people: PersonView[]): { title: string; why: string | null } {
  const r = d.run;
  switch (d.type) {
    case "card": {
      const { card } = leadOf(d.cards);
      return { title: card.message, why: card.why };
    }
    case "chat": return { title: d.question, why: null };
    case "flag": return reviewResponsibilities(d.text)
      ? { title: `Review ${who}'s responsibilities`, why: "They changed during a background run. OmegaStar kept the current version to avoid overwriting another edit." }
      : { title: d.text, why: null };
    case "proposal": return { title: `Approve ${who}'s skill changes?`, why: null };
    case "blocked":
      return {
        title: r.denials.length === 1 ? `Allow ${who} to use ${toolName(r.denials[0].tool)}?` : `Allow ${r.denials.length} actions ${who} was blocked on?`,
        why: r.denials.length === 1 ? r.denials[0].brief : null,
      };
    case "broken": {
      const name = ownName(d.thread.root, employees, people);
      return {
        title: d.times >= STREAK ? `${name ?? "A schedule"} failed ${d.times} times in a row` : name ? `${name} didn't finish` : "Didn't finish",
        why: lines(r.error)[0] ?? null,
      };
    }
    case "failures": return { title: `${count(d.failures.length)} runs didn't finish`, why: lines(r.error)[0] ?? null };
    case "answered": return { title: firstLine(r), why: null };
  }
}

/** What a decision is part of, by its conversation's own name, unless its `title` says it already. */
function about(d: Decision<Item>, title: string, employees: EmployeeView[], people: PersonView[]): string | null {
  const name = ownName(d.thread.root, employees, people);
  return name && !title.toLowerCase().includes(name.toLowerCase()) ? name : null;
}

/** When a decision started waiting on you. */
const since = (d: Decision<Item>) => (d.type === "card" ? leadOf(d.cards).card.saidAt : null) ?? d.run.endedAt ?? activityAt(d.item.thread);

/** "just now", "5 minutes ago", "3 hours ago", "2 days ago", else the date. */
function ageLong(iso: string | null): string {
  if (!iso) return "";
  const s = Math.max(0, (Date.now() - Date.parse(iso)) / 1000);
  const n = (v: number, unit: string) => `${v} ${unit}${v === 1 ? "" : "s"} ago`;
  if (s < 60) return "just now";
  if (s < 3600) return n(Math.floor(s / 60), "minute");
  if (s < 86_400) return n(Math.floor(s / 3600), "hour");
  if (s < 7 * 86_400) return n(Math.floor(s / 86_400), "day");
  return dateLong(iso);
}

/** `routines`: the routine each open card on a weekly review names, so the team's week can say whose routine a yes is
 *  about; empty while they load. */
export type RowContext = { employees: EmployeeView[]; people: PersonView[]; routines?: CardRoutine[] };

/** What a row shows in the list: the title, whose it is under it, and its age. A row waiting on you is only that; in
 *  Later a parked card is tagged so, and in the Archive a run that failed. */
type RowView = { title: string; meta: string; avatar: ReactNode; tag: "Parked" | "Failed" | null; side: string; sideTip: string; unread: boolean };

export function rowView(row: Row, { employees, people, routines = [] }: RowContext): RowView {
  if (row.kind === "alert") {
    return {
      title: "Backups aren't working", meta: "OmegaStar", avatar: <OmegaAvatar size={28} />, tag: null,
      side: shortAge(row.a.since), sideTip: dateLong(row.a.since), unread: true,
    };
  }
  if (row.kind === "hire") {
    const by = employees.find((e) => e.id === row.p.employeeId);
    return {
      title: hireTitle(row.p), meta: by ? firstName(by.name) : "Former employee", tag: null,
      avatar: <Avatar name={row.p.draft.name} hue={row.p.draft.hue} size={28} proposed />,
      side: shortAge(row.p.createdAt), sideTip: dateLong(row.p.createdAt), unread: false,
    };
  }
  if (row.kind === "parked") {
    const e = employees.find((x) => x.id === row.run.employeeId);
    const cards = row.run.cards.filter((c) => c.parked);
    const at = row.run.endedAt ?? row.run.createdAt;
    return {
      title: cards.length === 1 ? cards[0].message : `${count(cards.length)} parked questions`,
      meta: e ? firstName(e.name) : "Former employee",
      avatar: e ? <Avatar name={e.name} hue={e.hue} image={e.image} size={28} /> : <span className="irow-noav" />,
      tag: "Parked", side: shortAge(at), sideTip: dateLong(at), unread: false,
    };
  }
  if (row.kind === "archived") {
    const { thread: t, employee: e } = row.item;
    const team = isTeamWeek(t);
    const run = latestFinished(t);
    const text = team ? weekNames(t, employees) : run.cards[0] && !lines(run.summary).length ? run.cards[0].message : firstLine(run);
    return {
      title: text, meta: team ? `Your team's week · ${rowThreads(t).length} reviews` : `${firstName(e.name)} · ${topic(t, employees, people)}`,
      avatar: <Avatar name={e.name} hue={e.hue} image={e.image} size={28} />, tag: didNotFinish(run) ? "Failed" : null,
      side: "", sideTip: dateLong(activityAt(t)), unread: false,
    };
  }
  const d = row.d;
  const e = employees.find((x) => x.id === d.run.employeeId) ?? d.item.employee;
  const who = firstName(e.name);
  const week = weekCard(d);
  const lead = week ? week.item.employee : e;
  const { title } = week ? { title: "Your team's week" } : ask(d, who, employees, people);
  // OmegaStar asks what to do with a piece of work that stopped or stands still: the employee did not.
  const office = !week && d.type === "card" && aboutWork(leadOf(d.cards).card);
  const meta = week ? `${who} ${asksWhat(leadOf(week.cards).card, e.id, routineOf(leadOf(week.cards), routines, employees))}`
    : d.type === "failures" ? names(d.failures.map((f) => f.run.employeeId), employees)
    : office ? `OmegaStar · ${who}'s work`
    : [who, about(d, title, employees, people)].filter(Boolean).join(" · ");
  const snoozed = d.item.status.snoozedUntil;
  return {
    title, meta, avatar: office ? <OmegaAvatar size={28} /> : <Avatar name={lead.name} hue={lead.hue} image={lead.image} size={28} />, tag: null,
    side: snoozed ? `Back ${whenInline(snoozed).replace(/^(today|tomorrow) /, "")}` : shortAge(since(d)),
    sideTip: snoozed ? `Comes back ${whenInline(snoozed)}` : dateLong(since(d)), unread: d.item.status.unread,
  };
}

// ---------------------------------------------------------------- a row in the list

/** One row of the list: avatar, the title (two lines at most), whose it is, and its age in a fixed right
 *  track. It only selects. `held`: it left while the pointer was over the list, so it keeps its place, faded. */
export function InboxRow({ id, view, selected, held, onSelect }: { id: string; view: RowView; selected: boolean; held: boolean; onSelect: () => void }) {
  return (
    <div
      role="option" id={`irow-${id}`} aria-selected={selected} tabIndex={selected ? 0 : -1} aria-disabled={held || undefined} data-row={id}
      className={`irow ${selected ? "irow-on" : ""} ${view.unread ? "irow-unread" : ""} ${held ? "irow-held" : ""}`}
      onClick={held ? undefined : onSelect}
    >
      {view.avatar}
      <span className="item-title irow-t" onPointerEnter={tipWhenCut}>{view.title}</span>
      <span className="irow-m">{view.meta}</span>
      <span className="irow-r">
        {held ? <span className="irow-cleared"><Icon name="check" size={12} /> Cleared</span> : (
          <>
            {view.tag ? <span className={`tag ${view.tag === "Failed" ? "tag-attn" : ""}`}>{view.tag}</span> : null}
            {view.side ? <span className="irow-age num" title={view.sideTip}>{view.side}</span> : null}
          </>
        )}
      </span>
    </div>
  );
}

/** A row's place while loading: the same geometry, holding still. */
export function RowSkeleton({ w }: { w: number }) {
  return (
    <div className="irow irow-skel" aria-hidden>
      <span className="skeleton skeleton-c" style={{ width: 28, height: 28 }} />
      <span className="irow-t"><span className="skeleton" style={{ width: `${w}%`, height: 10 }} /></span>
      <span className="irow-m"><span className="skeleton" style={{ width: `${w - 24}%`, height: 8 }} /></span>
      <span className="irow-r"><span className="skeleton irow-age" style={{ width: 18, height: 8 }} /></span>
    </div>
  );
}

// ---------------------------------------------------------------- the open item

/** What the open item needs from the screen. */
export type DetailContext = RowContext & {
  snap: OrgSnapshot | null;
  actionsFor: (d: Decision<Item>) => ItemActions;
  /** Answer a parked card. */
  answerParked: (run: Run, index: number, reply: CardReply) => Promise<void>;
  /** Settle entries `ids` while `go` runs; they come back if it resolves false. */
  settle: (ids: string[], go: () => Promise<boolean>) => void;
  /** Every other row from this employee, for a hire proposal's "Also waiting from". */
  alsoFrom: (employeeId: string, except: string) => { id: string; title: string; age: string }[];
  select: (id: string) => void;
  reviewProposal: (p: HireProposal, from: HTMLElement | null) => void;
  reopen: (id: string) => void;
  /** Archive an alert until what caused it comes back. */
  archiveAlert: (a: Alert) => void;
};

type Portal = (node: ReactNode) => ReactNode;

/** The open item's body, and through `foot` (a portal) its actions in the answer row under it. `slot`: the row's place
 *  for the open card's own buttons (CardView's actionsSlot), so the answer sits where Enter presses it. */
export function DetailBody({ row, ctx, foot, slot }: { row: Row; ctx: DetailContext; foot: HTMLElement | null; slot: HTMLElement | null }) {
  const actions: Portal = (node) => (foot ? createPortal(node, foot) : null);
  if (row.kind === "alert") return <AlertBody a={row.a} ctx={ctx} actions={actions} />;
  if (row.kind === "hire") return <HireBody key={row.p.id} p={row.p} ctx={ctx} actions={actions} />;
  if (row.kind === "parked") return <ParkedBody run={row.run} ctx={ctx} slot={slot} />;
  if (row.kind === "archived") return <ArchivedBody row={row} ctx={ctx} actions={actions} />;
  return <DecisionBody d={row.d} group={row.group} ctx={ctx} actions={actions} slot={slot} />;
}

/** The open item's first line, in its bar: whose it is, and how long ago it came. */
export function Byline({ row, ctx: { employees, people } }: { row: Row; ctx: RowContext }) {
  const of = (id: string) => employees.find((x) => x.id === id) ?? null;
  const by = (): { e?: EmployeeView | null; many?: string; at: string | null; part?: string | null } => {
    switch (row.kind) {
      case "alert": return { many: "OmegaStar", at: row.a.since };
      case "hire": return { e: of(row.p.employeeId), at: row.p.createdAt };
      case "parked": return { e: of(row.run.employeeId), at: row.run.endedAt ?? row.run.createdAt };
      case "archived": return { ...(isTeamWeek(row.item.thread) ? { many: weekNames(row.item.thread, employees) } : { e: row.item.employee }), at: activityAt(row.item.thread) };
      case "decision": {
        const d = row.d;
        if (weekCard(d)) return { many: weekNames(d.item.thread, employees), at: since(d) };
        if (d.type === "failures") return { many: names(d.failures.map((f) => f.run.employeeId), employees), at: since(d) };
        // A chat's own name is its title here.
        return { e: of(d.run.employeeId) ?? d.item.employee, at: since(d), part: d.type === "chat" ? null : about(d, ask(d, "", employees, people).title, employees, people) };
      }
    }
  };
  const { e, many, at, part } = by();
  return (
    <div className="d-by">
      {row.kind === "alert" ? <OmegaAvatar size={24} /> : e ? <Avatar name={e.name} hue={e.hue} image={e.image} size={24} /> : null}
      <b>{many ?? e?.name ?? "Former employee"}</b>
      {part ? <span className="d-by-part trunc" title={part}>{part}</span> : null}
      {at ? <span title={dateLong(at)}>{ageLong(at)}</span> : null}
    </div>
  );
}

/** The open item's title, a step smaller when it is a long question in the employee's own words. */
const Title = ({ text }: { text: string }) => <h2 className={`d-title ${text.length > 90 ? "d-title-sm" : ""}`}>{text}</h2>;

/** The full context comes before the options. Older rows can include attachments. */
function Brief({ card }: { card: Card }) {
  const link = webUrl(card.link);
  const shown = (shows: BriefRow["shows"]): ReactNode => {
    switch (shows) {
      case "images": return card.images.length ? <div className="d-brief-pics"><CardImages paths={card.images.slice(0, 3)} /></div> : null;
      case "link": return link ? <div className="cv-card d-brief-att"><div className="card-about"><CardLink url={link} /></div></div> : null;
      default: return null;
    }
  };
  return (
    <dl className="d-brief">
      {card.brief.map((r, i) => (
        <Fragment key={i}>
          <dt className={r.label.toLowerCase() === "what changed" ? "d-revision" : undefined}>{r.label}</dt>
          <dd><Markdown text={r.text} breaks />{shown(r.shows)}</dd>
        </Fragment>
      ))}
    </dl>
  );
}

/** A card as the card under its brief shows it: without the attachments its brief's rows show already. */
function unshown(card: Card): Card {
  const shows = new Set(card.brief.map((r) => r.shows));
  return { ...card, images: shows.has("images") ? [] : card.images, link: shows.has("link") ? null : card.link };
}

/** The report a decision came from, in full: the evidence for it, and under it the skills its run changed. */
function Report({ who, text, run }: { who: string; text: string | null; run: Run }) {
  if (!text?.trim()) return null;
  return (
    <section className="d-sec d-report" aria-label={`${who}'s report`}>
      <h3 className="d-sec-h">From {who}'s report{run.endedAt ? ` · ${whenShort(run.endedAt)}` : ""}</h3>
      <div className="d-report-body"><Markdown text={text} /></div>
      <WhatIChanged run={run} />
    </section>
  );
}

/** What you asked about a decision's cards and what came back, oldest first. The answer is a reply in the card's
 *  thread, which an open card's entry does not show, so it is said here, under the card it is about. */
function Asked({ runs, who }: { runs: Run[]; who: string }) {
  if (!runs.length) return null;
  return (
    <section className="d-sec" aria-label={`Your questions to ${who}`}>
      <h3 className="d-sec-h">You asked {who}</h3>
      {runs.map((r) => (
        <div key={r.id} className="d-qa">
          <p className="d-qa-q">{askedText(r)}</p>
          {isLive(r)
            ? <p className="d-qa-wait">{r.state === "queued" ? `${who} hasn't started on it yet.` : `${who} is answering…`}</p>
            : r.summary?.trim() ? <div className="d-report-body"><Markdown text={r.summary} /></div>
            : <p className="d-qa-wait">{firstLine(r)}</p>}
        </div>
      ))}
    </section>
  );
}

/** The main action's button for the answer row: black, with ↵ on it. */
function Main({ label, icon, disabled, title, onClick }: { label: string; icon?: IconName; disabled?: boolean; title?: string; onClick: () => void }) {
  return (
    <button type="button" className="btn btn-primary" data-main disabled={disabled} title={title} onClick={onClick}>
      {icon ? <Icon name={icon} size={14} /> : null}{label}<span className="kc">↵</span>
    </button>
  );
}

/** What OmegaStar itself needs you for, opened: backups that keep failing, with Back up now on Enter, Settings at Data
 *  and backups, and Archive (E), which hides it until backups fail again after a good one. */
function AlertBody({ a, ctx, actions }: { a: Alert; ctx: DetailContext; actions: Portal }) {
  const status = useQuery(() => call("backup_status"), [], ["backup:updated"]);
  const [asking, setAsking] = useState(false);
  const running = asking || !!status.data?.running;
  const backUp = async () => {
    setAsking(true);
    try {
      status.set(await call("backup_now"));
    } catch (e) {
      toast(sentence(errorMessage(e)), "err");
      status.reload();
    } finally {
      setAsking(false);
    }
  };
  return (
    <>
      <Title text="Backups aren't working" />
      <p className="d-why">{lastGood(a.lastAt)}. {sentence(a.error)}</p>
      {actions(
        <>
          <button type="button" className="btn btn-primary" data-main disabled={running} onClick={() => void backUp()}>
            <Icon name="refresh" size={14} />{running ? "Backing up…" : <>Back up now<span className="kc">↵</span></>}
          </button>
          <button type="button" className="btn" onClick={() => navigate({ page: "settings", group: "data" })}><Icon name="settings" size={14} /> Settings</button>
          <button type="button" className="btn" title="Hide it until backups fail again (E)" onClick={() => ctx.archiveAlert(a)}>
            <Icon name="archive" size={14} /> Archive
          </button>
        </>,
      )}
    </>
  );
}

function HireBody({ p, ctx, actions }: { p: HireProposal; ctx: DetailContext; actions: Portal }) {
  const proposer = ctx.employees.find((e) => e.id === p.employeeId);
  const who = proposer ? firstName(proposer.name) : "them";
  const also = ctx.alsoFrom(p.employeeId, p.id);
  // A proposal that also offers extending someone's role shows both ways, the proposer's pick chosen to start.
  const [way, setWay] = useState(pickedWay(p));
  const x = p.extend ?? null;
  const grows = x ? extendeeName(x, ctx.snap) : "them";
  const ways = x ? wayOptions(p, { who, extending: grows, hire: `Hire ${p.draft.name}` }) : [];
  const pick = Math.max(0, ways.findIndex((o) => o.way === way));
  return (
    <>
      <Title text={hireTitle(p)} />
      {ways.length ? (
        <div className="hire-ways">
          <ChoiceRows label={hireTitle(p)} options={ways} pick={pick} onPick={(k) => setWay(ways[k]?.way ?? "hire")} disabled={false} />
        </div>
      ) : null}
      <ProposalRecord p={p} proposer={proposer} snap={ctx.snap} extending={x && way === "extend" ? x : null} />
      {also.length ? (
        <section className="d-sec" aria-label={`Also waiting from ${who}`}>
          <h3 className="d-sec-h">Also waiting from {who} <span className="d-sec-n num">{also.length}</span></h3>
          <ul className="d-also-list">
            {also.map((a) => (
              <li key={a.id}>
                <button type="button" className="d-also-row" onClick={() => ctx.select(a.id)}>
                  <span className="d-also-t">{a.title}</span>
                  <span className="d-also-age num">{a.age}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      {actions(
        <ProposalActions
          p={p} proposer={proposer} onReview={(from) => ctx.reviewProposal(p, from)} onDecline={(go) => ctx.settle([p.id], go)}
          way={way} extending={grows} onExtend={(go) => ctx.settle([p.id], go)}
        />,
      )}
    </>
  );
}

/** A card decision's cards, answered in place: its lead card with its buttons in the answer row (`slot`), or under the card
 *  when someone asks the same with other choices; or a run's several questions together. Then the to-dos that go with
 *  them, and who else asks the same. */
function CardBody({ d, group, e, employees, act, actions, slot, inBar = false }: {
  d: CardDecision<Item>; group: Group<Item> | null; e: EmployeeView; employees: EmployeeView[]; act: ItemActions; actions: Portal; slot: HTMLElement | null;
  /** A choice is answered in the answer row alone (`CardView`'s `inBar`). */
  inBar?: boolean;
}) {
  // Beside another's choices the answers stay with their own question, so you never read them as the other's.
  const [own, setOwn] = useState<HTMLElement | null>(null);
  const beside = d.differ.length > 0;
  const who = firstName(e.name);
  const also = names(d.also.map((r) => r.employeeId).filter((id) => id !== e.id), employees);
  const c = leadOf(d.cards);
  const tasks = d.cards.filter((x) => x !== c && x.card.ask.type === "task");
  const rest = d.cards.filter((x) => x !== c && !tasks.includes(x));
  const ids = !rest.length && c.card.ask.type === "items" ? c.card.ask.items.map((i) => i.id) : [];
  const after = (x: OpenCard) => (x.card.ask.type === "task" ? x.card.ask.after ?? null : null);
  const line = (x: OpenCard, steps = false) => <TaskLine key={x.index} c={x} e={e} act={act} steps={steps} />;
  const loose = tasks.filter((x) => !ids.includes(after(x) ?? ""));
  return (
    <>
      {rest.length ? <CardSet d={d} cards={[c, ...rest]} e={e} act={act} actions={actions} /> : (
        <>
          {c.card.brief.length ? <Brief card={c.card} /> : null}
          <div className="d-card d-card-main">
            <CardView
              card={unshown(c.card)} runId={c.run.id} index={c.index} e={e} working={isLive(c.run)} onAnswer={(reply) => act.answer(c.run, c.index, reply)} actionsSlot={beside ? own : slot} inBar={inBar}
              under={(id) => tasks.filter((x) => after(x) === id).map((x) => line(x))}
            />
            {beside ? <div className="d-slot cv-slot" ref={setOwn} /> : null}
          </div>
        </>
      )}
      {loose.length ? <div className="d-subs">{loose.map((x) => line(x, true))}</div> : null}
      {c.card.ask.type === "news" ? d.also.map((r) => (
        <section className="d-sec" key={r.id}>
          <h3 className="d-sec-h">{employees.find((x) => x.id === r.employeeId)?.name ?? "Team update"}</h3>
          {r.cards.filter((update) => !update.answer && update.ask.type === "news" && update.key === c.card.key).map((update, i) => (
            <Fragment key={i}><p>{update.message}</p>{update.why ? <p>{update.why}</p> : null}{update.brief.length ? <Brief card={update} /> : null}</Fragment>
          ))}
        </section>
      )) : also ? <p className="d-note">{also} {d.also.length === 1 ? "asks" : "ask"} the same. Your answer goes to everyone asking.</p> : null}
      {d.differ.length ? <OtherChoices cards={d.differ} employees={employees} act={act} /> : null}
      {group ? <GroupMore d={d} group={group} who={who} act={act} /> : null}
    </>
  );
}

/** The team's week with a card from one of its reviews waiting on you: the title, how many things need a yes and where
 *  each is, then that review's question under who asks, answered in the answer row. Beside its buttons, whose routine
 *  the yes is about, by name. Under it, the week as one list, each asking review's row saying what it asks and where.
 *  A review's news, which asks no yes, sits where the question would. */
function TeamWeekBody({ d, group, ctx, actions, slot }: { d: CardDecision<Item>; group: Group<Item> | null; ctx: DetailContext; actions: Portal; slot: HTMLElement | null }) {
  const { employees, routines = [] } = ctx;
  const e = employees.find((x) => x.id === d.run.employeeId) ?? d.item.employee;
  const who = firstName(e.name);
  const act = ctx.actionsFor(d);
  const lead = leadOf(d.cards);
  const asks = isOpen(lead.card);
  const routine = routineOf(lead, routines, employees);
  const where = weekAsks(d, routines, employees);
  const heading = asks ? "Needs your yes" : `News from ${who}`;
  return (
    <>
      <Title text="Your team's week" />
      <p className="d-why">{where.line}</p>
      <section className="d-sec" aria-label={heading}>
        <h3 className="d-sec-h">{heading}</h3>
        <CardWork card={lead.card} runId={lead.run.id} index={lead.index} name={who} working={isLive(lead.run)} />
        <p className="wk-yes-t"><b>{who}</b>{lead.card.message}</p>
        {lead.card.why ? <p className="d-q-why">{lead.card.why}</p> : null}
        <CardBody d={d} group={group} e={e} employees={employees} act={act} actions={actions} slot={slot} inBar />
      </section>
      <Asked runs={askedAbout(d.thread, d.run)} who={who} />
      <section className="d-sec" aria-label="This week's reviews">
        <h3 className="d-sec-h">This week's reviews</h3>
        <WeekRows week={rowThreads(d.item.thread)} employees={employees} asks={where.rows} />
      </section>
      {asks && !d.differ.length ? actions(<span className="wk-for" title={yesFor(lead.card, e, routine)}>{routine ? <><b>{firstName(routine.owner.name)}'s</b> {routine.label}</> : yesFor(lead.card, e, routine)}</span>) : null}
    </>
  );
}

function DecisionBody({ d, group, ctx, actions, slot }: { d: Decision<Item>; group: Group<Item> | null; ctx: DetailContext; actions: Portal; slot: HTMLElement | null }) {
  useMarkSeen(d.type === "card" && d.cards[0].card.ask.type === "news" ? d.item.thread.root.id : null, since(d));
  const week = weekCard(d);
  if (week) return <TeamWeekBody d={week} group={group} ctx={ctx} actions={actions} slot={slot} />;
  const { employees, people } = ctx;
  const e = employees.find((x) => x.id === d.run.employeeId) ?? d.item.employee;
  const who = firstName(e.name);
  const act = ctx.actionsFor(d);
  const { title, why } = ask(d, who, employees, people);
  const busy = threadBusy(d.thread);
  const root = d.thread.root;
  const failures = d.type === "failures" ? d.failures : null;
  const canArchive = failures ? failures.some((f) => archivable(f.thread, f.item.thread)) : archivable(d.thread, d.item.thread);
  const archiveTip = busy ? `${who} is still working on it` : "Move it to the Archive (E)";
  const archive = (main: boolean, label = "Archive") => main
    ? <Main label={label} icon="archive" disabled={!canArchive} title={archiveTip} onClick={act.done} />
    : <button type="button" className="btn" disabled={!canArchive} title={archiveTip} onClick={act.done}><Icon name="archive" size={14} /> {label}</button>;

  const lead = d.type === "card" ? leadOf(d.cards) : null;
  let body: ReactNode = null;
  let foot: ReactNode = null;
  switch (d.type) {
    case "card":
      body = <CardBody d={d} group={group} e={e} employees={employees} act={act} actions={actions} slot={slot} />;
      break;
    case "blocked":
      body = <div className="d-card d-card-main"><BlockedCard run={d.run} employee={e} /></div>;
      break;
    case "flag":
      foot = reviewResponsibilities(d.text)
        ? <>{archive(true)}<button type="button" className="btn" onClick={() => openMember(e.id)}><Icon name="org" size={14} /> Open profile</button></>
        : archive(true);
      break;
    case "proposal":
      body = <TidyProposal run={root} employee={e} answering={busy} onReply={() => openChat(e.id, threadFocus(root.id))} />;
      break;
    case "broken": {
      const retry = root.kind.type !== "scheduled";
      const more = lines(d.run.error).slice(1);
      body = more.length ? <pre className="d-error">{more.join("\n")}</pre> : null;
      foot = retry ? <><RetryMain run={d.run} who={who} disabled={busy} />{archive(false)}</> : archive(true);
      break;
    }
    case "failures":
      body = <FailureList failures={d.failures} employees={employees} people={people} />;
      foot = <><RetryAllMain d={d} />{archive(false, "Archive all")}</>;
      break;
    case "answered":
      body = <ItemThread item={d.item} thread={d.thread} e={e} onSendDone={act.sendDone} />;
      foot = archive(true);
      break;
    case "chat":
      // Your reply is the answer, so Enter goes to its box and nothing here is the main button.
      body = <ItemThread item={d.item} thread={d.thread} e={e} onSendDone={act.sendDone} />;
      foot = archive(false);
      break;
  }
  const brief = !!lead?.card.brief.length;
  const work = lead && !filesAreChoices(lead.card) ? <CardWork card={lead.card} runId={lead.run.id} index={lead.index} name={who} working={isLive(lead.run)} /> : null;
  const asked = d.type === "card" ? askedAbout(d.thread, d.run) : [];
  const prior = lead?.card.key && lead.card.ask.type !== "news"
    ? [root, ...d.thread.replies].flatMap((r) => r.cards.map((card, index) => ({ run: r, card, index })))
      .reverse().find(({ card }) => card.key === lead.card.key && card.ask.type !== "news" && card.answer?.how === "replaced")
    : null;
  const previous = prior?.card;
  const notes = prior && previous?.ask.type === "items" ? reviewDraft(prior.run.id, prior.index).notes : undefined;
  const talk = d.type === "answered" || d.type === "chat";
  const report = talk || d.type === "proposal" || failures || brief || d.run.summary === why || d.run.summary === title ? null : d.run.summary;
  return (
    <>
      <Title text={talk ? topic(d.thread, employees, people) : title} />
      {d.type === "chat" ? <p className="d-why">{d.question}</p> : why ? <p className="d-why">{why}</p> : null}
      {previous ? <details className="d-history">
        <summary>Compare with the previous decision</summary>
        <p>{previous.message}</p>
        {previous.why && <p>{previous.why}</p>}
        {previous.brief.length > 0 && <Brief card={previous} />}
        {previous.ask.type === "items" && previous.ask.items.map((i) => <div key={i.id}>
          <p>{i.id} · {i.text}</p>
          {notes?.[i.id]?.trim() && <p className="d-note">Your previous note · {notes[i.id]}</p>}
        </div>)}
        {previous.ask.type === "choices" && <p>{previous.ask.choices.join(" · ")}</p>}
      </details> : null}
      {lead && report ? <Report who={who} text={report} run={d.run} /> : null}
      {work}
      {body}
      <Asked runs={asked} who={who} />
      {lead ? null : <Report who={who} text={report} run={d.run} />}
      {foot ? actions(foot) : null}
    </>
  );
}

/** Retry a run that didn't finish, from where it stopped. It stays in the Inbox until the retry is through. */
function RetryMain({ run, who, disabled }: { run: Run; who: string; disabled: boolean }) {
  const { busy, retry } = useRetry(run, who);
  return <Main label={busy ? "Trying again" : "Retry"} icon="refresh" disabled={disabled || busy} title="Try it again from where it stopped" onClick={() => void retry()} />;
}

/** Retry all, for runs that didn't finish on the same error. Each retry carries on where it stopped. */
function RetryAllMain({ d }: { d: Extract<Decision<Item>, { type: "failures" }> }) {
  const [trying, setTrying] = useState(false);
  const retry = async () => {
    setTrying(true);
    const tries = await Promise.allSettled(d.failures.map((f) => call("retry_run", { runId: f.run.id })));
    // An answer OmegaStar already sent again is on its way: nothing to retry, and nothing went wrong.
    const again = (t: PromiseSettledResult<unknown>) => t.status === "rejected" && /already went again/.test(errorMessage(t.reason));
    const went = tries.filter((t) => t.status === "fulfilled" || again(t)).length;
    const failed = tries.find((t) => t.status === "rejected" && !again(t));
    if (went) toast(`Trying ${plural(went, "run")} again`, "ok");
    if (failed?.status === "rejected") toast(errorMessage(failed.reason), "err");
    if (!went) setTrying(false);
  };
  return <Main label={trying ? "Trying again" : "Retry all"} icon="refresh" disabled={trying} title="Try each one again from where it stopped" onClick={() => void retry()} />;
}

/** What a card's employee recommends, in a few words: the choice they marked, or how many of a list they ticked. */
function recommends(card: Card): string | null {
  const a = card.ask;
  if (a.type === "choices") return a.choices[a.recommended] ?? null;
  if (a.type !== "items") return null;
  const n = a.items.filter((i) => i.recommended).length;
  return n ? `${a.verb} ${n} of ${a.items.length}` : null;
}

/** A run's several questions, one under another, the first the entry's title. A choice shows its options as rows, and
 *  No, with the employee's pick already chosen; change any, then one Send answers them all, after an Undo window.
 *  A question that needs words, a list or a
 *  to-do is answered on its own card. Discussion takes place in the original chat. */
function CardSet({ d, cards, e, act, actions }: { d: CardDecision<Item>; cards: OpenCard[]; e: EmployeeView; act: ItemActions; actions: Portal }) {
  const who = firstName(e.name);
  const going = usePendingAnswers();
  const on = (c: OpenCard) => going.some((p) => p.runId === c.run.id && p.index === c.index);
  const choices = cards.filter((c) => c.card.ask.type === "choices" && isOpen(c.card) && !on(c));
  const [picks, setPicks] = useState<Record<number, number | "no">>(() =>
    Object.fromEntries(choices.map((c) => [c.index, c.card.ask.type === "choices" ? c.card.ask.recommended : 0])));
  const working = cards.some((c) => isLive(c.run));
  const waiting = cards.filter((c) => c.card.ask.type !== "choices" && c.card.ask.type !== "news" && isOpen(c.card) && !on(c));
  const asks = cards.some((c) => isOpen(c.card));
  const n = choices.length;
  const reply = (pick: number | "no" = 0): CardReply => (pick === "no" ? { type: "reject" } : { type: "choice", index: pick });
  const send = () => act.answerMany(choices.map((c) => ({ card: c, reply: reply(picks[c.index]) })), [d.id]);
  const label = n === 2 ? "Send both answers" : n === 1 ? "Send the answer" : `Send ${n} answers`;
  return (
    <>
      <ol className="d-qs">
        {cards.map((c, n) => {
          const a = c.card.ask;
          const titled = n === 0;
          const brief = c.card.brief.length > 0;
          const work = titled || filesAreChoices(c.card) ? null : <CardWork card={c.card} runId={c.run.id} index={c.index} name={who} working={isLive(c.run)} />;
          return (
            <li key={c.index} className="d-q">
              {brief ? work : null}
              {titled ? null : <div className="d-q-t">{c.card.message}</div>}
              {!titled && c.card.why ? <div className="d-q-why">{c.card.why}</div> : null}
              {brief ? <Brief card={c.card} /> : work}
              {a.type === "choices" && isOpen(c.card) && !on(c) ? (<>
                {brief ? null : <CardContext card={c.card} />}
                <CardProposal proposal={c.card.proposal} />
                <ChoiceRows<number | "no">
                  label={c.card.message} pick={picks[c.index] ?? a.recommended} disabled={working} onPick={(pick) => setPicks((p) => ({ ...p, [c.index]: pick }))}
                  options={[
                    ...choiceOptions(c.card, c.run.id, c.index),
                    ...(aboutWork(c.card) ? [] : [{ key: "no" as const, label: fromOffice(c.card) ? "Dismiss" : "No" }]),
                  ]}
                />
                <OwnWords sending={working} onAnswer={(reply) => act.answer(c.run, c.index, reply)} />
                {brief ? <CardContext card={unshown(c.card)} /> : null}
              </>) : (
                <div className="d-card"><CardView card={unshown(c.card)} runId={c.run.id} index={c.index} e={e} working={isLive(c.run)} onAnswer={(reply) => act.answer(c.run, c.index, reply)} /></div>
              )}
            </li>
          );
        })}
      </ol>
      {asks ? actions(
        <>
          {n ? (
            <Main
              label={label} disabled={working || waiting.length > 0}
              title={working ? `Waiting for ${who} to finish` : waiting.length ? `Answer ${who}'s other ${waiting.length === 1 ? "question" : "questions"} first` : undefined}
              onClick={send}
            />
          ) : null}
        </>,
      ) : null}
    </>
  );
}

/** A to-do that goes with the entry's lead card, on one line: what to do, then Open and Done. Under an item
 *  its steps are its tooltip; on its own (`steps`) they show under the line, since nothing else says them. */
function TaskLine({ c, e, act, steps: shown }: { c: OpenCard; e: EmployeeView; act: ItemActions; steps: boolean }) {
  const steps = c.card.ask.type === "task" ? c.card.ask.steps.trim() : "";
  return (
    <div className="card-sub">
      <span className="card-sub-mark" aria-hidden>↳</span>
      <span className="card-sub-t" title={!shown && steps ? steps : undefined}>{c.card.message}</span>
      <CardView card={c.card} runId={c.run.id} index={c.index} e={e} working={isLive(c.run)} compact onAnswer={(reply) => act.answer(c.run, c.index, reply)} />
      {shown && steps ? <div className="card-steps card-sub-steps"><Markdown text={steps} breaks /></div> : null}
    </div>
  );
}

/** What a choice card is about: its link and up to three images, as the card shows them in a conversation. */
function CardContext({ card }: { card: Card }) {
  const link = webUrl(card.link);
  if (!link && !card.images.length) return null;
  return (
    <div className="d-q-about">
      <div className="card-about">
        {link ? <CardLink url={link} /> : null}
        {card.images.length ? <CardImages paths={card.images.slice(0, 3)} /> : null}
      </div>
    </div>
  );
}

/** The others in a group: one employee's cards about the same thing. Each shows its pick, and one button answers the
 *  whole group with them. */
function GroupMore({ d, group, who, act }: { d: CardDecision<Item>; group: Group<Item>; who: string; act: ItemActions }) {
  const going = usePendingAnswers();
  const others = group.decisions.filter((x) => x.id !== d.id);
  if (!others.length) return null;
  const ready = group.decisions.filter((x) => {
    const c = x.cards[0];
    return c.card.ask.type === "choices" && isOpen(c.card) && !isLive(c.run) && !going.some((p) => p.runId === c.run.id && p.index === c.index);
  });
  const recommended = (c: OpenCard): CardReply => ({ type: "choice", index: c.card.ask.type === "choices" ? c.card.ask.recommended : 0 });
  const about = group.about.replace(/[-_]+/g, " ");
  return (
    <section className="d-sec" aria-label={`${others.length} more from ${who} about ${about}`}>
      <h3 className="d-sec-h">{count(others.length)} more from {who} about {about}</h3>
      <ul className="d-also-list">
        {others.map((x) => (
          <li key={x.id} className="d-also-row d-also-still">
            <span className="d-also-t">{x.cards[0].card.message}</span>
            <span className="d-also-pick">{recommends(x.cards[0].card)}</span>
          </li>
        ))}
      </ul>
      {ready.length > 1 ? (
        <button type="button" className="btn d-also-all" onClick={() => act.answerMany(ready.map((x) => ({ card: x.cards[0], reply: recommended(x.cards[0]) })), ready.map((x) => x.id))}>
          <Icon name="checklist" size={14} /> Answer {ready.length === 2 ? "both" : `all ${ready.length}`} with {who}'s picks
        </button>
      ) : null}
    </section>
  );
}

/** Others asking the same thing with choices of their own: each one's work, question and recommendation, answered here too.
 *  Whichever you answer goes to everyone asking. */
function OtherChoices({ cards, employees, act }: { cards: OpenCard[]; employees: EmployeeView[]; act: ItemActions }) {
  return (
    <section className="d-sec" aria-label="Others asking the same">
      {cards.map((c) => {
        const e = employees.find((x) => x.id === c.run.employeeId);
        if (!e) return null;
        return (
          <div key={`${c.run.id}:${c.index}`} className="d-other">
            <h3 className="d-sec-h">{firstName(e.name)} asks the same{c.card.ask.type === "choices" ? ", with other choices" : ""}</h3>
            <CardWork card={c.card} runId={c.run.id} index={c.index} name={firstName(e.name)} working={isLive(c.run)} />
            <p className="d-q-t">{c.card.message}</p>
            {c.card.why ? <p className="d-q-why">{c.card.why}</p> : null}
            {c.card.brief.length ? <Brief card={c.card} /> : null}
            <div className="d-card"><CardView card={c.card} runId={c.run.id} index={c.index} e={e} working={isLive(c.run)} onAnswer={(reply) => act.answer(c.run, c.index, reply)} /></div>
          </div>
        );
      })}
      <p className="d-note">Whichever you answer goes to everyone asking.</p>
    </section>
  );
}

/** The runs an entry of failures stands for: who, what each was about, when it stopped, and the way to its thread. */
function FailureList({ failures, employees, people }: { failures: Extract<Decision<Item>, { type: "failures" }>["failures"]; employees: EmployeeView[]; people: PersonView[] }) {
  return (
    <ul className="d-also-list d-fails">
      {failures.map((f) => {
        const e = employees.find((x) => x.id === f.run.employeeId);
        const at = f.run.endedAt ?? f.run.createdAt;
        return (
          <li key={f.id}>
            <button type="button" className="d-also-row" disabled={!e} title={e ? "Open the conversation" : undefined} onClick={() => e && openChat(e.id, threadFocus(f.thread.root.id))}>
              {e ? <Avatar name={e.name} hue={e.hue} image={e.image} size={20} /> : <span className="irow-noav" />}
              <span className="d-also-t"><b>{e ? firstName(e.name) : "Former employee"}</b> <span className="muted">· {topic(f.thread, employees, people)}</span></span>
              <span className="d-also-age num" title={dateLong(at)}>{shortAge(at)}</span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/** A run holding cards you parked: its cards, answered here as on any card. */
function ParkedBody({ run, ctx, slot }: { run: Run; ctx: DetailContext; slot: HTMLElement | null }) {
  const e = ctx.employees.find((x) => x.id === run.employeeId);
  if (!e) return null;
  const who = firstName(e.name);
  const cards = run.cards.flatMap((card, index) => (card.parked ? [{ card, index }] : []));
  const one = cards.length === 1 ? cards[0] : null;
  const working = isLive(run);
  const answer = (index: number, reply: CardReply) => ctx.answerParked(run, index, reply);
  const brief = !!one?.card.brief.length;
  const work = one && !filesAreChoices(one.card) ? <CardWork card={one.card} runId={run.id} index={one.index} name={who} working={working} /> : null;
  return (
    <>
      {brief ? work : null}
      <Title text={one ? one.card.message : `${count(cards.length)} parked questions`} />
      {one?.card.why && !brief ? <p className="d-why">{one.card.why}</p> : null}
      {brief ? null : work}
      {one && brief ? <Brief card={one.card} /> : null}
      <div className="d-card d-card-main">
        {one
          ? <CardView card={unshown(one.card)} runId={run.id} index={one.index} e={e} working={working} onAnswer={(reply) => answer(one.index, reply)} actionsSlot={slot} />
          : <CardList runId={run.id} cards={cards} e={e} working={working} onAnswer={answer} />}
      </div>
    </>
  );
}

/** A line of the Archive, opened: its whole thread, and Reopen when you archived something in it. */
function ArchivedBody({ row, ctx, actions }: { row: Extract<Row, { kind: "archived" }>; ctx: DetailContext; actions: Portal }) {
  const { thread: t, employee: e } = row.item;
  const team = isTeamWeek(t);
  return (
    <>
      {/* Named by what it was about; the report under it says what it said, once. */}
      <Title text={team ? "Your team's week" : topic(t, ctx.employees, ctx.people)} />
      {team ? <FiledWeek week={t} employees={ctx.employees} routines={ctx.routines ?? []} /> : <ItemThread item={row.item} thread={t} e={e} onSendDone={null} />}
      {wasArchived(t) ? actions(<Main label="Reopen" icon="undo" title="Bring it back to the Inbox (E)" onClick={() => ctx.reopen(t.root.id)} />) : null}
    </>
  );
}

/** The team's week once nothing in it waits on you: what you said to its cards, then the week as one list. */
function FiledWeek({ week, employees, routines }: { week: Thread; employees: EmployeeView[]; routines: CardRoutine[] }) {
  const said = saidLines(week, employees, routines);
  return (
    <>
      <p className="wk-done"><Icon name="check" size={14} />{said.length ? `${said.join(" ")} Nothing else needed you.` : "Nothing needed you this week."}</p>
      <section className="d-sec" aria-label="This week's reviews">
        <h3 className="d-sec-h">This week's reviews</h3>
        <WeekRows week={rowThreads(week)} employees={employees} asks={{}} />
      </section>
    </>
  );
}

/** An open entry's thread, live: the same conversation the conversation screen shows, seen once it is in front of you.
 *  The row's other runs head it when it leads the row. */
function ItemThread({ item, thread, e, onSendDone }: { item: Item; thread: Thread; e: EmployeeView; onSendDone: ItemActions["sendDone"] | null }) {
  const id = thread.root.id;
  const live = useThread(id);
  useMarkSeen(item.status.state === "done" ? null : id, lastMoved(live.turns?.map((t) => t.run) ?? []));
  return (
    <div className="d-thread">
      <ThreadView e={e} rootId={id} thread={live} row={id === item.thread.root.id ? item.thread : null} onSendDone={item.status.state === "done" ? null : onSendDone} autoFocus={false} recent />
    </div>
  );
}
