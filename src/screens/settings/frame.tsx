import { useId, type ReactNode } from "react";
import { Icon } from "../../components/Icon";
import { Skeleton } from "../../components/ui";

/** One group on the summary page: a line with its title, what it is set to and a chevron, which opens its rows in
 *  place below. While open the summary steps aside (keeping its place) and the chevron turns down. */
export function SummaryGroup({ title, summary, warn, open, onToggle, foot, children }: {
  /** The group's name. */
  title: string;
  /** What the group is set to, in one line. */
  summary: string;
  /** Shows the summary as needing you. */
  warn?: boolean;
  /** Whether its rows show. */
  open: boolean;
  /** Opens or closes it. */
  onToggle: () => void;
  /** A note under its rows. */
  foot?: ReactNode;
  /** Its rows. */
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section className="set-group" data-open={open || undefined} aria-labelledby={`${id}t`}>
      <button type="button" className="set-group-head" aria-expanded={open} aria-controls={`${id}b`} onClick={onToggle}>
        <span id={`${id}t`} className="set-group-title">{title}</span>
        <span className={warn ? "set-group-sum set-err" : "set-group-sum"}>{summary}</span>
        <Icon name="chevronRight" size={16} />
      </button>
      <div id={`${id}b`} className="collapse" data-open={open} inert={!open}>
        <div>
          <div className="set-group-body">
            <div className="set-list">{children}</div>
            {foot}
          </div>
        </div>
      </div>
    </section>
  );
}

/** What loading stands in for: each group's line, its title and summary at about their own widths. */
const LOADING: [number, number][] = [[86, 236], [58, 372], [92, 236], [128, 300], [116, 320], [44, 170]];

/** Loading: the group lines at their own height, held still. */
export function SettingsLoading() {
  return (
    <div className="set-page set-loading" aria-busy="true" aria-label="Loading settings">
      <div className="set-main">
        <div className="set-groups">
          {LOADING.map(([t, s], i) => (
            <div key={i} className="set-group">
              <div className="set-group-head">
                <Skeleton h={11} w={t} />
                <Skeleton h={9} w={s} />
              </div>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
