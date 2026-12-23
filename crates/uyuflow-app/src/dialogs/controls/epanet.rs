//! Simple controls and rules of EPANET: checks, and the words that can follow.

use uyuflow_core::epanet::inp::{format_time, parse_time, read_rules};
use uyuflow_core::epanet::model::{EpanetModel, Rule, ValveType};
use uyuflow_core::util::{fmt_num, parse_num};

use super::names::{Group, Names, Next, Problem, What, before, exactly, fitting, keyword, list};
use crate::properties::epanet::setting_of;
use crate::properties::sections::split;

const NODES: &[&str] = &["JUNC", "RESERV", "TANK", "NODE"];
const LINKS: &[&str] = &["PIPE", "PUMP", "VALVE", "LINK"];
const NODE_VALUES: &[&str] = &["DEMAND", "HEAD", "GRADE", "LEVEL", "PRESSURE", "FILLTIME", "DRAINTIME"];
const LINK_VALUES: &[&str] = &["FLOW", "STATUS", "SETTING"];
const SYSTEM_VALUES: &[&str] = &["DEMAND", "TIME", "CLOCKTIME"];
/// Longer signs first, because the engine compares only the beginning of a word.
const SIGNS: &[&str] = &["=", "<>", "<=", ">=", "<", ">", "IS", "NOT", "BELOW", "ABOVE"];
const STATES: &[&str] = &["OPEN", "CLOSED", "ACTIVE"];
const CLAUSES: &[&str] = &["RULE", "IF", "AND", "OR", "THEN", "ELSE", "PRIORITY", "DISABLED"];

fn number(text: &str) -> Result<f64, String> {
    parse_num(text).ok_or_else(|| format!("\"{text}\" is not a number."))
}

fn time(value: &str, unit: &str) -> Result<i64, String> {
    let text = format!("{value} {unit}");
    parse_time(value, unit).ok_or_else(|| format!("\"{}\" is not a time. Write for example 6, 6:30 or 10 PM.", text.trim()))
}

fn controlled(id: &str, names: &Names) -> Result<What, String> {
    match names.find(Group::Link, id)? {
        What::CheckValve => Err(format!("Pipe {id} has a check valve, so it cannot be controlled.")),
        what => Ok(what),
    }
}

/// Reads one simple control the way the engine does.
pub fn control(line: &str, names: &Names) -> Result<(), String> {
    const FORM: &str = "Write it like LINK P1 OPEN IF NODE T1 BELOW 2 or LINK P1 CLOSED AT TIME 6.";
    let mut t = split(line);
    if t.len() < 6 {
        return Err(format!("The line is not complete. {FORM}"));
    }
    if t.last().is_some_and(|w| keyword(w, &["DISABLED"]).is_some()) {
        t.pop();
    }
    let what = controlled(t[1], names)?;
    if keyword(t[2], &["OPEN", "CLOSED"]).is_none() {
        if what == What::Valve(ValveType::Gpv) {
            return Err(format!("Valve {} follows a headloss curve, so it can only be OPEN or CLOSED.", t[1]));
        }
        let setting = parse_num(t[2]).ok_or_else(|| format!("Write OPEN, CLOSED or a number instead of \"{}\".", t[2]))?;
        if setting < 0.0 && matches!(what, What::Pump | What::Pipe) {
            return Err("The setting must not be negative.".into());
        }
    }
    match keyword(t[4], &["TIME", "CLOCKTIME"]) {
        Some(_) if t.len() < 6 => Err("The time is missing.".into()),
        Some(_) => time(t[5], t.get(6).copied().unwrap_or_default()).map(drop),
        None if t.len() < 8 => Err(format!("The line is not complete. {FORM}")),
        None => {
            names.find(Group::Node, t[5])?;
            keyword(t[6], &["BELOW", "ABOVE"]).ok_or_else(|| format!("Write BELOW or ABOVE instead of \"{}\".", t[6]))?;
            number(t[7]).map(drop)
        }
    }
}

pub fn controls(text: &str, names: &Names) -> Vec<Problem> {
    let used = text.lines().enumerate().filter(|(_, l)| !split(l).is_empty());
    used.filter_map(|(i, l)| Some(Problem::new(i, control(l, names).err()?))).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    None,
    Rule,
    If,
    Then,
    Else,
    Priority,
}

