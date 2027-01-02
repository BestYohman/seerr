//! Cron schedules as Seerr's jobs use them (node-schedule): five fields, or six
//! with seconds first. Times are the computer's local time.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Timelike};

#[derive(Debug, Clone, PartialEq)]
pub struct Cron {
    seconds: u64,
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    weekdays: u64,
    any_day: bool,
    any_weekday: bool,
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn value(text: &str, names: &[&str], offset: u32) -> Option<u32> {
    if let Ok(n) = text.parse() {
        return Some(n);
    }
    let lower = text.to_ascii_lowercase();
    names
        .iter()
        .position(|n| *n == lower)
        .map(|i| i as u32 + offset)
}

/// One field as a set of allowed values (bits), from `*`, lists, ranges and steps
fn field(text: &str, min: u32, max: u32, names: &[&str], name_offset: u32) -> Option<u64> {
    let mut bits = 0u64;
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let (start, end) = if range == "*" || range == "?" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (value(a, names, name_offset)?, value(b, names, name_offset)?)
        } else {
            let v = value(range, names, name_offset)?;
            (v, if part.contains('/') { max } else { v })
        };
        if start < min || end > max || start > end {
            return None;
        }
        let mut v = start;
        while v <= end {
            bits |= 1 << v;
            v += step;
        }
    }
    Some(bits)
}

impl Cron {
    pub fn parse(text: &str) -> Option<Cron> {
        let parts: Vec<&str> = text.split_whitespace().collect();
        let parts: Vec<&str> = match parts.len() {
            5 => std::iter::once("0").chain(parts).collect(),
            6 => parts,
            _ => return None,
        };
        let mut weekdays = field(parts[5], 0, 7, &WEEKDAYS, 0)?;
        if weekdays & (1 << 7) != 0 {
            weekdays |= 1;
        }
        Some(Cron {
            seconds: field(parts[0], 0, 59, &[], 0)?,
            minutes: field(parts[1], 0, 59, &[], 0)?,
            hours: field(parts[2], 0, 23, &[], 0)?,
            days: field(parts[3], 1, 31, &[], 0)?,
            months: field(parts[4], 1, 12, &MONTHS, 1)?,
            weekdays,
            any_day: parts[3] == "*" || parts[3] == "?",
            any_weekday: parts[5] == "*" || parts[5] == "?",
        })
    }

    fn day_matches(&self, date: NaiveDate) -> bool {
        if self.months & (1 << date.month()) == 0 {
            return false;
        }
        let day = self.days & (1 << date.day()) != 0;
        let weekday = self.weekdays & (1 << date.weekday().num_days_from_sunday()) != 0;
        match (self.any_day, self.any_weekday) {
            (true, true) => true,
            (false, true) => day,
            (true, false) => weekday,
            (false, false) => day || weekday,
        }
    }

    /// The next time after `after`, looking up to five years ahead
    pub fn next_after(&self, after: DateTime<Local>) -> Option<DateTime<Local>> {
        let start = after + Duration::seconds(1);
        let mut date = start.date_naive();
        for _ in 0..(366 * 5) {
            if self.day_matches(date) {
                let same_day = date == start.date_naive();
                for h in 0..24u32 {
                    if self.hours & (1 << h) == 0 || (same_day && h < start.hour()) {
                        continue;
                    }
                    for m in 0..60u32 {
                        if self.minutes & (1 << m) == 0
                            || (same_day && h == start.hour() && m < start.minute())
                        {
                            continue;
                        }
                        for s in 0..60u32 {
                            if self.seconds & (1 << s) == 0 {
                                continue;
                            }
                            let Some(naive) = date.and_hms_opt(h, m, s) else {
                                continue;
                            };
                            // Skipped by a clock change: try the next one
                            let Some(when) = Local.from_local_datetime(&naive).earliest() else {
                                continue;
                            };
                            if when >= start.with_nanosecond(0).unwrap_or(start) {
                                return Some(when);
                            }
                        }
                    }
                }
            }
            date = date.succ_opt()?;
        }
        None
    }

    pub fn next(&self) -> Option<DateTime<Local>> {
        self.next_after(Local::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap()
    }

    #[test]
    fn seerr_defaults() {
        let five = Cron::parse("0 */5 * * * *").unwrap();
        assert_eq!(
            five.next_after(at(2026, 3, 10, 12, 3, 20)),
            Some(at(2026, 3, 10, 12, 5, 0))
        );
        let daily = Cron::parse("0 0 3 * * *").unwrap();
        assert_eq!(
            daily.next_after(at(2026, 3, 10, 4, 0, 0)),
            Some(at(2026, 3, 11, 3, 0, 0))
        );
        let book = Cron::parse("30 */5 * * * *").unwrap();
        assert_eq!(
            book.next_after(at(2026, 3, 10, 12, 5, 30)),
            Some(at(2026, 3, 10, 12, 10, 30))
        );
        let weekly = Cron::parse("0 30 1 */7 * *").unwrap();
        assert_eq!(
            weekly.next_after(at(2026, 3, 2, 0, 0, 0)),
            Some(at(2026, 3, 8, 1, 30, 0))
        );
        let minute = Cron::parse("0 * * * * *").unwrap();
        assert_eq!(
            minute.next_after(at(2026, 3, 10, 12, 3, 0)),
            Some(at(2026, 3, 10, 12, 4, 0))
        );
    }

    #[test]
    fn five_fields_and_names() {
        let c = Cron::parse("15 10 * * mon-fri").unwrap();
        // 2026-03-14 is a Saturday
        assert_eq!(
            c.next_after(at(2026, 3, 14, 9, 0, 0)),
            Some(at(2026, 3, 16, 10, 15, 0))
        );
        assert!(Cron::parse("not a cron").is_none());
        assert!(Cron::parse("0 61 * * * *").is_none());
    }
}
