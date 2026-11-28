import { useState } from "react";
import { call } from "../../api/client";
import type { Run } from "../../api/types";
import { listNames, recordedName } from "../../lib/format";
import { useQuery } from "../../lib/hooks";
import { isLive } from "../../lib/threads";
import { Diff } from "../Diff";
import { Icon } from "../Icon";
import { ErrorNote, Skeleton } from "../ui";
import "./Chat.css";

/** The skills a finished run changed, each once, in the order it changed them. The employee's notes, the company page
 *  and what they own are recorded like skills but are not skills they learned, so they are left out. */
const changedSkills = (run: Run): string[] =>
  isLive(run) ? [] : [...new Set(run.skillChanges.map((c) => c.skill))].filter((s) => recordedName(s) === s);

/**
 * A quiet line under a reply naming the skills its run changed ("What I changed refunds"), so you see what became of
 * what you told them. Opening it shows each change's diff, fetched then from the skills' history. Nothing at all when
 * the run changed no skill.
 */
export function WhatIChanged({ run }: { run: Run }) {
  const [open, setOpen] = useState(false);
  const skills = changedSkills(run);
  if (!skills.length) return null;
  return (
    <details className="wic" onToggle={(ev) => setOpen(ev.currentTarget.open)}>
      <summary>
        <span className="wic-mark" aria-hidden><Icon name="teach" size={14} /></span>
        <span className="wic-label">What I changed</span>
        <span className="wic-names">{listNames(skills)}</span>
        <Icon name="chevronDown" size={13} className="wic-chev" />
      </summary>
      {open ? <Changes run={run} skills={skills} /> : null}
    </details>
  );
}

/** The diffs of `run`'s changes to `skills`, each named by its skill and file when there is more than one of either,
 *  and the skills whose change was not kept with this run. */
function Changes({ run, skills }: { run: Run; skills: string[] }) {
  const q = useQuery(() => call("skill_history", { employeeId: run.employeeId }), [run.employeeId]);
  const revs = (q.data ?? []).filter((r) => r.runId === run.id && skills.includes(r.skill));
  const unkept = skills.filter((s) => !revs.some((r) => r.skill === s));
  return (
    <div className="wic-body">
      {q.error ? <ErrorNote text={q.error} onRetry={q.reload} />
        : q.data === undefined ? <Skeleton h={96} r={6} />
        : (
          <>
            {revs.map((r) => (
              <div key={r.id} className="wic-file">
                {revs.length > 1 || skills.length > 1 ? <span className="wic-path mono">{r.skill}/{r.file}</span> : null}
                <Diff before={r.before} after={r.after} />
              </div>
            ))}
            {unkept.length ? <p className="wic-gone">{unkept.length > 1 ? `The changes to ${listNames(unkept)} weren't kept, so they can't be shown.` : `The change to ${unkept[0]} wasn't kept, so it can't be shown.`}</p> : null}
          </>
        )}
    </div>
  );
}
