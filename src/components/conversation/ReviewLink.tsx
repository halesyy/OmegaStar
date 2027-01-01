import type { Run } from "../../api/types";
import { inInbox, inLater } from "../../lib/decisions";
import { openInbox } from "../../lib/router";
import { Icon } from "../Icon";
import { useStatuses } from "./useStatuses";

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
