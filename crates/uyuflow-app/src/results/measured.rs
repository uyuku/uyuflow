//! Measured values beside computed ones.

use super::data::{Clock, Quantity, days_from_date, parse_hms};
use super::plot::DAY;
use crate::element::Element;
use crate::fields::parse_typed;

/// Measurements at one element.
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub element: Element,
    pub quantity: Quantity,
    /// Name of the file.
    pub name: String,
    /// Seconds since the start of the simulation, and value.
    pub points: Vec<(f64, f64)>,
}

/// How well computed values agree with measured ones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// Measurements within the simulated time.
    pub count: usize,
    /// Computed minus measured, on average.
    pub bias: f64,
    pub mean_abs: f64,
    pub rmse: f64,
    /// Nash–Sutcliffe efficiency; undefined when all measurements are equal.
    pub nse: Option<f64>,
}

pub const FORMAT: &str = "Two columns: time and value, in the unit of the chart. Time as h:mm, as a number of hours, or as date and \
                          time. The heading may name another unit, such as \"Time (min)\".";

enum Time {
    Number(f64),
    Clock(i64),
    Date([i64; 3], char, i64),
}

fn parse_date(s: &str) -> Option<([i64; 3], char)> {
    let sep = ['-', '/', '.'].into_iter().find(|c| s.matches(*c).count() == 2)?;
    let v: Vec<i64> = s.split(sep).map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    // Two-digit years and version-like numbers are not dates.
    (v[0] > 99 || v[2] > 99).then_some(([v[0], v[1], v[2]], sep))
}

fn parse_row(fields: &[&str]) -> Option<(Time, f64)> {
    let first = *fields.first()?;
    let (date, rest) = first.split_once([' ', 'T']).unwrap_or((first, ""));
    if let Some((d, sep)) = parse_date(date) {
        // Date and time in one column or in two.
        let (time, value) = if rest.trim().is_empty() {
            match fields.get(1).and_then(|f| parse_hms(f)) {
                Some(t) => (t, fields.get(2)?),
                None => (0, fields.get(1)?),
            }
        } else {
            (parse_hms(rest.trim_end_matches('Z'))?, fields.get(1)?)
        };
        return Some((Time::Date(d, sep, time), parse_typed(value)?));
    }
    let time = if first.contains(':') { Time::Clock(parse_hms(first)?) } else { Time::Number(parse_typed(first)?) };
    Some((time, parse_typed(fields.get(1)?)?))
}

/// Reads times and values; also returns how many lines could not be used.
pub fn parse(text: &str, clock: &Clock) -> Result<(Vec<(f64, f64)>, usize), String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(['#', '%'])).collect();
    let split = |line: &'_ str, by: char| -> Vec<String> {
        let clean = |f: &str| f.trim().trim_matches('"').trim().to_owned();
        if by == ' ' { line.split_whitespace().map(clean).collect() } else { line.split(by).map(clean).collect() }
    };
    let read = |by: char| -> Vec<Option<(Time, f64)>> {
        let row = |l: &&str| {
            let fields = split(l, by);
            parse_row(&fields.iter().map(String::as_str).collect::<Vec<_>>())
        };
        lines.iter().map(row).collect()
    };
    // The right separator is the one that makes most sense of the file.
    let good = |rows: &Vec<Option<(Time, f64)>>| rows.iter().flatten().count();
    let rows = ['\t', ';', ',', ' '].map(read).into_iter().reduce(|a, b| if good(&b) > good(&a) { b } else { a });
    let rows = rows.unwrap_or_default();
    if good(&rows) == 0 {
        return Err(format!("No line with a time and a value was found. {FORMAT}"));
    }
    let heading = if rows[0].is_none() { lines[0].to_lowercase() } else { String::new() };
    let has = |words: &[&str]| words.iter().any(|w| heading.contains(w));
    let unit = match () {
        _ if has(&["(s)", "[s]", "sec"]) => 1.0,
        _ if has(&["min"]) => 60.0,
        _ if has(&["day", "(d)", "[d]"]) => 86_400.0,
        _ => 3600.0,
    };
    let skipped = rows.len() - good(&rows) - usize::from(rows[0].is_none());
    let day_first = rows.iter().flatten().any(|(t, _)| matches!(t, Time::Date([d, ..], '/', _) if (13..=31).contains(d)));
    let day = |d: &[i64; 3], sep: char| match d {
        [y, m, d] if *y > 99 => days_from_date(*y, *m, *d),
        [d, m, y] if sep == '.' || sep == '-' || day_first => days_from_date(*y, *m, *d),
        [m, d, y] => days_from_date(*y, *m, *d),
    };
    let dates = rows.iter().flatten().filter_map(|(t, _)| if let Time::Date(d, c, _) = t { Some(day(d, *c)) } else { None });
    let first_day = dates.min();
    let zero = clock.date.or(first_day).unwrap_or(0);
    let seconds = |t: Time| match t {
        Time::Number(v) => v * unit,
        Time::Clock(s) => s as f64,
        Time::Date(d, c, s) => ((day(&d, c) - zero) * DAY + s - clock.start) as f64,
    };
    let mut points: Vec<(f64, f64)> = rows.into_iter().flatten().map(|(t, v)| (seconds(t), v)).collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok((points, skipped))
}

