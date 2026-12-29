import type { Run } from "../../api/types";
import { isOpen } from "../../lib/threads";
import { Icon } from "../Icon";
import { Markdown } from "../Markdown";

/** Keep earlier stages visible across replies and handoffs. */
export function ChatPlanPanel({ runs, name, onClose }: {
  runs: Run[]; name: string; onClose: () => void;
}) {
  const newest = [...runs].reverse();
  const plan = newest.find((r) => r.chatPlan?.steps.length)?.chatPlan;
  const sources = newest.find((r) => r.chatPlan?.evidence.length)?.chatPlan?.evidence ?? [];
  const cards = runs.flatMap((r) => r.cards.filter(isOpen));
  const evidence = [...new Set([...sources, ...cards.flatMap((c) => c.brief.filter((b) => /evidence|source|verified/i.test(b.label)).map((b) => b.text))])];
  return <aside className="chat-plan" aria-label="Work plan">
    <div className="chat-plan-title"><h2>Work plan</h2>
      <button type="button" className="btn btn-icon btn-ghost btn-sm" aria-label="Close work plan" onClick={onClose}><Icon name="close" size={14} /></button>
    </div>
    {plan ? <ol>{plan.steps.map((step, i) => <li key={i} aria-current={i === plan.completed ? "step" : undefined}>
      <span>{i < plan.completed ? <Icon name="check" size={13} /> : i + 1}</span>
      <div>{step}{i === plan.completed && <small>In progress</small>}</div>
    </li>)}</ol> : <p>{name} hasn’t shared a plan for this chat yet.</p>}
    {evidence.length > 0 && <section><h3>Evidence</h3>
      {evidence.map((text, i) => <Markdown key={i} text={text} />)}
    </section>}
  </aside>;
}