fn premise(t: &[&str], names: &Names) -> Result<(), String> {
    if t.len() != 5 && t.len() != 6 {
        return Err("Write a condition like TANK T1 LEVEL BELOW 2 or SYSTEM CLOCKTIME >= 10 PM, with spaces between the words.".into());
    }
    let system = keyword(t[1], &["SYSTEM"]).is_some();
    let at = if system { 2 } else { 3 };
    let instead = |words: &[&str]| format!("Write {} instead of \"{}\".", list(words), t[at]);
    let (value, link) = if system {
        (keyword(t[2], SYSTEM_VALUES).ok_or_else(|| instead(SYSTEM_VALUES))?, false)
    } else if keyword(t[1], NODES).is_some() {
        let node = names.find(Group::Node, t[2])?;
        let v = keyword(t[3], NODE_VALUES).ok_or_else(|| instead(NODE_VALUES))?;
        if v.ends_with("TIME") && node == What::Node {
            return Err(format!("{v} is known only for tanks, and \"{}\" is a junction.", t[2]));
        }
        (v, false)
    } else if keyword(t[1], LINKS).is_some() {
        names.find(Group::Link, t[2])?;
        (keyword(t[3], LINK_VALUES).ok_or_else(|| instead(LINK_VALUES))?, true)
    } else {
        return Err(format!("Write NODE, TANK, LINK, PUMP, VALVE or SYSTEM instead of \"{}\".", t[1]));
    };
    keyword(t[at + 1], SIGNS).ok_or_else(|| format!("Write a comparison such as BELOW, ABOVE, = or >= instead of \"{}\".", t[at + 1]))?;
    let last = t[t.len() - 1];
    if value == "TIME" || value == "CLOCKTIME" {
        return time(t[4], if t.len() == 6 { t[5] } else { "" }).map(drop);
    }
    match keyword(last, STATES) {
        Some(_) if link => Ok(()),
        Some(state) => Err(format!("{state} is only for links. Write a number.")),
        None => number(last).map(drop),
    }
}

fn action(t: &[&str], names: &Names) -> Result<(), String> {
    if t.len() != 6 {
        return Err("Write an action like PUMP P1 STATUS IS OPEN or VALVE V1 SETTING IS 30, with spaces between the words.".into());
    }
    let what = controlled(t[2], names)?;
    if keyword(t[5], STATES).is_some() {
        return Ok(());
    }
    if number(t[5])? < 0.0 {
        return Err("The setting must not be negative.".into());
    }
    if what == What::Valve(ValveType::Gpv) {
        return Err(format!("Valve {} follows a headloss curve, so it can only be OPEN or CLOSED.", t[2]));
    }
    Ok(())
}

/// Reads the rules line by line. After a mistake the rest of the rule is still checked.
pub fn rules(text: &str, names: &Names) -> Vec<Problem> {
    let mut out: Vec<Problem> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    let (mut part, mut head) = (Part::None, 0);
    let incomplete = |part: Part, head: usize| match part {
        Part::Rule => Some(Problem::remark(head, "The rule has no IF line, so it does nothing.")),
        Part::If => Some(Problem::remark(head, "The rule has no THEN line, so it does nothing.")),
        _ => None,
    };
    for (i, line) in text.lines().enumerate() {
        let t = split(line);
        let Some(first) = t.first() else { continue };
        let Some(clause) = keyword(first, CLAUSES) else {
            out.push(Problem::new(i, format!("Begin the line with {} instead of \"{first}\".", list(CLAUSES))));
            continue;
        };
        if part == Part::None && clause != "RULE" {
            out.push(Problem::new(i, "Begin a rule with RULE and its name."));
            continue;
        }
        let misplaced = |after: &str| Err(format!("{clause} has to come after {after}."));
        let result = match (clause, part) {
            ("RULE", _) => {
                out.extend(incomplete(part, head));
                (part, head) = (Part::Rule, i);
                if t.len() == 1 {
                    Err("The rule needs a name.".into())
                } else if t.len() > 2 {
                    Err("The name of a rule must be one word, without spaces.".into())
                } else if seen.contains(&t[1]) {
                    out.push(Problem::remark(i, format!("There is already a rule with the name \"{}\".", t[1])));
                    Ok(())
                } else {
                    seen.push(t[1]);
                    Ok(())
                }
            }
            ("IF", Part::Rule) => {
                part = Part::If;
                premise(&t, names)
            }
            ("IF", _) => Err("A rule has one IF line. Add conditions with AND or OR.".into()),
            ("AND" | "OR", Part::If) => premise(&t, names),
            ("AND", Part::Then | Part::Else) => action(&t, names),
            ("AND", _) => misplaced("IF, THEN or ELSE"),
            ("OR", _) => misplaced("IF"),
            ("THEN", Part::If) => {
                part = Part::Then;
                action(&t, names)
            }
            ("THEN", _) => misplaced("the conditions"),
            ("ELSE", Part::Then) => {
                part = Part::Else;
                action(&t, names)
            }
            ("ELSE", _) => misplaced("THEN"),
            ("PRIORITY", Part::Then | Part::Else) => {
                part = Part::Priority;
                t.get(1).map_or(Err("The priority needs a number.".into()), |n| number(n).map(drop))
            }
            ("DISABLED", Part::Then | Part::Else | Part::Priority) => Ok(()),
            _ => misplaced("the actions"),
        };
        out.extend(result.err().map(|why| Problem::new(i, why)));
    }
    out.extend(incomplete(part, head));
    out.sort_by_key(|p| p.line);
    out
}

