import { useState } from "react";
import type { BusinessHours, CheckFrequency, IsoWeekday, NotificationSettings, NotifyMode, QuietHours, WatchSettings } from "../../api/types";
import { clockHM, plural } from "../../lib/format";
import { usePresence } from "../../lib/motion";
import { Switch } from "../../components/ui";
import { Row, Swap, dots, type Change } from "./rows";

const CHECK_FREQUENCIES: { value: CheckFrequency; label: string }[] = [
  { value: "eager", label: "Often" },
  { value: "normal", label: "Normal" },
  { value: "relaxed", label: "Less often" },
];

const WEEKDAYS: { day: IsoWeekday; label: string; name: string }[] = [
  { day: 1, label: "Mon", name: "Monday" },
  { day: 2, label: "Tue", name: "Tuesday" },
  { day: 3, label: "Wed", name: "Wednesday" },
  { day: 4, label: "Thu", name: "Thursday" },
  { day: 5, label: "Fri", name: "Friday" },
  { day: 6, label: "Sat", name: "Saturday" },
  { day: 7, label: "Sun", name: "Sunday" },
];

const HALF_HOURS = Array.from({ length: 49 }, (_, i) => i * 30);
const NUDGE_DAYS = [0, 1, 2, 3, 4, 5];
const GIVE_UP_DAYS = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

const minuteLabel = (minute: number) => clockHM(Math.floor(minute / 60) % 24, minute % 60);
const businessDays = (n: number) => plural(n, "business day");
const withCurrent = (options: number[], current: number) => (options.includes(current) ? options : [...options, current].sort((a, b) => a - b));

const NOTIFY_MODES: { value: NotifyMode; label: string; desc: string }[] = [
  { value: "all", label: "All", desc: "Each one as it comes." },
  { value: "batched", label: "Batched", desc: "Decisions an employee sends within 90 seconds of the first arrive as one notification." },
  { value: "off", label: "Off", desc: "None, except when a phone is paired. The Inbox and the dock badge still show what waits on you." },
];

/** Quiet hours when you first turn them on: overnight, 10 pm to 8 am. */
const QUIET_HOURS: QuietHours = { startMinute: 22 * 60, endMinute: 8 * 60 };

/** The Notifications group's line: the mode, then the quiet hours unless notifications are off. */
export function notifySummary(n: NotificationSettings): string {
  const mode = NOTIFY_MODES.find((m) => m.value === n.mode)?.label ?? n.mode;
  if (n.mode === "off") return mode;
  return dots(mode, n.quiet ? `quiet from ${minuteLabel(n.quiet.startMinute)} to ${minuteLabel(n.quiet.endMinute)}` : "at any hour");
}

/** Working days in short: "Mon to Fri", "Mon, Wed, Fri", "Mon to Thu, Sat", "every day". */
function daysWords(days: IsoWeekday[]): string {
  if (days.length === 7) return "every day";
  const label = (d: number) => WEEKDAYS[d - 1].label;
  const runs: [number, number][] = [];
  for (const d of [...days].sort((a, b) => a - b)) {
    const last = runs[runs.length - 1];
    if (last && d === last[1] + 1) last[1] = d;
    else runs.push([d, d]);
  }
  return runs.map(([a, b]) => (b - a >= 2 ? `${label(a)} to ${label(b)}` : a === b ? label(a) : `${label(a)}, ${label(b)}`)).join(", ");
}

/** The Replies from people group's line: business hours and days, then when the reminder goes. */
export function repliesSummary(w: WatchSettings): string {
  const h = w.hours;
  return dots(`${minuteLabel(h.startMinute)} to ${minuteLabel(h.endMinute)}, ${daysWords(h.days)}`, w.nudgeAfterDays > 0 ? `nudge after ${businessDays(w.nudgeAfterDays)}` : "no reminders");
}

/** Quiet hours: a switch, and from when to when while it is on. */
export function QuietHoursRow({ title, quiet, first, desc, onChange }: {
  /** The row's title, which its saves go by. */
  title: string;
  /** The hours as they show; null while off. */
  quiet: QuietHours | null;
  /** The hours it turns on with the first time. */
  first: QuietHours;
  /** What the hours do, given them in words ("9:00 pm to 7:00 am"), or null while off. */
  desc: (hours: string | null) => string;
  /** Saves new hours, or null for none. */
  onChange: (quiet: QuietHours | null) => void;
}) {
  const times = (current: number) => withCurrent(HALF_HOURS.slice(0, -1), current);
  // The times stay on screen while they fade out after quiet hours are turned off.
  const shown = usePresence(!!quiet, 140);
  const [kept, setKept] = useState<QuietHours>(quiet ?? first);
  if (quiet && (quiet.startMinute !== kept.startMinute || quiet.endMinute !== kept.endMinute)) setKept(quiet);
  const t = quiet ?? kept;
  return (
    <Row title={title} desc={<Swap on={quiet ? "on" : "off"}>{desc(quiet && `${minuteLabel(quiet.startMinute)} to ${minuteLabel(quiet.endMinute)}`)}</Swap>}>
      {shown ? (
        <span className={`set-times ${quiet ? "enter-fade" : "leave-fade"}`}>
          <select className="select set-select" aria-label={`Start of ${title.toLowerCase()}`} value={t.startMinute} disabled={!quiet} onChange={(e) => onChange({ ...t, startMinute: Number(e.target.value) })}>
            {times(t.startMinute).map((m) => <option key={m} value={m} disabled={m === t.endMinute}>{minuteLabel(m)}</option>)}
          </select>
          <span className="muted">to</span>
          <select className="select set-select" aria-label={`End of ${title.toLowerCase()}`} value={t.endMinute} disabled={!quiet} onChange={(e) => onChange({ ...t, endMinute: Number(e.target.value) })}>
            {times(t.endMinute).map((m) => <option key={m} value={m} disabled={m === t.startMinute}>{minuteLabel(m)}</option>)}
          </select>
        </span>
      ) : null}
      <Switch checked={!!quiet} onChange={(v) => onChange(v ? kept : null)} label={title} />
    </Row>
  );
}