/// Compares with computed values, interpolated between the report times. `None` when no measurement falls between them.
pub fn fit(times: &[f64], values: &[f64], measured: &[(f64, f64)]) -> Option<Fit> {
    let computed = |t: f64| {
        let i = times.partition_point(|x| *x < t);
        if times.get(i) == Some(&t) {
            return values.get(i).copied();
        }
        let (a, b) = (i.checked_sub(1)?, i);
        let (t0, t1) = (*times.get(a)?, *times.get(b)?);
        Some(values.get(a)? + (values.get(b)? - values.get(a)?) * (t - t0) / (t1 - t0))
    };
    let pairs: Vec<(f64, f64)> =
        measured.iter().filter_map(|(t, v)| Some((computed(*t)?, *v))).filter(|(c, _)| c.is_finite()).collect();
    if pairs.is_empty() {
        return None;
    }
    let n = pairs.len() as f64;
    let mean = |f: &dyn Fn(&(f64, f64)) -> f64| pairs.iter().map(f).sum::<f64>() / n;
    let average = mean(&|p| p.1);
    let squares = mean(&|(c, m)| (c - m).powi(2));
    let spread = mean(&|(_, m)| (m - average).powi(2));
    Some(Fit {
        count: pairs.len(),
        bias: mean(&|(c, m)| c - m),
        mean_abs: mean(&|(c, m)| (c - m).abs()),
        rmse: squares.sqrt(),
        nse: (spread > 0.0 && pairs.len() > 1).then(|| 1.0 - squares / spread),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLOCK: Clock = Clock { start: 0, date: None, elapsed: false };

    fn times(text: &str, clock: &Clock) -> Vec<(f64, f64)> {
        parse(text, clock).unwrap().0
    }

    #[test]
    fn common_file_layouts_are_understood() {
        let expected = vec![(0.0, 1.5), (900.0, 2.25)];
        for text in [
            "Time,Value\n0:00,1.5\n0:15,2.25\n",
            "Zaman;Basınç\r\n0;1,5\r\n0,25;2,25\r\n",
            "0:00\t1,5\n0:15\t2,25",
            "# logger 7\ntime (min) value\n15 2.25\n0 1.5",
            "\"Time (s)\",\"p\"\n0,1.5\n900,2.25",
            "2026-05-15T00:00:00Z,1.5\n2026-05-15T00:15:00Z,2.25",
            "15.05.2026;00:00;1,5\n15.05.2026;00:15;2,25",
        ] {
            assert_eq!(times(text, &CLOCK), expected, "{text}");
        }
    }

    #[test]
    fn dates_count_from_the_start_of_the_simulation() {
        let clock = Clock { start: 6 * 3600, date: Some(days_from_date(2026, 5, 14)), elapsed: false };
        assert_eq!(times("05/15/2026 06:00,3", &clock), [(86_400.0, 3.0)]);
        // A first number above 12 can only be a day.
        assert_eq!(times("14/05/2026 07:00,3\n15/05/2026 06:00,4", &clock), [(3600.0, 3.0), (86_400.0, 4.0)]);
    }

    #[test]
    fn unusable_lines_are_counted_and_useless_files_refused() {
        let (points, skipped) = parse("t,v\n0,1\n1,\n2,x\n3,4", &CLOCK).unwrap();
        assert_eq!((points.len(), skipped), (2, 2));
        assert!(parse("hello\nworld", &CLOCK).unwrap_err().contains("No line"));
        assert!(parse("", &CLOCK).is_err());
    }

    #[test]
    fn errors_match_a_hand_calculation() {
        let t = [0.0, 10.0, 20.0];
        let sim = [0.0, 10.0, 10.0];
        // Computed 5, 10 and 10 against 4, 10 and 13; the last measurement lies outside the run.
        let f = fit(&t, &sim, &[(5.0, 4.0), (10.0, 10.0), (20.0, 13.0), (25.0, 99.0)]).unwrap();
        assert_eq!(f.count, 3);
        assert!((f.bias - (1.0 + 0.0 - 3.0) / 3.0).abs() < 1e-12);
        assert!((f.mean_abs - 4.0 / 3.0).abs() < 1e-12);
        assert!((f.rmse - (10.0f64 / 3.0).sqrt()).abs() < 1e-12);
        // Mean 9, squares 25 + 1 + 16 = 42.
        assert!((f.nse.unwrap() - (1.0 - 10.0 / 42.0)).abs() < 1e-12);
        assert_eq!(fit(&t, &sim, &[(30.0, 1.0)]), None);
        assert_eq!(fit(&t, &sim, &[(0.0, 1.0), (10.0, 1.0)]).unwrap().nse, None);
    }
}
