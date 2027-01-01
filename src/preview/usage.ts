import type { Commands, Employee, RoutineLine, Run, TeamStats } from "../api/types";
import { dayKey } from "../lib/teamStats";
import { broken } from "../lib/threads";
import { iso, type World } from "./office";

const DAY = 86_400_000;

const cost = (runs: Run[]) => Math.round(runs.reduce((sum, r) => sum + (r.costUsd ?? 0), 0) * 100) / 100;
const failed = (r: Run) => r.state === "failed" || r.state === "lost";

/** Use the same seven local midnights as the desktop, including weeks with a daylight saving change. */
export function usageWeek(w: World, starts: string[]): Commands["usage_week"]["ret"] {
  const handoffs = new Map<string, number>();
  const current = new Set(w.employees.map((e) => e.id));
  const costs = starts.map(() => 0);
  const midnights = starts.map(Date.parse);
  const week = w.runs.filter((r) => r.endedAt && Date.parse(r.createdAt) >= midnights[6]);
  for (const { kind } of w.runs) {
    if (kind.type === "delegated" || kind.type === "asked") {
      handoffs.set(kind.parentRunId, (handoffs.get(kind.parentRunId) ?? 0) + 1);
    }
  }
  for (const r of week) {
    if (!current.has(r.employeeId)) continue;
    const at = Date.parse(r.createdAt);
    const i = midnights.findIndex((since) => at >= since);
    costs[i] += r.costUsd ?? 0;
  }

  const employees = (since: number) => w.employees.flatMap((e) => {
    const runs = week.filter((r) => r.employeeId === e.id && Date.parse(r.createdAt) >= since);
    return runs.length ? [{
      employeeId: e.id, runs: runs.length, costUsd: cost(runs), failed: runs.filter(failed).length,
      decisions: runs.reduce((sum, r) => sum + r.cards.length, 0),
      handoffs: runs.reduce((sum, r) => sum + (handoffs.get(r.id) ?? 0), 0),
    }] : [];
  });

  const routines = w.schedules.flatMap((s) => {
    if (s.review || s.office) return [];
    const runs = week.filter((r) => r.kind.type === "scheduled" && r.kind.scheduleId === s.id);
    if (!runs.length) return [];
    const useful = runs.filter((r) => r.cards.length || r.denials.length || r.skillChanges.length || failed(r) || handoffs.has(r.id)).length;
    return [{
      scheduleId: s.id, employeeId: s.employeeId, label: s.label, quiet: s.quiet, runs: runs.length,
      reached: s.quiet ? useful : runs.length, skillChanged: runs.filter((r) => r.skillChanges.length).length,
      failed: runs.filter(failed).length, useful, costUsd: cost(runs),
    }];
  });
  return { today: employees(midnights[0]), week: { employees: employees(midnights[6]), routines }, costs };
}

/** Include historical counts for routines that predate the preview's stored runs. */
export function routineLines(w: World, employeeId?: string): RoutineLine[] {
  return w.schedules.filter((s) => !s.office && (!employeeId || s.employeeId === employeeId)).flatMap((s) => {
    const e = w.employees.find((x) => x.id === s.employeeId);
    if (!e) return [];
    const runs = w.runs.filter((r) => r.endedAt && r.kind.type === "scheduled" && r.kind.scheduleId === s.id).sort((a, b) => b.createdAt.localeCompare(a.createdAt));
    // The rules the app counts by: a failure the usage limit caused is none, a decision is choices or a list, and a
    // run reaches you as the Inbox decides it for where the employee sits.
    const checksFirst = e.clearance === "autonomous" && !!s.condition?.trim();
    const asks = (r: Run) => r.cards.some((c) => c.ask.type === "choices" || c.ask.type === "items");
    const reaches = (r: Run) => {
      const quietOk = r.kind.type === "scheduled" && r.kind.quiet && r.state === "succeeded";
      return r.needsYou.length > 0 || r.denials.length > 0 || r.steered || (!quietOk && (!e.managerId || !!s.review));
    };
    const asked = runs.filter(asks).length;
    const manager = s.setByManager ? w.employees.find((x) => x.id === e.managerId) : undefined;
    return [{
      scheduleId: s.id, employeeId: s.employeeId, label: s.label, quiet: s.quiet, enabled: s.enabled, review: !!s.review,
      createdAt: e.hiredAt, checksFirst,
      runs: runs.length, reachedYou: runs.filter(reaches).length,
      handedOn: runs.filter((r) => w.runs.some((x) => x.kind.type === "delegated" && x.kind.parentRunId === r.id)).length,
      failed: runs.filter(broken).length, lastFailed: !!runs[0] && broken(runs[0]), asked,
      ...(runs.length >= 2 && asked === runs.length ? { approvedInARow: 0 } : {}),
      costUsd: cost(runs),
      ...(manager ? { setBy: manager.name } : {}),
      ...(checksFirst && s.conditionLog ? { conditionLog: s.conditionLog } : {}),
      // A record kept from before says every count it had: what it leaves out never happened.
      ...(w.routineSince?.[s.id] ? { reachedYou: 0, handedOn: 0, failed: 0, lastFailed: false, asked: 0, approvedInARow: undefined, ...w.routineSince[s.id] } : {}),
    }];
  });
}

