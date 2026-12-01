import { useMemo } from "react";
import { call } from "../api/client";
import { changeWords } from "../lib/format";
import { useOrg, useQuery } from "../lib/hooks";
import { teamWeek, TREND_WEEKS } from "../lib/teamStats";
import { useShell } from "../Shell";
import { Icon } from "../components/Icon";
import { Avatar, ErrorNote, PageColumn, Skeleton } from "../components/ui";
import { EmptyPage } from "./ActivityParts";
import "./Analytics.css";

/** Keeps a number on one line with its unit. */
const NBSP = "\u00a0";
/** How long an answer took, rounded up: "a minute", "8 min", "2 h 21 min", "3 days". */
function waitWords(ms: number): string {
  const m = Math.ceil(ms / 60_000);
  if (m <= 1) return "a minute";
  if (m < 60) return `${m}${NBSP}min`;
  if (m < 1440) return m % 60 ? `${Math.floor(m / 60)}${NBSP}h ${m % 60}${NBSP}min` : `${m / 60}${NBSP}h`;
  const d = Math.ceil(m / 1440);
  return `${d}${NBSP}${d === 1 ? "day" : "days"}`;
}
/** A token count, short: "840", "12k", "3.4M". */
const tokenWords = (n: number) =>
  n >= 1e6 ? `${(n / 1e6).toLocaleString(undefined, { maximumFractionDigits: 1 })}M` : n >= 1e3 ? `${Math.round(n / 1e3)}k` : String(n);
/** A share as a whole percent, never 0% for any use at all. */
const percent = (share: number) => `${share > 0 ? Math.max(1, Math.round(share * 100)) : 0}%`;

/**
 * The Analytics page, in the sidebar under the Org chart: one row per person with the number they answer for and its
 * last six weeks, their share of the team's usage this week, and how often they asked you, then the whole team. It only
 * shows, it changes nothing.
 */
export function AnalyticsScreen() {
  const q = useQuery(() => call("team_stats"), [], ["org:changed"]);
  const { snap } = useOrg();
  const shell = useShell();
  const week = useMemo(() => (q.data ? teamWeek(q.data) : null), [q.data]);
  const employees = snap?.employees ?? [];
  // As the sidebar lists the team; anyone it does not list goes last.
  const place = (id: string) => { const i = employees.findIndex((e) => e.id === id); return i < 0 ? employees.length : i; };
  const people = week ? [...week.people].sort((a, b) => place(a.employeeId) - place(b.employeeId)) : [];

  return (
    <PageColumn title="Analytics" className="an">
      {q.error ? <ErrorNote title="Couldn't count the team" text={q.error} onRetry={q.reload} /> : null}
      {!week && !q.error ? <Skeleton h={220} r={8} /> : null}
      {week && !people.length ? (
        <EmptyPage
          title="Nobody works here yet"
          text="Once you hire someone, the number they answer for shows up here, with their share of your usage and how often they ask you."
          action={<button className="btn btn-primary" onClick={(ev) => shell.hire(null, ev.currentTarget)}><Icon name="plus" size={14} strokeWidth={1.8} /> Hire an employee</button>}
        />
      ) : null}
      {week && people.length ? (
        <div className="an-rows">
          <div className="an-row an-head" aria-hidden="true">
            <span>The number they answer for</span><span className="an-r">This week</span><span>Last {TREND_WEEKS} weeks</span><span>Share of usage</span><span>Asked you</span>
          </div>
          {people.map((p) => {
            const e = employees.find((x) => x.id === p.employeeId);
            const metric = p.number?.metric || "No weekly number yet";
            return (
              <div className="an-row" key={p.employeeId}>
                <span className="an-who">
                  {e ? <Avatar name={e.name} hue={e.hue} image={e.image} size={32} /> : <span />}
                  <span className="an-who-text">
                    <span className="an-name" title={p.name}>{p.name}</span>
                    <span className="an-metric" title={metric}>{metric}</span>
                  </span>
                </span>
                <span className="an-now">
                  <span className="an-value num" title={p.number?.value}>{p.number?.value || "–"}</span>
                  {p.number ? <span className="an-sub">{changeWords(p.number.change)}</span> : null}
                </span>
                {p.number ? <Trend values={p.trend} /> : <span />}
                <span className="an-share">
                  <span className="an-track">{p.share ? <i style={{ width: `${p.share * 100}%` }} /> : null}</span>
                  <span className="an-pct num">{p.share === null ? "–" : percent(p.share)}</span>
                </span>
                <span className="an-asks num"><span>{p.asks.toLocaleString()}</span>{p.waiting ? <span className="an-wait">{p.waiting.toLocaleString()} waiting</span> : null}</span>
              </div>
            );
          })}
          <div className="an-row an-total">
            <span className="an-total-name">Whole team</span>
            <span />
            <span />
            <span className="an-tokens" title={`${week.tokens.toLocaleString()} tokens`}>{week.tokens ? `${tokenWords(week.tokens)} tokens` : "No tokens this week"}</span>
            <span className="an-team-asks">
              <span className="an-asks num"><span>{week.asks.toLocaleString()}</span>{week.waiting ? <span className="an-wait">{week.waiting.toLocaleString()} waiting</span> : null}</span>
              {week.medianWaitMs !== null ? <span className="an-sub">{week.asks === 1 ? "answered" : "half answered"} in {waitWords(week.medianWaitMs)}</span> : null}
            </span>
          </div>
        </div>
      ) : null}
    </PageColumn>
  );
}

/** The trend's size, and the room kept round its edges so the dots are never clipped. */
const TW = 104, TH = 30, PAD = 5;

/**
 * A person's number over the last six weeks as a line through the weeks it was reported, oldest on the left, each week a
 * hollow dot and the latest report a filled one. Nothing is drawn when no week holds a number.
 */
function Trend({ values }: { values: (number | null)[] }) {
  const have = values.filter((v): v is number => v !== null);
  if (!have.length) return <span />;
  const lo = Math.min(...have), hi = Math.max(...have), step = (TW - PAD * 2) / (values.length - 1);
  const y = (v: number) => (hi === lo ? TH / 2 : PAD + (1 - (v - lo) / (hi - lo)) * (TH - PAD * 2));
  const pts = values.flatMap((v, i) => (v === null ? [] : [{ x: PAD + i * step, y: y(v) }]));
  const label = `Last ${values.length} weeks, oldest first: ${values.map((v) => (v === null ? "none" : v.toLocaleString())).join(", ")}`;
  return (
    <svg className="an-trend" width={TW} height={TH} viewBox={`0 0 ${TW} ${TH}`} role="img" aria-label={label}>
      <polyline className="an-trend-line" points={pts.map((p) => `${p.x},${p.y}`).join(" ")} />
      {pts.map((p, i) => (i === pts.length - 1 ? <circle key={i} className="an-trend-now" cx={p.x} cy={p.y} r={3.5} /> : <circle key={i} className="an-trend-dot" cx={p.x} cy={p.y} r={2} />))}
    </svg>
  );
}