/// Rules as text, as they stand in a project file.
pub fn text_of(rules: &[Rule]) -> String {
    let one = |r: &Rule| format!("RULE {}\n{}\n", r.name, r.lines.iter().map(|l| format!("{l}\n")).collect::<String>());
    rules.iter().map(one).collect()
}

fn units(m: &EpanetModel) -> [&'static str; 3] {
    [if m.is_si() { "m" } else { "ft" }, m.hydraulics.pressure_unit().label(), m.hydraulics.flow_units.label()]
}

/// What a setting means for a link.
fn setting(m: &EpanetModel, id: &str, names: &Names) -> String {
    match names.find(Group::Link, id) {
        Ok(What::Pump) => "a relative speed, 1 is the normal speed".into(),
        Ok(What::Valve(kind)) => match setting_of(m, kind) {
            Some((label, "", ..)) => format!("the {}", label.to_lowercase()),
            Some((label, unit, ..)) => format!("the {} in {unit}", label.to_lowercase()),
            None => String::new(),
        },
        _ => String::new(),
    }
}

/// Words that can follow in a simple control. `line` ends at the cursor.
pub fn next_in_control(m: &EpanetModel, line: &str, names: &Names) -> Next {
    let (t, partial) = before(line);
    let [length, pressure, _] = units(m);
    let state = |id: &str| {
        let what = setting(m, id, names);
        let next = Next::words(&["OPEN", "CLOSED"]);
        if what.is_empty() { next } else { next.hint(format!("Or a number: {what}.")) }
    };
    let timed = |i: usize| t.get(i).is_some_and(|w| keyword(w, &["TIME", "CLOCKTIME"]).is_some());
    let next = match t.len() {
        0 => Next::words(&["LINK"]),
        1 => return Next::names(names.like(Group::Link, partial, |w| w != What::CheckValve)),
        2 => state(t[1]),
        3 => Next::words(&["IF", "AT"]),
        4 if exactly(t[3], &["AT"]).is_some() => Next::words(&["TIME", "CLOCKTIME"]).hint("TIME counts from the start, CLOCKTIME is the time of day."),
        4 => Next::words(&["NODE"]),
        5 if timed(4) => Next::default().hint("A time, for example 6 or 6:30."),
        5 => return Next::names(names.like(Group::Node, partial, |_| true)),
        6 if timed(4) && keyword(t[4], &["CLOCKTIME"]).is_some() => Next::words(&["AM", "PM", "DISABLED"]),
        6 if timed(4) => Next::words(&["HOURS", "MINUTES", "DAYS", "DISABLED"]),
        6 => Next::words(&["BELOW", "ABOVE"]),
        7 if !timed(4) => Next::default().hint(match names.find(Group::Node, t[5]) {
            Ok(What::Tank) => format!("The water level above the bottom of the tank in {length}."),
            Ok(What::Reservoir) => format!("The level in {length}."),
            _ => format!("The pressure in {pressure}."),
        }),
        7 | 8 => Next::words(&["DISABLED"]).hint("DISABLED turns the control off."),
        _ => Next::default(),
    };
    fitting(next, partial)
}

