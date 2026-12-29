import { useEffect, useState } from "react";
import { call, errorMessage } from "../../api/client";
import type { Run } from "../../api/types";
import { refreshConversations } from "../../lib/hooks";
import { entryFor, inInbox, inLater } from "../../lib/decisions";
import { openInbox } from "../../lib/router";
import { isLive, isOpen } from "../../lib/threads";
import { toast } from "../../lib/toasts";
import { Icon } from "../Icon";
import { Markdown } from "../Markdown";
import { useStatuses } from "./useStatuses";

/** A reference in the conversation, with no authority to answer or change a decision. */
export function ChatDecision({ run, name }: { run: Run; name: string }) {
  const { items, error } = useStatuses();
  const [resuming, setResuming] = useState(false);
  const active = inInbox(items ?? []);
  const later = inLater(items ?? []);
  const decision = entryFor(active, run, false);
  const deferred = entryFor(later, run, false);
  const actions = run.cards.filter(isOpen);
  const paused = actions.some((c) => c.discussing);

  // Wait for the authoritative grouped ID before navigating. Another thread may lead this decision.
  useEffect(() => {
    if (!resuming) return;
    if (!paused && decision) openInbox("inbox", decision);
    else if (!paused && deferred) openInbox("snoozed", deferred);
    else if (error) { toast(error, "err"); setResuming(false); }
  }, [resuming, paused, decision, deferred, error]);

  const resume = async () => {
    try {
      setResuming(true);
      await call("set_discussion", { runId: run.id, discussing: false });
      refreshConversations();
    } catch (err) {
      setResuming(false);
      toast(errorMessage(err), "err");
    }
  };
  return <>
    {actions.length > 0 && <section className="chat-decision">
      <div className="chat-decision-head"><Icon name="inbox" size={15} />
        <strong>{paused ? "Decision paused" : isLive(run) ? "Preparing decision" : deferred ? "In Later" : "Ready for review"}</strong>
      </div>
      {actions.map((c, i) => <div key={i}>
        <div>{c.message}</div>
        {paused && c.why ? <p>{c.why}</p> : null}
        {paused && c.brief.length ? <details><summary>Decision context</summary>
          {c.brief.map((row, j) => <div key={j}><b>{row.label}</b><Markdown text={row.text} /></div>)}
        </details> : null}
      </div>)}
      {paused ? <button type="button" className="btn btn-sm" disabled={resuming} onClick={() => void resume()}>Resume review</button>
        : decision || deferred ? <button type="button" className="btn btn-sm" onClick={() => openInbox(decision ? "inbox" : "snoozed", decision || deferred)}>
          {decision ? "Review in Inbox" : "Open in Later"}<Icon name="arrowRight" size={13} /></button>
        : null}
    </section>}
    {run.cards.map((c, index) => {
      if (c.answer || c.ask.type !== "news") return null;
      const entry = active.find((d) => d.type === "card" && d.cards.some((x) => x.run.id === run.id && x.index === index));
      const id = entry?.id ?? entryFor(active, run, true);
      return <div className="chat-record" key={index}><Icon name="inbox" size={14} />
        <span>{name} · {c.message}</span>{id && <button className="btn btn-sm" onClick={() => openInbox("inbox", id)}>View update</button>}
      </div>;
    })}
  </>;
}

/** Permission changes and skill reviews use their own approval surfaces in the Inbox. */
export function ReviewLink({ run, type }: { run: Run; type: "blocked" | "proposal" }) {
  const { items } = useStatuses();
  const id = `${run.id}:${type}`;
  const view = inInbox(items ?? []).some((d) => d.id === id) ? "inbox"
    : inLater(items ?? []).some((d) => d.id === id) ? "snoozed" : null;
  if (!view) return null;
  return <div className="chat-record">
    <Icon name="inbox" size={14} />
    {type === "blocked" ? "Permission needed" : "Proposed skill changes"}
    <button className="btn btn-sm" onClick={() => openInbox(view, id)}>{view === "inbox" ? "Review in Inbox" : "Open in Later"}</button>
  </div>;
}