/** Desktop notifications and quiet hours. */
export function NotificationRows({ n, change }: {
  /** The notification settings as they show. */
  n: NotificationSettings;
  /** Saves a change to the settings, row by row. */
  change: Change;
}) {
  const setN = (row: string, next: Partial<NotificationSettings>) => change(row, (x) => ({ ...x, notifications: { ...x.notifications, ...next } }));
  const mode = NOTIFY_MODES.find((m) => m.value === n.mode);
  return (
    <>
      <Row title="Desktop notifications" desc={<Swap on={n.mode}>{mode?.desc}</Swap>}>
        <div className="seg" role="group" aria-label="Desktop notifications">
          {NOTIFY_MODES.map((m) => (
            <button key={m.value} aria-pressed={n.mode === m.value} onClick={() => setN("Desktop notifications", { mode: m.value })}>{m.label}</button>
          ))}
        </div>
      </Row>
      <QuietHoursRow
        title="Quiet hours" quiet={n.quiet} first={QUIET_HOURS} onChange={(quiet) => setN("Quiet hours", { quiet })}
        desc={(hours) => (hours ? `No notifications from ${hours}. When they end, one notification says what came in.` : "Notifications can come at any hour.")}
      />
    </>
  );
}

/** When an employee asks someone on your org chart, OmegaStar watches for the reply and reminds them once: business
 *  hours, how often it checks, and when it nudges and gives up. */
export function RepliesRows({ w, change }: {
  /** The reply-watching settings as they show. */
  w: WatchSettings;
  /** Saves a change to the settings, row by row. */
  change: Change;
}) {
  const h = w.hours;
  const nudging = w.nudgeAfterDays > 0;
  const setWatch = (row: string, next: Partial<WatchSettings>) => change(row, (x) => ({ ...x, watch: { ...x.watch, ...next } }));
  const setHours = (next: Partial<BusinessHours>) => change("Business hours", (x) => ({ ...x, watch: { ...x.watch, hours: { ...x.watch.hours, ...next } } }));
  const toggleDay = (day: IsoWeekday) =>
    setHours({ days: h.days.includes(day) ? h.days.filter((d) => d !== day) : [...h.days, day].sort((a, b) => a - b) });

  return (
    <>
      <Row title="Business hours" desc="Reminders and give-ups count only these hours. Teams chats are still checked outside them, less often.">
        <div className="set-hours">
          <span className="set-times">
            <select className="select set-select" aria-label="Start of the working day" value={h.startMinute} onChange={(e) => setHours({ startMinute: Number(e.target.value) })}>
              {withCurrent(HALF_HOURS.slice(0, -1), h.startMinute).map((m) => <option key={m} value={m} disabled={m >= h.endMinute}>{minuteLabel(m)}</option>)}
            </select>
            <span className="muted">to</span>
            <select className="select set-select" aria-label="End of the working day" value={h.endMinute} onChange={(e) => setHours({ endMinute: Number(e.target.value) })}>
              {withCurrent(HALF_HOURS.slice(1), h.endMinute).map((m) => <option key={m} value={m} disabled={m <= h.startMinute}>{minuteLabel(m)}</option>)}
            </select>
          </span>
          <div className="set-days" role="group" aria-label="Working days">
            {WEEKDAYS.map((d) => {
              const on = h.days.includes(d.day);
              const last = on && h.days.length === 1;
              return (
                <button key={d.day} type="button" aria-pressed={on} aria-label={d.name} aria-disabled={last || undefined} onClick={() => { if (!last) toggleDay(d.day); }}>
                  {d.label}
                </button>
              );
            })}
          </div>
        </div>
      </Row>
      <Row title="Check for replies" desc="How often OmegaStar looks. Checks start often and slow down as an ask gets older.">
        <div className="seg" role="group" aria-label="Check frequency">
          {CHECK_FREQUENCIES.map((f) => (
            <button key={f.value} aria-pressed={w.frequency === f.value} onClick={() => setWatch("Check for replies", { frequency: f.value })}>{f.label}</button>
          ))}
        </div>
      </Row>
      <Row title="Nudge after" desc={<Swap on={String(nudging)}>{nudging ? "With no reply, the employee sends one short reminder: at the due date, or after this long if there isn't one." : "Nobody gets a reminder."}</Swap>}>
        <select className="select set-select" aria-label="Nudge after" value={w.nudgeAfterDays} onChange={(e) => setWatch("Nudge after", { nudgeAfterDays: Number(e.target.value) })}>
          {withCurrent(NUDGE_DAYS, w.nudgeAfterDays).map((d) => <option key={d} value={d} disabled={d > 0 && d >= w.giveUpAfterDays}>{d === 0 ? "Never" : businessDays(d)}</option>)}
        </select>
      </Row>
      <Row title="Give up after" desc="Then the employee goes on without the answer, or asks someone else. Counted from the due date if that's later.">
        <select className="select set-select" aria-label="Give up after" value={w.giveUpAfterDays} onChange={(e) => setWatch("Give up after", { giveUpAfterDays: Number(e.target.value) })}>
          {withCurrent(GIVE_UP_DAYS, w.giveUpAfterDays).map((d) => <option key={d} value={d} disabled={nudging && d <= w.nudgeAfterDays}>{businessDays(d)}</option>)}
        </select>
      </Row>
    </>
  );
}