/// Words that can follow in a rule. `above` are the lines before the one with the cursor.
pub fn next_in_rule<'a>(m: &EpanetModel, above: impl DoubleEndedIterator<Item = &'a str>, line: &str, names: &Names) -> Next {
    let (t, partial) = before(line);
    let clauses = ["RULE", "IF", "THEN", "ELSE", "PRIORITY"];
    let part = above.rev().find_map(|l| split(l).first().and_then(|w| exactly(w, &clauses))).unwrap_or("");
    let Some(first) = t.first() else {
        let next = Next::words(match part {
            "RULE" => &["IF"],
            "IF" => &["AND", "OR", "THEN"],
            "THEN" => &["AND", "ELSE", "PRIORITY", "DISABLED", "RULE"],
            "ELSE" => &["AND", "PRIORITY", "DISABLED", "RULE"],
            "PRIORITY" => &["RULE", "DISABLED"],
            _ => &["RULE"],
        });
        return fitting(next, partial);
    };
    let [length, pressure, flow] = units(m);
    let clause = keyword(first, CLAUSES).unwrap_or("");
    let condition = clause == "IF" || clause == "OR" || (clause == "AND" && part == "IF");
    let next = match (clause, t.len()) {
        ("RULE", 1) => Next::default().hint("A name for the rule, without spaces."),
        ("PRIORITY", 1) => Next::default().hint("A number. When two rules disagree, the higher priority counts."),
        ("RULE" | "PRIORITY" | "DISABLED" | "", _) => Next::default(),
        (_, 1) if condition => Next::words(&["TANK", "NODE", "PUMP", "VALVE", "LINK", "SYSTEM"]),
        (_, 1) => Next::words(&["PUMP", "VALVE", "PIPE", "LINK"]),
        (_, 2) if keyword(t[1], &["SYSTEM"]).is_some() => Next::words(SYSTEM_VALUES),
        (_, 2) if keyword(t[1], NODES).is_some() => {
            let tanks = keyword(t[1], &["TANK"]).is_some();
            return Next::names(names.like(Group::Node, partial, |w| !tanks || w == What::Tank));
        }
        (_, 2) => {
            let kind = keyword(t[1], LINKS).unwrap_or("LINK");
            let fits = |w: What| match kind {
                "PUMP" => w == What::Pump,
                "VALVE" => matches!(w, What::Valve(_)),
                "PIPE" => w == What::Pipe,
                _ => condition || w != What::CheckValve,
            };
            return Next::names(names.like(Group::Link, partial, fits));
        }
        (_, 3) if condition && keyword(t[1], &["SYSTEM"]).is_none() => {
            if keyword(t[1], NODES).is_none() {
                Next::words(LINK_VALUES)
            } else if names.find(Group::Node, t[2]) == Ok(What::Tank) {
                Next::words(&["LEVEL", "HEAD", "DEMAND", "FILLTIME", "DRAINTIME"])
            } else {
                Next::words(&["PRESSURE", "HEAD", "DEMAND"])
            }
        }
        (_, 3) if !condition => Next::words(&["STATUS", "SETTING"]),
        (_, 4) if !condition => Next::words(&["IS"]),
        (_, 5) if !condition => {
            let what = setting(m, t[2], names);
            match keyword(t[3], &["SETTING"]) {
                Some(_) => Next::default().hint(if what.is_empty() { "A number.".into() } else { format!("A number: {what}.") }),
                None => Next::words(&["OPEN", "CLOSED"]),
            }
        }
        (_, n) if condition => {
            let at = if keyword(t[1], &["SYSTEM"]).is_some() { 2 } else { 3 };
            let value = keyword(t[at], &["DEMAND", "FLOW", "HEAD", "GRADE", "LEVEL", "PRESSURE", "TIME", "CLOCKTIME", "FILLTIME", "DRAINTIME", "STATUS", "SETTING"]);
            match (n - at, value) {
                (1, Some("STATUS")) => Next::words(&["IS", "NOT"]),
                (1, _) => Next::words(&["BELOW", "ABOVE", "=", "<>", "<=", ">="]),
                (2, Some("STATUS")) => Next::words(&["OPEN", "CLOSED"]),
                (2, Some("DEMAND" | "FLOW")) => Next::default().hint(format!("The flow in {flow}.")),
                (2, Some("HEAD" | "GRADE")) => Next::default().hint(format!("The hydraulic head in {length}.")),
                (2, Some("LEVEL")) => Next::default().hint(format!("The level in {length}.")),
                (2, Some("PRESSURE")) => Next::default().hint(format!("The pressure in {pressure}.")),
                (2, Some("FILLTIME" | "DRAINTIME")) => Next::default().hint("The time in hours."),
                (2, Some("TIME")) => Next::default().hint("The time since the start, for example 6 or 6:30."),
                (2, Some("CLOCKTIME")) => Next::default().hint("The time of day, for example 6:30 or 10."),
                (3, Some("CLOCKTIME")) => Next::words(&["AM", "PM"]),
                (3, Some("TIME")) => Next::words(&["HOURS", "MINUTES", "DAYS"]),
                (2, _) => Next::default().hint("A number."),
                _ => Next::default(),
            }
        }
        _ => Next::default(),
    };
    fitting(next, partial)
}

