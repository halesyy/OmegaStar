import { useEffect, useRef, useState } from "react";
import { call, errorMessage } from "../../api/client";
import type { ChatWork, EmployeeView, Run, RunState } from "../../api/types";
import { answerCard } from "../../lib/cardAnswers";
import { firstName, listNames, plural, threadTitle, whenInline } from "../../lib/format";
import { useOrg, useQuery } from "../../lib/hooks";
import { openChat, openRun } from "../../lib/router";
import { isLive, isOpen, rowThreads, startedByYou, threadFocus } from "../../lib/threads";
import { toast } from "../../lib/toasts";
import { kindNames } from "../../lib/workTitle";
import { Icon } from "../Icon";
import { Markdown } from "../Markdown";
import { Avatar, Popover } from "../ui";
import { CardList } from "./CardView";
import { openChats, useStatuses } from "./useStatuses";

const STATE: Record<RunState, { word: string; tone: string }> = {
  queued: { word: "Up next", tone: "status-wait" }, running: { word: "Working", tone: "status-live" }, succeeded: { word: "Done", tone: "" },
  failed: { word: "Didn't finish", tone: "status-attn" }, lost: { word: "Didn't finish", tone: "status-attn" }, cancelled: { word: "Stopped", tone: "" },
};
const live = (h: { state: RunState }) => h.state === "running" || h.state === "queued";

/** The plan in front of you in a chat: the newest with steps. */
const planOf = (runs: Run[]) => [...runs].reverse().find((r) => r.chatPlan?.steps.length)?.chatPlan;

/** Whether the panel has something to say about a chat, so it can open by itself. */
export const hasWork = (runs: Run[], work: ChatWork | undefined): boolean =>
  !!planOf(runs) || !!work && (work.pieces.length > 0 || work.checks.length > 0 || work.asking.length > 0 || work.chats.length > 0 || work.handoffs.some(live));

const failed = (err: unknown) => toast(errorMessage(err), "err");

/** What the chat is about, beside it: the piece of work and its plan, what waits on you elsewhere, what is under way and
 *  still to come, and your other chats about it. */