/** Week-to-week moves before each person's latest one, oldest first, in steps of their number's own size. */
const WEEKLY_MOVES = [1, -2, 1, 2, -1, 1, 2];
/** How big one step is for each sample employee's number. */
const STEP: Record<string, number> = { juniper: 1, otto: 0.01, rafi: 1, mae: 2, theo: 12 };
/** Who changed their number three weeks ago, and what they counted before. */
const BEFORE: Record<string, { metric: string; value: number; step: number }> = { mae: { metric: "Tickets closed", value: 58, step: 4 } };
/** Who has not reported a number here yet: the newest hire. */
const NO_NUMBER = "ines";

/** When the latest review reported: this Monday at 7:40 am, as reviews run, once that has passed; else at `at`. */
function thisWeeksReview(at: number): number {
  const now = new Date(), monday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - ((now.getDay() + 6) % 7), 7, 40).getTime();
  return monday <= now.getTime() ? monday : at;
}

/**
 * Every weekly number the sample office reported, oldest first: each person's latest review, and before it one report a
 * week (as far back as they were hired a week) that walks back from it. One person's number changed three weeks ago,
 * so their older weeks count something else, and the newest hire has none yet.
 */
function weeklyNumbers(runs: Run[], employees: Employee[]): TeamStats["numbers"] {
  const out: TeamStats["numbers"] = [];
  const show = (template: string, n: number, step: number) =>
    template.replace(/-?\d[\d,]*(\.\d+)?/, n.toLocaleString("en-US", { maximumFractionDigits: step < 1 ? 2 : 0, useGrouping: false }));
  const signed = (d: number, step: number) => `${d < 0 ? "-" : "+"}${Math.abs(d).toLocaleString("en-US", { maximumFractionDigits: step < 1 ? 2 : 0 })}`;
  for (const e of employees) {
    const review = runs.find((r) => r.employeeId === e.id && r.score);
    if (!review?.score || e.id === NO_NUMBER) continue;
    const { metric, value, change } = review.score;
    const step = STEP[e.id] ?? 1, latest = thisWeeksReview(Date.parse(review.createdAt)), hired = Date.parse(e.hiredAt);
    const weeks = Math.min(WEEKLY_MOVES.length, Math.floor((latest - hired) / (7 * DAY)) - 1);
    const before = BEFORE[e.id];
    let v = Number(value.match(/-?\d[\d.]*/)?.[0] ?? 0), d = Number(change) || 0;
    const back: TeamStats["numbers"] = [{ employeeId: e.id, at: iso(latest), metric, value, change }];
    for (let i = 1; i <= weeks; i++) {
      const at = iso(latest - i * 7 * DAY);
      if (before && i >= 3) {
        const old = before.value + before.step * WEEKLY_MOVES[i % WEEKLY_MOVES.length];
        back.push({ employeeId: e.id, at, metric: before.metric, value: String(old), change: i === weeks ? "first count" : "" });
        continue;
      }
      v = Math.round((v - d) * 100) / 100;
      d = WEEKLY_MOVES[WEEKLY_MOVES.length - i] * step;
      back.push({ employeeId: e.id, at, metric, value: show(value, v, step), change: i === weeks || (before && i === 2) ? "first count" : signed(d, step) });
    }
    out.push(...back.reverse());
  }
  return out.sort((a, b) => a.at.localeCompare(b.at));
}

/** Deterministic history for the Usage page, including two requests still waiting for an answer. */
export function teamStats(w: World, includeNumbers = true): TeamStats {
  const now = Date.now(), today = new Date();
  const asks: TeamStats["asks"] = [];
  const tokens: TeamStats["tokens"] = [];
  // Tokens were kept for the last three weeks only, as from a build that began keeping them.
  const keptFrom = today.getTime() - 21 * DAY;
  let k = 0;
  w.employees.forEach((e, ei) => {
    const hired = new Date(e.hiredAt);
    for (let d = new Date(hired.getFullYear(), hired.getMonth(), hired.getDate()), i = 0; d <= today; d.setDate(d.getDate() + 1), i++) {
      const wobble = ((ei * 7 + i * 13) % 5) - 2;
      const weekend = d.getDay() === 0 || d.getDay() === 6;
      const runs = Math.max(0, Math.round((weekend ? 1 : 4) + i / 12 + wobble));
      if (!runs) continue;
      if (d.getTime() >= keptFrom) tokens.push({ day: dayKey(d), employeeId: e.id, tokens: runs * (40_000 + ((ei * 31 + i * 7) % 9) * 15_000) * (ei === 1 ? 6 : 1) });
      for (let c = Math.round(runs / (2 + i / 10)); c > 0; c--, k++) {
        const at = d.getTime() + (8 + ((ei * 5 + c * 3) % 11)) * 3_600_000 + ((k * 17) % 60) * 60_000;
        const wait = k % 23 === 0 ? (26 + (k % 20)) * 3_600_000 : k % 11 === 0 ? 141 * 60_000 : (2 + ((k * 7) % 18)) * 60_000;
        if (at + wait > now) continue;
        const replaced = k % 19 === 0;
        asks.push({ employeeId: e.id, at: iso(at), answeredAt: replaced ? null : iso(at + wait), open: false });
      }
    }
  });
  for (const [id, ago] of [["mae", 40], ["theo", 190]] as const) asks.push({ employeeId: id, at: iso(now - ago * 60_000), answeredAt: null, open: true });
  return {
    staff: w.employees.map((e) => ({ employeeId: e.id, name: e.name, departedAt: null })),
    asks: asks.sort((a, b) => a.at.localeCompare(b.at)),
    numbers: includeNumbers ? weeklyNumbers(w.runs, w.employees) : [],
    tokens: tokens.sort((a, b) => a.day.localeCompare(b.day)),
  };
}