/// A simple control in plain words. `None` when it has a mistake.
pub fn meaning(m: &EpanetModel, line: &str, names: &Names) -> Option<String> {
    control(line, names).ok()?;
    let t = split(line);
    let [length, pressure, _] = units(m);
    let (what, id) = (names.find(Group::Link, t[1]).ok()?, t[1]);
    let kind = match what {
        What::Pump => "Pump",
        What::Valve(_) => "Valve",
        _ => "Pipe",
    };
    let deed = match (keyword(t[2], &["OPEN", "CLOSED"]), what) {
        (Some("OPEN"), What::Pump) => format!("{kind} {id} starts"),
        (Some(_), What::Pump) => format!("{kind} {id} stops"),
        (Some("OPEN"), _) => format!("{kind} {id} opens fully"),
        (Some(_), _) => format!("{kind} {id} closes"),
        (None, What::Pump) if parse_num(t[2]) == Some(0.0) => format!("{kind} {id} stops"),
        (None, What::Pump) => format!("{kind} {id} runs at {} times its normal speed", t[2]),
        (None, What::Valve(v)) => {
            let (label, unit, ..) = setting_of(m, v)?;
            format!("The {} of valve {id} becomes {} {unit}", label.to_lowercase(), t[2]).trim_end().to_owned()
        }
        (None, _) if parse_num(t[2]) == Some(0.0) => format!("{kind} {id} closes"),
        (None, _) => format!("{kind} {id} opens"),
    };
    let when = match keyword(t[4], &["TIME", "CLOCKTIME"]) {
        Some(kind) => {
            let unit = t.get(6).copied().filter(|u| keyword(u, &["DISABLED"]).is_none()).unwrap_or_default();
            let at = parse_time(t[5], unit)?;
            if kind == "TIME" { format!("{} h after the start", format_time(at)) } else { format!("every day at {}", format_time(at % 86_400)) }
        }
        None => {
            let below = keyword(t[6], &["BELOW"]).is_some();
            let value = fmt_num(parse_num(t[7])?);
            match (names.find(Group::Node, t[5]).ok()?, below) {
                (What::Node, true) => format!("when the pressure at {} falls below {value} {pressure}", t[5]),
                (What::Node, false) => format!("when the pressure at {} rises above {value} {pressure}", t[5]),
                (_, true) => format!("when the level in {} falls below {value} {length}", t[5]),
                (_, false) => format!("when the level in {} rises above {value} {length}", t[5]),
            }
        }
    };
    let off = t.last().is_some_and(|w| keyword(w, &["DISABLED"]).is_some());
    Some(format!("{deed} {when}.{}", if off { " This control is turned off." } else { "" }))
}