export function WorkPanel({ rootId, runs, work, name, onClose }: {
  rootId: string; runs: Run[]; work: ChatWork | undefined; name: string; onClose: () => void;
}) {
  const { snap } = useOrg();
  const employees = snap?.employees ?? [];
  const who = (id: string) => firstName(employees.find((e) => e.id === id)?.name ?? "Former employee");
  const plan = planOf(runs);
  const sources = [...runs].reverse().find((r) => r.chatPlan?.evidence.length)?.chatPlan?.evidence ?? [];
  const cards = runs.flatMap((r) => r.cards.filter(isOpen));
  const evidence = [...new Set([...sources, ...cards.flatMap((c) => c.brief.filter((b) => /evidence|source|verified/i.test(b.label)).map((b) => b.text))])];
  const { pieces = [], handoffs = [], checks = [], asking = [], chats = [] } = work ?? {};
  const going = handoffs.filter(live);
  const over = handoffs.filter((h) => !live(h));
  const close = async (id: string, title: string, state: "done" | "dropped") => {
    try {
      await call("set_work_state", { id, state });
      toast(`${state === "done" ? "Done" : "Stopped"}: ${title}`, "ok", { label: "Undo", run: () => void call("set_work_state", { id, state: "open" }).catch(failed) });
    } catch (err) { failed(err); }
  };
  /** What Stop does to a piece, as `work_lines::stop_piece` does it: the routines it turns off and the checks it drops. */
  const stops = (p: ChatWork["pieces"][number]) => {
    const on = p.routines.filter((r) => r.enabled).map((r) => `“${r.label}”`);
    const due = checks.filter((c) => c.work === p.id).length;
    const also = [on.length ? `turns off ${on.length === 1 ? "its routine" : "its routines"} ${listNames(on)}` : "", due ? `drops ${plural(due, "check")} still to come` : ""].filter(Boolean);
    return `Closes it and tells ${who(p.owner)} to do no more on it${also.length ? `. It also ${also.join(" and ")}` : ""}.`;
  };
  const handed = (list: ChatWork["handoffs"]) => <ul className="work-rows">{list.map((h) => (
    <li key={h.runId}><button type="button" className="work-row" onClick={() => openRun(h.runId)}>
      <span className="work-row-t">{h.what}<small>{who(h.employeeId)}</small></span>
      <span className={`status ${STATE[h.state].tone}`}>{STATE[h.state].word}</span>
    </button></li>
  ))}</ul>;
  return <aside className="chat-plan" aria-label="Work">
    <div className="chat-plan-title"><h2>Work</h2>
      <button type="button" className="btn btn-icon btn-ghost btn-sm" aria-label="Close work" onClick={onClose}><Icon name="close" size={14} /></button>
    </div>
    {pieces.map((p) => <section key={p.id} className="work-piece" aria-label={p.title}>
      <h3>{p.title}</h3>
      <p className="work-note">{p.state === "done" ? "Done" : p.state === "dropped" ? "Stopped" : p.parkedUntil ? `Parked until ${whenInline(p.parkedUntil)}` : "Open"} · {who(p.owner)} owns it</p>
      {p.result ? <Markdown text={p.result} /> : null}
      {p.routines.length ? <ul className="work-rows">{p.routines.map((r) => <li key={r.id} className="work-row">
        <span className="work-row-t">{r.label}<small>Routine · {r.enabled ? r.when : "Off"}</small></span>
      </li>)}</ul> : null}
      {p.state === "open" ? <div className="work-acts">
        <button type="button" className="btn btn-sm" title="Closes it as done. What is set to run in it keeps running." onClick={() => void close(p.id, p.title, "done")}><Icon name="check" size={13} /> Mark done</button>
        <button type="button" className="btn btn-sm btn-ghost" title={stops(p)} onClick={() => void close(p.id, p.title, "dropped")}>Stop</button>
      </div> : null}
    </section>)}
    {asking.length > 0 && <section><h3>Waiting on you elsewhere</h3>
      {asking.map((run) => <AskingRun key={run.id} run={run} e={employees.find((e) => e.id === run.employeeId)} />)}
    </section>}
    {plan ? <section><h3>Plan</h3>
      <ol>{plan.steps.map((step, i) => <li key={i} aria-current={i === plan.completed ? "step" : undefined}>
        <span>{i < plan.completed ? <Icon name="check" size={13} /> : i + 1}</span>
        <div>{step}{i === plan.completed && <small>Next</small>}</div>
      </li>)}</ol>
    </section> : null}
    {handoffs.length > 0 && <section><h3>Handed on</h3>
      {going.length ? handed(going) : null}
      {over.length ? <details className="work-over" open={!going.length}><summary>{over.length} finished</summary>{handed(over)}</details> : null}
    </section>}
    {checks.length > 0 && <section><h3>Still to come</h3>
      <ul className="work-rows">{checks.map((c) => <li key={c.id} className="work-row">
        <span className="work-row-t">{c.what}<small>{c.wait ? "Waiting until" : "Check"} {whenInline(c.dueAt)} · {who(c.employeeId)}</small></span>
      </li>)}</ul>
    </section>}
    {evidence.length > 0 && <section><h3>Evidence</h3>
      {evidence.map((text, i) => <Markdown key={i} text={text} />)}
    </section>}
    {work && !hasWork(runs, work) && !handoffs.length ? <p>Nothing is planned or under way here yet. A plan {name} shares, what they hand on and what they wait for show here.</p> : null}
    <section><h3>Related chats</h3>
      {chats.length ? <ul className="work-rows">{chats.map((c) => <li key={c.runId} className="work-chat">
        <button type="button" className="work-row" onClick={() => openChat(c.employeeId, threadFocus(c.runId))}>
          <span className="work-row-t">{c.what}<small>{who(c.employeeId)}{c.settled ? " · settled" : ""}{c.linked ? "" : " · same work"}</small></span>
        </button>
        {c.linked ? <button type="button" className="btn btn-icon btn-ghost btn-sm" aria-label={`Unlink ${c.what}`} data-tip="Unlink" onClick={() => void call("link_chats", { runId: rootId, other: c.runId, linked: false }).catch(failed)}><Icon name="close" size={12} /></button> : null}
      </li>)}</ul> : null}
      <LinkButton rootId={rootId} linked={chats.filter((c) => c.linked).map((c) => c.runId)} />
    </section>
  </aside>;
}

