//! Cron evaluation. Pure: the clock and the time zone are parameters.

use crate::model::{CronPreview, Ts};
use chrono::{TimeZone, Utc};
use croner::Cron;
use std::str::FromStr;

pub fn parse(cron: &str) -> Result<Cron, String> {
    Cron::from_str(cron.trim()).map_err(|e| e.to_string())
}

/// The slot a schedule fires at `now`, given the last slot it fired (or was created) at: `None` when nothing
/// is new since. Slots missed while the app was closed or asleep become one run of the latest.
pub fn due_slot<Tz: TimeZone>(cron: &Cron, last_slot: Ts, now: Ts, tz: &Tz) -> Option<Ts> {
    let latest = cron.find_previous_occurrence(&now.with_timezone(tz), true).ok()?.with_timezone(&Utc);
    (latest > last_slot).then_some(latest)
}

/// The slots `cron` fires at after `after`, on the clock of `tz`.
pub fn slots_after<Tz: TimeZone>(cron: &Cron, after: Ts, tz: &Tz) -> impl Iterator<Item = Ts> {
    cron.iter_after(after.with_timezone(tz)).map(|t| t.with_timezone(&Utc))
}

pub fn preview<Tz: TimeZone>(cron: &str, now: Ts, tz: &Tz) -> CronPreview {
    match parse(cron) {
        Ok(c) => CronPreview::Ok { description: twelve_hour(&c.describe()), next: slots_after(&c, now, tz).take(5).collect() },
        Err(error) => CronPreview::Err { error },
    }
}

/// Croner writes clock times as 24-hour "15:05" (or "15:05:30"); the app shows 12-hour "3:05 pm".
fn twelve_hour(s: &str) -> String {
    let b = s.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(|c| c.is_ascii_digit());
    let (mut out, mut last, mut i) = (String::new(), 0, 0);
    while i < b.len() {
        let starts = digit(i) && digit(i + 1) && b.get(i + 2) == Some(&b':') && digit(i + 3) && digit(i + 4);
        let bounded = i == 0 || !(b[i - 1].is_ascii_digit() || b[i - 1] == b':');
        let hour: u32 = if starts { s[i..i + 2].parse().unwrap_or(99) } else { 99 };
        if starts && bounded && hour < 24 {
            let mut end = i + 5;
            if b.get(end) == Some(&b':') && digit(end + 1) && digit(end + 2) {
                end += 3;
            }
            out.push_str(&s[last..i]);
            out.push_str(&format!("{}{} {}", if hour.is_multiple_of(12) { 12 } else { hour % 12 }, &s[i + 2..end], if hour < 12 { "am" } else { "pm" }));
            last = end;
            i = end;
        } else {
            i += 1;
        }
    }
    out.push_str(&s[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missed_slots_catch_up_once_with_the_latest() {
        let cron = parse("*/30 * * * *").unwrap();
        let now = Utc.with_ymd_and_hms(2026, 3, 2, 12, 10, 0).unwrap();
        let latest = Utc.with_ymd_and_hms(2026, 3, 2, 12, 0, 0).unwrap();
        assert_eq!(due_slot(&cron, now - chrono::Duration::hours(3), now, &Utc), Some(latest));
        assert_eq!(due_slot(&cron, latest, now, &Utc), None, "the six missed slots fire once");
    }

    #[test]
    fn a_daily_9am_in_sydney_stays_at_9am_across_the_clock_changes() {
        let at = |s: &str| s.parse::<Ts>().unwrap();
        let daily = parse("0 9 * * *").unwrap();
        let spring: Vec<Ts> = slots_after(&daily, at("2026-10-02T00:00:00Z"), &chrono_tz::Australia::Sydney).take(3).collect();
        assert_eq!(spring, [at("2026-10-02T23:00:00Z"), at("2026-10-03T22:00:00Z"), at("2026-10-04T22:00:00Z")], "an hour earlier in UTC from 4 October");
        let autumn: Vec<Ts> = slots_after(&daily, at("2026-04-03T00:00:00Z"), &chrono_tz::Australia::Sydney).take(3).collect();
        assert_eq!(autumn, [at("2026-04-03T22:00:00Z"), at("2026-04-04T23:00:00Z"), at("2026-04-05T23:00:00Z")], "an hour later in UTC from 5 April");
    }

    #[test]
    fn a_time_the_clocks_skip_runs_once_after_the_gap_and_one_they_pass_twice_runs_once_the_first_time() {
        let at = |s: &str| s.parse::<Ts>().unwrap();
        let half_two = parse("30 2 * * *").unwrap();
        let skipped: Vec<Ts> = slots_after(&half_two, at("2026-10-03T12:00:00Z"), &chrono_tz::Australia::Sydney).take(2).collect();
        assert_eq!(skipped, [at("2026-10-03T16:00:00Z"), at("2026-10-04T15:30:00Z")], "3 am on 4 October, when the clocks jump past 2:30");
        let twice: Vec<Ts> = slots_after(&half_two, at("2026-04-04T12:00:00Z"), &chrono_tz::Australia::Sydney).take(2).collect();
        assert_eq!(twice, [at("2026-04-04T15:30:00Z"), at("2026-04-05T16:30:00Z")], "the first 2:30 on 5 April, not the second");
    }
}