/// Ready lines to start from. `Err` says what the project lacks.
pub fn templates(m: &EpanetModel, link: Option<&str>, node: Option<&str>) -> Vec<(&'static str, Result<String, &'static str>)> {
    let names = Names::epanet(m);
    let free = |id: &&str| names.find(Group::Link, id).is_ok_and(|w| w != What::CheckValve);
    let first = m.pumps.iter().map(|p| &*p.id).chain(m.valves.iter().map(|v| &*v.id)).chain(m.pipes.iter().map(|p| &*p.id)).find(free);
    let link = link.filter(free).or(first).ok_or("The project has no pump, valve or pipe that can be controlled.");
    let node = node.or(m.tanks.first().map(|t| &*t.id)).or(m.junctions.first().map(|j| &*j.id)).ok_or("The project has no tank or junction.");
    let level = |id: &str, share: f64| match m.tanks.iter().find(|t| t.id == id) {
        Some(t) => ((t.min_level + (t.max_level - t.min_level) * share) * 10.0).round() / 10.0,
        None => if m.hydraulics.flow_units.is_si() { 20.0 } else { 30.0 },
    };
    let both = |text: &dyn Fn(&str, &str) -> String| link.and_then(|l| Ok(text(l, node?)));
    vec![
        ("Open when a level or pressure is low", both(&|l, n| format!("LINK {l} OPEN IF NODE {n} BELOW {}", level(n, 0.25)))),
        ("Close when a level or pressure is high", both(&|l, n| format!("LINK {l} CLOSED IF NODE {n} ABOVE {}", level(n, 0.9)))),
        ("Open some time after the start", link.map(|l| format!("LINK {l} OPEN AT TIME 6"))),
        ("Close at a time of day", link.map(|l| format!("LINK {l} CLOSED AT CLOCKTIME 10 PM"))),
    ]
}

