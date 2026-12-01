import type { TeamStats } from "../api/types";

/** How many weeks a person's trend covers, the current one last. */
export const TREND_WEEKS = 6;

/** Someone on the team now, over the last seven days: the number they answer for and its weekly trend, their share of
 *  the team's tokens, and what they asked you. */
export type TeamRow = {
  employeeId: string;
  name: string;
  /** Their newest weekly number; null when they have never reported one. */
  number: { metric: string; value: string; change: string } | null;
  /** One value per Monday-start week, oldest first, ending with this week: the week's last report as a number. Null
   *  where nothing was reported, the value holds no number, or it was a different number from the newest one. */
  trend: (number | null)[];
  /** Their tokens over the team's, 0 to 1; null when the team used none. */
  share: number | null;
  /** Cards that asked you something this week. */
  asks: number;
  /** Their cards still waiting on your answer, however old. */
  waiting: number;
};

/** The Analytics page: one row per person here now, and the whole team's week as the sum of them. */
export type TeamWeek = {
  people: TeamRow[];
  /** Tokens the team used this week. */
  tokens: number;
  /** Cards that asked you something this week. */
  asks: number;
  /** Cards still waiting on your answer, however old. */
  waiting: number;
  /** Half this week's asks got an answer within this. Null when fewer than half have one: an open ask counts as not yet,
   *  and one a newer card replaced or the employee withdrew is left out, since nobody waited on you for it. */
  medianWaitMs: number | null;
};

const pad = (n: number) => String(n).padStart(2, "0");
/** A local date as `YYYY-MM-DD`, as the Office groups days. */
export const dayKey = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

/** The first number in a reported value, as a number: "1,240" is 1240, "−5" is -5, "62%" is 62; null when it has none. */
export function valueNumber(value: string): number | null {
  const m = value.replace(/−/g, "-").match(/-?\d[\d,]*(\.\d+)?/);
  return m ? Number(m[0].replace(/,/g, "")) : null;
}

/** The team's week from the Office's all-time rows. This week is the last seven local days, today included. */
export function teamWeek(stats: TeamStats, now = new Date()): TeamWeek {
  const day = (back: number) => new Date(now.getFullYear(), now.getMonth(), now.getDate() - back);
  const weekFrom = day(6).getTime();
  const days = new Set(Array.from({ length: 7 }, (_, i) => dayKey(day(i))));
  const monday = day((now.getDay() + 6) % 7);
  const trendStarts = Array.from({ length: TREND_WEEKS }, (_, i) => new Date(monday.getFullYear(), monday.getMonth(), monday.getDate() - 7 * (TREND_WEEKS - 1 - i)).getTime());
  const trendWeek = (t: number) => trendStarts.filter((s) => t >= s).length - 1;

  const used = new Map<string, number>();
  for (const t of stats.tokens) if (days.has(t.day)) used.set(t.employeeId, (used.get(t.employeeId) ?? 0) + t.tokens);

  const here = stats.staff.filter((s) => !s.departedAt);
  const tokens = here.reduce((n, s) => n + (used.get(s.employeeId) ?? 0), 0);
  const waits: number[] = [];
  const people = here.map((s): TeamRow => {
    let asks = 0, waiting = 0;
    for (const a of stats.asks) {
      if (a.employeeId !== s.employeeId) continue;
      if (a.open) waiting++;
      const at = Date.parse(a.at);
      if (at < weekFrom) continue;
      asks++;
      if (a.answeredAt) waits.push(Math.max(0, Date.parse(a.answeredAt) - at));
      else if (a.open) waits.push(Infinity);
    }
    const reports = stats.numbers.filter((n) => n.employeeId === s.employeeId);
    const newest = reports.length ? reports[reports.length - 1] : null;
    // A changed number starts its line afresh: only reports since the last one of another number count.
    let from = reports.length;
    while (from > 0 && reports[from - 1].metric === newest?.metric) from--;
    const current = reports.slice(from);
    const trend: (number | null)[] = Array(TREND_WEEKS).fill(null);
    for (const n of current) {
      const w = trendWeek(Date.parse(n.at));
      if (w >= 0) trend[w] = valueNumber(n.value);
    }
    return {
      employeeId: s.employeeId,
      name: s.name,
      number: newest ? { metric: newest.metric, value: newest.value, change: newest.change } : null,
      trend,
      share: tokens ? (used.get(s.employeeId) ?? 0) / tokens : null,
      asks,
      waiting,
    };
  });
  const median = waits.sort((x, y) => x - y)[Math.ceil(waits.length / 2) - 1];
  return {
    people,
    tokens,
    asks: people.reduce((n, p) => n + p.asks, 0),
    waiting: people.reduce((n, p) => n + p.waiting, 0),
    medianWaitMs: median !== undefined && Number.isFinite(median) ? median : null,
  };
}