/** A run outside the chat with cards about its work: they are answered here too. */
function AskingRun({ run, e }: { run: Run; e: EmployeeView | undefined }) {
  if (!e) return null;
  const cards = run.cards.flatMap((card, index) => (isOpen(card) ? [{ card, index }] : []));
  return <div className="work-asking">
    <p className="work-note">{firstName(e.name)}</p>
    <CardList runId={run.id} cards={cards} e={e} working={isLive(run)} onAnswer={(index, reply) => answerCard(run, index, reply, firstName(e.name)).then(() => {})} />
  </div>;
}

function LinkButton({ rootId, linked }: { rootId: string; linked: string[] }) {
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  return <>
    <button ref={anchor} type="button" className="btn btn-sm" aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen((o) => !o)}><Icon name="link" size={13} /> Link a chat</button>
    <Popover anchor={anchor} open={open} onClose={() => setOpen(false)} width={300} align="end">
      <LinkPicker rootId={rootId} linked={linked} onDone={() => setOpen(false)} />
    </Popover>
  </>;
}

/** Most chats the picker lists at once; typing finds the rest. */
const LISTED = 8;

/** Your chats, settled ones after the open ones, to link one to the chat `rootId`: each employee then reads what was last
 *  said in the other, and both are about the same work. */
export function LinkPicker({ rootId, linked, onDone }: { rootId: string; linked: string[]; onDone: () => void }) {
  const { snap } = useOrg();
  const { items, ctx } = useStatuses();
  const filed = useQuery(() => call("archived"), []);
  const [filter, setFilter] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => { requestAnimationFrame(() => input.current?.focus()); }, []);
  const employees = snap?.employees ?? [];
  const open = snap && items ? openChats(items, snap, ctx).map((c) => ({ id: c.thread.root.id, title: c.title, e: c.employee, settled: false })) : [];
  const settled = (filed.data?.threads ?? []).flatMap(rowThreads)
    .filter((t) => t.root.archivedAt && (startedByYou(t.root) || t.replies.some((r) => r.kind.type === "reply" && !r.omegaWrote)))
    .flatMap((t) => {
      const e = employees.find((x) => x.id === t.root.employeeId);
      return e ? [{ id: t.root.id, title: threadTitle(t.root, kindNames(t.root, employees, snap?.people ?? [])), e, settled: true }] : [];
    });
  const query = filter.trim().toLowerCase();
  const found = [...open, ...settled]
    .filter((c, i, all) => c.id !== rootId && !linked.includes(c.id) && all.findIndex((x) => x.id === c.id) === i)
    .filter((c) => !query || `${c.title} ${c.e.name}`.toLowerCase().includes(query));
  const link = (other: string, title: string) => {
    onDone();
    call("link_chats", { runId: rootId, other, linked: true }).then(() => toast(`Linked to “${title}”`, "ok"), failed);
  };
  return <div className="work-pick" role="dialog" aria-label="Link a chat" data-esc-stop>
    <input ref={input} className="input" placeholder="Find a chat on the same thing" aria-label="Find a chat" value={filter} onChange={(ev) => setFilter(ev.target.value)}
      onKeyDown={(ev) => { if (ev.key === "Enter" && found[0]) { ev.preventDefault(); link(found[0].id, found[0].title); } }} />
    <div className="menu">
      {found.slice(0, LISTED).map((c) => <button key={c.id} type="button" className="menu-item" onClick={() => link(c.id, c.title)}>
        <Avatar name={c.e.name} hue={c.e.hue} image={c.e.image} size={18} /><span className="grow trunc" title={c.title}>{c.title}</span>{c.settled ? <small className="muted">Settled</small> : null}
      </button>)}
      {!found.length ? <p className="work-note">No other chat matches.</p> : null}
    </div>
  </div>;
}