pub fn rule_templates(m: &EpanetModel, text: &str) -> Vec<(&'static str, Result<String, &'static str>)> {
    let name = (1..).map(|n| format!("R{n}")).find(|n| !read_rules(text.lines()).0.iter().any(|r| r.name == *n)).unwrap_or_default();
    let pump = m.pumps.first().ok_or("The project has no pump.");
    let tank = m.tanks.first().ok_or("The project has no tank.");
    let level = pump.and_then(|p| {
        let t = tank?;
        let low = ((t.min_level + (t.max_level - t.min_level) * 0.25) * 10.0).round() / 10.0;
        Ok(format!("RULE {name}\nIF TANK {} LEVEL BELOW {low}\nTHEN PUMP {} STATUS IS OPEN\nPRIORITY 1", t.id, p.id))
    });
    let night = pump.map(|p| {
        format!("RULE {name}\nIF SYSTEM CLOCKTIME >= 10 PM\nOR SYSTEM CLOCKTIME < 6 AM\nTHEN PUMP {0} STATUS IS OPEN\nELSE PUMP {0} STATUS IS CLOSED\nPRIORITY 1", p.id)
    });
    vec![("Pump by the level of a tank", level), ("Pump only at night", night)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::properties::tests::EPANET;

    fn model() -> EpanetModel {
        uyuflow_core::epanet::inp::parse(EPANET).model
    }

    #[test]
    fn every_template_is_correct_and_has_a_meaning() {
        let m = model();
        let names = Names::epanet(&m);
        for (label, line) in templates(&m, None, None) {
            let line = line.unwrap();
            assert_eq!(control(&line, &names), Ok(()), "{line}");
            assert!(meaning(&m, &line, &names).is_some(), "{label}");
        }
        for (_, text) in rule_templates(&m, "RULE R1\n") {
            let text = text.unwrap();
            assert!(text.starts_with("RULE R2"));
            assert_eq!(rules(&text, &names), []);
            assert_eq!(text_of(&read_rules(text.lines()).0).trim(), text);
        }
        let empty = EpanetModel::default();
        assert!(templates(&empty, None, None).iter().all(|(_, t)| t.is_err()));
    }

    #[test]
    fn mistakes_in_rules_are_found_in_their_line() {
        let m = model();
        let names = Names::epanet(&m);
        let (p, t, j) = (&m.pumps[0].id, &m.tanks[0].id, &m.junctions[0].id);
        let wrong = |text: String, line: usize, part: &str| {
            let found = rules(&text, &names);
            assert!(found.iter().any(|x| x.line == line && x.text.contains(part)), "{text}: {found:?}");
        };
        wrong(format!("IF TANK {t} LEVEL > 1"), 0, "Begin a rule with RULE");
        wrong("RULE".into(), 0, "needs a name");
        wrong("RULE a b".into(), 0, "one word");
        wrong(format!("RULE 1\nTHEN PUMP {p} STATUS IS OPEN"), 1, "after the conditions");
        wrong(format!("RULE 1\nIF TANK {t} LEVEL>1"), 1, "Write a condition");
        wrong(format!("RULE 1\nIF NODE {j} FILLTIME > 1"), 1, "only for tanks");
        wrong(format!("RULE 1\nIF NODE {j} PRESSURE IS OPEN"), 1, "only for links");
        wrong(format!("RULE 1\nIF NODE {j} DEPTH > 1"), 1, "instead of \"DEPTH\"");
        wrong("RULE 1\nIF SYSTEM CLOCKTIME > 13 PM".into(), 1, "not a time");
        wrong(format!("RULE 1\nIF TANK {t} LEVEL > 1\nTHEN PUMP nobody STATUS IS OPEN"), 2, "no link");
        wrong(format!("RULE 1\nIF TANK {t} LEVEL > 1\nTHEN PUMP {p} SETTING IS -1"), 2, "negative");
        wrong(format!("RULE 1\nIF TANK {t} LEVEL > 1"), 0, "no THEN");
        wrong("RULE 1\nWHEN".into(), 1, "Begin the line");
    }

    #[test]
    fn the_engine_agrees_with_the_checks() {

        let m = model();
        let names = Names::epanet(&m);
        let (p, t, j) = (&m.pumps[0].id, &m.tanks[0].id, &m.junctions[0].id);
        let runs = |m: &EpanetModel| uyuflow_core::epanet::engine::EpanetEngine::run(m).is_ok();
        for line in [
            format!("LINK {p} OPEN IF NODE {t} BELOW 1"), format!("LINK {p} 1.2 AT TIME 5:30"),
            format!("LINK {p} CLOSED AT CLOCKTIME 10 PM"), format!("LINK {p} OPEN IF NODE {j} UNDER 1"),
            format!("LINK {p} HALF AT TIME 5"), format!("LINK {p} OPEN AT CLOCKTIME 14 PM"), format!("LINK {p} -1 AT TIME 5"),
            "LINK nobody OPEN AT TIME 5".into(), format!("LINK {p} OPEN AT TIME 5 DISABLED"),
        ] {
            let mut m = m.clone();
            m.controls = vec![line.clone()];
            assert_eq!(control(&line, &names).is_ok(), runs(&m), "{line}");
        }
        for body in [
            format!("IF TANK {t} LEVEL BELOW 1\nAND SYSTEM TIME > 3\nTHEN PUMP {p} STATUS IS CLOSED\nELSE PUMP {p} SETTING IS 1\nPRIORITY 2"),
            format!("IF TANK {t} DRAINTIME < 1\nTHEN PUMP {p} STATUS IS CLOSED"),
            format!("IF NODE {j} DRAINTIME < 1\nTHEN PUMP {p} STATUS IS CLOSED"),
            format!("IF NODE {j} PRESSURE < OPEN\nTHEN PUMP {p} STATUS IS CLOSED"),
            format!("IF TANK {t} LEVEL < 1\nELSE PUMP {p} STATUS IS CLOSED"),
            format!("IF TANK {t} LEVEL < 1\nTHEN PUMP {p} STATUS IS CLOSED\nPRIORITY high"),
        ] {
            let mut m = m.clone();
            let text = format!("RULE 1\n{body}");
            m.rules = read_rules(text.lines()).0;
            assert_eq!(!rules(&text, &names).iter().any(|p| p.serious), runs(&m), "{text}");
        }
    }

    #[test]
    fn the_next_words_fit() {
        let m = model();
        let names = Names::epanet(&m);
        let (p, t) = (&m.pumps[0].id, &m.tanks[0].id);
        assert_eq!(next_in_control(&m, "LINK ", &names).words[0], *p);
        assert_eq!(next_in_control(&m, &format!("LINK {p} cl"), &names).words, ["CLOSED"]);
        assert!(next_in_control(&m, &format!("LINK {p} OPEN IF NODE {t} BELOW "), &names).hint.contains("bottom of the tank"));
        let above = ["RULE 1", "IF TANK 1 LEVEL < 1"];
        assert_eq!(next_in_rule(&m, above.into_iter(), "", &names).words, ["AND", "OR", "THEN"]);
        assert_eq!(next_in_rule(&m, above.into_iter(), "THEN PUMP ", &names).words[0], *p);
        assert_eq!(next_in_rule(&m, above.into_iter(), "AND TANK ", &names).words[0], *t);
        assert!(next_in_rule(&m, above.into_iter(), &format!("AND TANK {t} LEVEL > "), &names).hint.contains("level in"));
        assert_eq!(meaning(&m, &format!("LINK {p} CLOSED AT CLOCKTIME 10 PM"), &names).unwrap(), format!("Pump {p} stops every day at 22:00."));
    }
}
