//! Dates and times of day in SWMM files, `MM/DD/YYYY` and `H:MM:SS`. Shown as `YYYY-MM-DD`, which cannot be misread.

use uyuflow_core::epanet::inp::format_time;

use crate::properties::form::typed_time;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i64,
    pub month: i64,
    pub day: i64,
}

const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

fn date(year: i64, month: i64, day: i64) -> Option<Date> {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + i64::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    ((1000..=9999).contains(&year) && (1..=days).contains(&day)).then_some(Date { year, month, day })
}

impl Date {
    /// Month first, as the engine reads it. The month may be a name such as `JAN`.
    pub fn from_file(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.trim().split(['/', '-']).collect();
        let [m, d, y] = parts[..] else { return None };
        let month = MONTHS.iter().position(|n| m.eq_ignore_ascii_case(n)).map(|i| i as i64 + 1).or_else(|| m.parse().ok())?;
        date(y.parse().ok()?, month, d.parse().ok()?)
    }

    pub fn to_file(self) -> String {
        format!("{:02}/{:02}/{}", self.month, self.day, self.year)
    }

    /// Days since 1970-01-01.
    pub fn number(self) -> i64 {
        let y = self.year - i64::from(self.month <= 2);
        let (era, m) = (y.div_euclid(400), (self.month + 9) % 12);
        let of_era = y.rem_euclid(400);
        era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + (153 * m + 2) / 5 + self.day - 1 - 719_468
    }

    /// The opposite of `number`.
    pub fn from_number(days: i64) -> Self {
        let days = days + 719_468;
        let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
        let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
        let of_year = day - (365 * year + year / 4 - year / 100);
        let m = (5 * of_year + 2) / 153;
        let month = if m < 10 { m + 3 } else { m - 9 };
        Self { year: year + era * 400 + i64::from(month <= 2), month, day: of_year - (153 * m + 2) / 5 + 1 }
    }
}

impl std::fmt::Display for Date {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// A date as people type it: `2026-01-31`, `31.01.2026` or, as in the file, `01/31/2026`.
pub fn typed_date(text: &str) -> Result<Date, String> {
    let text = text.trim();
    let split = |c: char| -> Option<[i64; 3]> {
        let v: Vec<i64> = text.split(c).map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
        v.try_into().ok()
    };
    let found = split('-').and_then(|[y, m, d]| date(y, m, d))
        .or_else(|| split('.').and_then(|[d, m, y]| date(y, m, d)))
        .or_else(|| split('/').and_then(|[m, d, y]| date(y, m, d)));
    found.ok_or_else(|| "Not a date. Write year-month-day, for example 2026-01-31".into())
}

/// The date of a file for the screen; text that is no date stays as it is.
pub fn shown_date(file: &str) -> String {
    Date::from_file(file).map_or_else(|| file.to_owned(), |d| d.to_string())
}

/// `H:MM` or `H:MM:SS` of a file in seconds.
pub fn seconds(file: &str) -> Option<i64> {
    if file.contains(':') { typed_time(file).ok() } else { None }
}

pub fn shown_time(file: &str) -> String {
    seconds(file).map_or_else(|| file.to_owned(), format_time)
}

/// `HH:MM:SS`, which every version of SWMM reads.
pub fn hms(s: i64) -> String {
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

/// A time below 24 hours.
pub fn typed_clock(text: &str) -> Result<i64, String> {
    match typed_time(text)? {
        t if t < 86_400 => Ok(t),
        _ => Err("Must be before 24:00".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read_in_common_forms() {
        let d = Date { year: 2026, month: 1, day: 31 };
        for t in ["2026-01-31", "31.1.2026", "01/31/2026", " 2026-1-31 "] {
            assert_eq!(typed_date(t), Ok(d), "{t}");
        }
        for t in ["2026-02-30", "31/01/2026", "2026", "", "26-01-31"] {
            assert!(typed_date(t).is_err(), "{t}");
        }
        assert_eq!((Date::from_file("JAN-31-2026"), Date::from_file("1/31/2026")), (Some(d), Some(d)));
        assert_eq!((d.to_file().as_str(), d.to_string().as_str()), ("01/31/2026", "2026-01-31"));
        assert_eq!(shown_date("someday"), "someday");
    }

    #[test]
    fn days_are_counted_across_leap_years() {
        let n = |t| typed_date(t).unwrap().number();
        assert_eq!(n("1970-01-01"), 0);
        assert_eq!(n("2000-03-01") - n("2000-02-28"), 2);
        assert_eq!(n("2026-01-01") - n("2025-01-01"), 365);
        for t in ["1970-01-01", "2000-02-29", "2024-12-31", "2025-03-01", "1899-12-31"] {
            assert_eq!(Date::from_number(n(t)).to_string(), t);
        }
    }

    #[test]
    fn times_of_the_file() {
        assert_eq!((seconds("0:05:00"), seconds("00:15"), seconds("20")), (Some(300), Some(900), None));
        assert_eq!((hms(5400).as_str(), shown_time("01:30:00").as_str()), ("01:30:00", "1:30"));
        assert!(typed_clock("24:00").is_err());
    }
}
