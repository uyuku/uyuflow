//! Water and mass balances that the engines print in their reports.

use openbridge_egui::Severity;

#[derive(Debug, Clone, PartialEq)]
pub struct Balance {
    pub title: String,
    /// Column headings with units.
    pub heads: Vec<String>,
    pub rows: Vec<(String, Vec<String>)>,
    /// Largest part, in percent, that is neither accounted for as outflow nor as storage.
    pub error: Option<f64>,
}

/// All balances of a report, in its order.
pub fn from_report(report: &str) -> Vec<Balance> {
    let lines: Vec<&str> = report.lines().map(str::trim).collect();
    let mut out = Vec::new();
    for i in 0..lines.len() {
        out.extend(supply_block(&lines[i..]).or_else(|| drainage_block(&lines[i..])));
    }
    out
}

/// `Hydraulic Flow Balance (L/s)`, a rule, `Name: value` lines, a rule.
fn supply_block(l: &[&str]) -> Option<Balance> {
    let (title, unit) = l.first()?.strip_suffix(')')?.split_once(" (")?;
    if !title.ends_with("Balance") || !l.get(1)?.starts_with("====") {
        return None;
    }
    let row = |l: &&str| l.split_once(':').map(|(n, v)| (sentence(n), vec![v.trim().to_owned()]));
    let rows: Vec<(String, Vec<String>)> = l[2..].iter().map_while(row).collect();
    let value = |name: &str| rows.iter().find(|r| r.0 == name).and_then(|r| r.1[0].parse::<f64>().ok());
    let error = if let (Some(i), Some(o), Some(s)) = (value("Total inflow"), value("Total outflow"), value("Storage flow")) {
        (i > 0.0).then(|| (i - o - s) / i * 100.0)
    } else {
        value("Mass ratio").map(|r| (1.0 - r) * 100.0)
    };
    Some(Balance { title: sentence(title), heads: vec![unit.into()], rows, error })
}

/// Title between two lines of stars with headings above and units beside it, then `Name ..... values`.
fn drainage_block(l: &[&str]) -> Option<Balance> {
    let stars = l.first()?.strip_prefix("****")?.trim_start_matches('*');
    let (title, units) = l.get(1)?.split_once("Continuity")?;
    if !l.get(2)?.starts_with("****") || stars.trim().is_empty() {
        return None;
    }
    // "10^6 ltr" is one unit of two words.
    let units = units.replace("10^6 ltr", "10^6_L").replace("10^6 gal", "10^6_gal");
    let names = stars.split_whitespace();
    let heads = names.zip(units.split_whitespace()).map(|(n, u)| format!("{n} ({})", u.replace("10^6_", "million "))).collect();
    let row = |l: &&str| {
        let dots = l.find("..")?;
        let values = l[dots..].trim_start_matches('.').split_whitespace().map(str::to_owned).collect();
        Some((sentence(&l[..dots]), values))
    };
    let rows: Vec<(String, Vec<String>)> = l[3..].iter().map_while(row).collect();
    let errors = rows.iter().find(|r| r.0.starts_with("Continuity error")).into_iter().flat_map(|r| &r.1);
    let error = errors.filter_map(|v| v.parse::<f64>().ok()).max_by(|a, b| a.abs().total_cmp(&b.abs()));
    Some(Balance { title: format!("{} balance", sentence(title)), heads, rows, error })
}

/// "Total Precipitation" to "Total precipitation"; abbreviations such as RDII keep their case.
fn sentence(s: &str) -> String {
    let word = |(i, w): (usize, &str)| {
        let title = w.chars().skip(1).all(|c| !c.is_uppercase());
        if i > 0 && title && w.len() > 1 { w.to_lowercase() } else { w.to_owned() }
    };
    s.split_whitespace().enumerate().map(word).collect::<Vec<_>>().join(" ")
}

/// Up to 1 % is normal; above 10 % the engine's manual advises against using the results.
pub fn verdict(error: f64) -> Severity {
    match error.abs() {
        e if e <= 1.0 => Severity::Ok,
        e if e <= 10.0 => Severity::Caution,
        _ => Severity::Warning,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::view_tests::simulated;

    #[test]
    fn drainage_balances_agree_with_the_engine() {
        let doc = simulated("SWMM showcase");
        let r = doc.swmm_results().unwrap();
        let b = from_report(&r.report);
        let titles: Vec<&str> = b.iter().map(|b| b.title.as_str()).collect();
        let expected = ["Runoff quantity balance", "Runoff quality balance", "Flow routing balance", "Quality routing balance"];
        assert_eq!(titles, expected);
        assert_eq!(b[0].heads, ["Volume (hectare-m)", "Depth (mm)"]);
        assert_eq!(b[2].heads, ["Volume (hectare-m)", "Volume (million L)"]);
        for (b, error) in [(&b[0], r.continuity.runoff), (&b[2], r.continuity.flow)] {
            assert!((b.error.unwrap() - error).abs() < 1e-3, "{} {error}", b.title);
        }
        // 126 mm of rain, as the time series of the gage says.
        assert_eq!(b[0].rows[0], ("Total precipitation".into(), vec!["0.945".into(), "126.000".into()]));
        assert_eq!(b[3].rows.len(), 12);
    }

    #[test]
    fn supply_balance_closes() {
        let doc = simulated("EPANET showcase");
        let b = from_report(doc.results().unwrap().report());
        assert_eq!(b.iter().map(|b| b.heads[0].as_str()).collect::<Vec<_>>(), ["L/s", "mg"]);
        assert!(b[0].error.unwrap().abs() < 0.1 && b[0].rows.len() == 8);
        assert_eq!((b[1].title.as_str(), sentence("RDII Inflow")), ("Water quality mass balance", "RDII inflow".into()));
        assert_eq!([0.5, -5.0, 12.0].map(verdict), [Severity::Ok, Severity::Caution, Severity::Warning]);
        assert!(from_report("no balance here\n****\n").is_empty());
    }
}
