//! Control rules of SWMM: checks, and the words that can follow.

use std::collections::HashSet;

use uyuflow_core::swmm::model::SwmmModel;
use uyuflow_core::util::parse_num;

use super::names::{Group, Names, Next, Problem, What, before, exactly, fitting, keyword, list};
use crate::dialogs::dates::Date;
use crate::properties::form::typed_time;
use crate::properties::sections::split;

const OBJECTS: &[&str] = &["GAGE", "NODE", "LINK", "CONDUIT", "PUMP", "ORIFICE", "WEIR", "OUTLET", "SIMULATION"];
const LINKS: &[&str] = &["LINK", "CONDUIT", "PUMP", "ORIFICE", "WEIR", "OUTLET"];
const NODE_VALUES: &[&str] = &["DEPTH", "MAXDEPTH", "HEAD", "VOLUME", "INFLOW"];
const CONDUIT_VALUES: &[&str] =
    &["FLOW", "FULLFLOW", "FULLDEPTH", "DEPTH", "STATUS", "LENGTH", "SLOPE", "VELOCITY", "TIMEOPEN", "TIMECLOSED"];
const PUMP_VALUES: &[&str] = &["FLOW", "STATUS", "SETTING", "TIMEOPEN", "TIMECLOSED"];
const GATE_VALUES: &[&str] = &["FLOW", "SETTING", "TIMEOPEN", "TIMECLOSED"];
const TIMES: &[&str] = &["TIME", "DATE", "CLOCKTIME", "DAYOFYEAR", "DAY", "MONTH"];
const SIGNS: &[&str] = &["=", "<>", "<", "<=", ">", ">="];
const CLAUSES: &[&str] = &["RULE", "IF", "AND", "OR", "THEN", "ELSE", "PRIORITY", "VARIABLE", "EXPRESSION"];
const FUNCTIONS: &[&str] = &[
    "COS", "SIN", "TAN", "COT", "ABS", "SGN", "SQRT", "LOG", "EXP", "ASIN", "ACOS", "ATAN", "ACOT", "SINH", "COSH", "TANH",
    "COTH", "LOG10", "STEP",
];
/// Hours of rain that the engine remembers.
const RAIN_HOURS: std::ops::RangeInclusive<u32> = 1..=48;

fn number(text: &str) -> Result<f64, String> {
    parse_num(text).ok_or_else(|| format!("\"{text}\" is not a number."))
}

/// Kind of link that the object word asks for.
fn wanted(object: &str) -> Option<What> {
    Some(match object {
        "CONDUIT" => What::Conduit,
        "PUMP" => What::Pump,
        "ORIFICE" => What::Orifice,
        "WEIR" => What::Weir,
        "OUTLET" => What::Outlet,
        _ => return None,
    })
}

fn values_of(object: &str) -> &'static [&'static str] {
    match object {
        "NODE" => NODE_VALUES,
        "LINK" | "CONDUIT" => CONDUIT_VALUES,
        "PUMP" => PUMP_VALUES,
        "GAGE" => &["INTENSITY"],
        "SIMULATION" => TIMES,
        _ => GATE_VALUES,
    }
}

/// Reads an object, its ID and its value from word `at` on. Gives the value and the place of the next word.
fn variable(t: &[&str], at: usize, names: &Names) -> Result<(&'static str, usize), String> {
    let word = t.get(at).ok_or("The line ends too early.")?;
    let object = keyword(word, OBJECTS).ok_or_else(|| format!("Write {} instead of \"{word}\".", list(OBJECTS)))?;
    let mut at = at + 1;
    if object != "SIMULATION" {
        let id = t.get(at).ok_or_else(|| format!("The ID after {object} is missing."))?;
        match object {
            "NODE" => _ = names.find(Group::Node, id)?,
            "GAGE" => _ = names.find(Group::Gage, id)?,
            // The engine accepts any link here, but then the values do not belong to it.
            _ => _ = names.link(id, wanted(object))?,
        }
        at += 1;
    }
    let values = values_of(object);
    let word = t.get(at).ok_or_else(|| format!("Say what to look at: {}.", list(values)))?;
    let value = keyword(word, values);
    if value.is_none() && object == "GAGE" {
        let digits = &word[..word.find(|c: char| !c.is_ascii_digit()).unwrap_or(word.len())];
        return match digits.parse() {
            Ok(h) if RAIN_HOURS.contains(&h) => Ok(("RAIN", at + 1)),
            _ => Err(format!("Write INTENSITY, or the rain of the last hours like 6HR_PRECIP, 1 to {} hours.", RAIN_HOURS.end())),
        };
    }
    Ok((value.ok_or_else(|| format!("Write {} instead of \"{word}\".", list(values)))?, at + 1))
}

fn constant(value: &str, text: &str) -> Result<(), String> {
    let within = |low: f64, high: f64| match number(text)? {
        n if (low..=high).contains(&n) => Ok(()),
        _ => Err(format!("{value} must be between {low} and {high}.")),
    };
    match value {
        "STATUS" => keyword(text, &["ON", "OFF", "OPEN", "CLOSED"]).map(drop).ok_or_else(|| format!("Write ON, OFF, OPEN or CLOSED instead of \"{text}\".")),
        "TIME" | "CLOCKTIME" | "TIMEOPEN" | "TIMECLOSED" => {
            typed_time(text).map(drop).map_err(|_| format!("\"{text}\" is not a time. Write for example 6 or 6:30."))
        }
        "DATE" => Date::from_file(text).map(drop).ok_or_else(|| format!("\"{text}\" is not a date. Write month/day/year.")),
        "DAY" => within(1.0, 7.0),
        "MONTH" => within(1.0, 12.0),
        "DAYOFYEAR" if text.contains('/') => {
            Date::from_file(&format!("{text}/1947")).map(drop).ok_or_else(|| format!("\"{text}\" is not a day. Write month/day or 1 to 365."))
        }
        "DAYOFYEAR" => within(1.0, 365.0),
        _ => number(text).map(drop),
    }
}

/// Names that rules may use in place of an object and its value.
#[derive(Default)]
struct Defined {
    variables: Vec<(String, &'static str)>,
    expressions: HashSet<String>,
}

impl Defined {
    fn variable(&self, word: &str) -> Option<&'static str> {
        self.variables.iter().find(|(n, _)| n.eq_ignore_ascii_case(word)).map(|(_, v)| *v)
    }
}

fn premise(t: &[&str], names: &Names, defined: &Defined) -> Result<(), String> {
    const FORM: &str = "Write a condition like NODE N1 DEPTH > 1.5, with spaces between the words.";
    if t.len() < 4 {
        return Err(FORM.into());
    }
    let (value, at) = if defined.expressions.contains(&t[1].to_lowercase()) {
        ("", 2)
    } else if let Some(v) = defined.variable(t[1]) {
        (v, 2)
    } else {
        variable(t, 1, names)?
    };
    let sign = t.get(at).ok_or(FORM)?;
    exactly(sign, SIGNS).ok_or_else(|| format!("Write {} instead of \"{sign}\", with spaces around it.", list(SIGNS)))?;
    let right = t.get(at + 1).ok_or("The value to compare with is missing.")?;
    let end = if defined.variable(right).is_some() {
        at + 2
    } else if keyword(right, OBJECTS).is_some() {
        variable(t, at + 1, names)?.1
    } else {
        constant(value, right)?;
        at + 2
    };
    one_clause(t, end)
}

/// Two clauses in one line are refused. The engine ignores other words, which hides mistakes.
fn one_clause(t: &[&str], end: usize) -> Result<(), String> {
    match t.get(end) {
        Some(w) if keyword(w, CLAUSES).is_some() => Err(format!("Put {} on a line of its own.", w.to_uppercase())),
        _ => Ok(()),
    }
}

fn action(t: &[&str], names: &Names) -> Result<(), String> {
    if t.len() < 6 {
        return Err("Write an action like PUMP P1 STATUS = ON or ORIFICE O1 SETTING = 0.5, with spaces between the words.".into());
    }
    let objects = &LINKS[1..];
    let object = keyword(t[1], objects).ok_or_else(|| format!("Write {} instead of \"{}\".", list(objects), t[1]))?;
    names.link(t[2], wanted(object))?;
    let values: &[&str] = match object {
        "CONDUIT" => &["STATUS"],
        "PUMP" => &["STATUS", "SETTING"],
        _ => &["SETTING"],
    };
    let value = keyword(t[3], values).ok_or_else(|| format!("A {} has {}, not \"{}\".", object.to_lowercase(), list(values), t[3]))?;
    if value == "STATUS" {
        let states: &[&str] = if object == "PUMP" { &["ON", "OFF"] } else { &["OPEN", "CLOSED"] };
        keyword(t[5], states).ok_or_else(|| format!("Write {} instead of \"{}\".", list(states), t[5]))?;
        return one_clause(t, 6);
    }
    let named = |group: Group| match t.get(6) {
        Some(id) => names.find(group, id).map(|_| 7),
        None => Err(format!("The ID after {} is missing.", t[5].to_uppercase())),
    };
    let end = match keyword(t[5], &["CURVE", "TIMESERIES", "PID"]) {
        Some("CURVE") => named(Group::Curve)?,
        Some("TIMESERIES") => {
            let end = named(Group::Series)?;
            if names.find(Group::Series, t[6]) == Ok(What::Rain) {
                return Err(format!("Time series {} is the rain of a gage, and SWMM does not accept it for controls as well. Use a copy of it.", t[6]));
            }
            end
        }
        Some(_) => {
            let k = t.get(6..9).ok_or("PID needs three numbers: gain, integral time and derivative time.")?;
            k.iter().try_for_each(|w| number(w).map(drop))?;
            9
        }
        None => {
            let v = number(t[5])?;
            if object != "PUMP" && !(0.0..=1.0).contains(&v) {
                return Err("The setting must be between 0 (closed) and 1 (fully open).".into());
            }
            6
        }
    };
    one_clause(t, end)
}

/// Words of a formula have to be defined, and its brackets have to match.
fn formula(text: &str, defined: &Defined) -> Result<(), String> {
    let mut open = 0;
    for c in text.chars() {
        open += i32::from(c == '(') - i32::from(c == ')');
        if open < 0 {
            break;
        }
    }
    if open != 0 {
        return Err("The brackets of the formula do not match.".into());
    }
    let words = text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'));
    for w in words.filter(|w| w.starts_with(|c: char| c.is_alphabetic() || c == '_')) {
        if exactly(w, FUNCTIONS).is_none() && defined.variable(w).is_none() {
            return Err(format!("\"{w}\" is neither a VARIABLE defined above nor a function."));
        }
    }
    Ok(())
}

fn definition(clause: &str, t: &[&str], names: &Names, defined: &mut Defined) -> Result<(), String> {
    let form = || match clause {
        "VARIABLE" => "Write for example VARIABLE Level = NODE N1 DEPTH.",
        _ => "Write for example EXPRESSION Total = A + B, with variables defined above.",
    };
    if t.len() < 4 || t[2] != "=" {
        return Err(form().into());
    }
    if clause == "EXPRESSION" {
        defined.expressions.insert(t[1].to_lowercase());
        return formula(&t[3..].join(" "), defined);
    }
    let known: Vec<&str> = [NODE_VALUES, CONDUIT_VALUES, PUMP_VALUES, TIMES].concat();
    if known.iter().any(|w| w.eq_ignore_ascii_case(t[1])) {
        return Err(format!("\"{}\" has a meaning of its own. Choose another name.", t[1]));
    }
    let (value, _) = variable(t, 3, names)?;
    defined.variables.push((t[1].to_owned(), value));
    Ok(())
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

pub fn rules(text: &str, names: &Names) -> Vec<Problem> {
    let mut out: Vec<Problem> = Vec::new();
    let (mut seen, mut defined) = (HashSet::new(), Defined::default());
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
        if clause == "VARIABLE" || clause == "EXPRESSION" {
            out.extend(definition(clause, &t, names, &mut defined).err().map(|why| Problem::new(i, why)));
            continue;
        }
        if part == Part::None && clause != "RULE" {
            out.push(Problem::new(i, "Begin a rule with RULE and its name."));
            continue;
        }
        let misplaced = |after: &str| Err(format!("{clause} has to come after {after}."));
        let result = match (clause, part) {
            ("RULE", _) => {
                out.extend(incomplete(part, head));
                (part, head) = (Part::Rule, i);
                match t[1..] {
                    [] => Err("The rule needs a name.".into()),
                    [name] if seen.insert(name.to_lowercase()) => Ok(()),
                    [name] => Err(format!("There is already a rule with the name \"{name}\".")),
                    _ => Err("The name of a rule must be one word, without spaces.".into()),
                }
            }
            ("IF", Part::Rule) => {
                part = Part::If;
                premise(&t, names, &defined)
            }
            ("IF", _) => Err("A rule has one IF line. Add conditions with AND or OR.".into()),
            ("AND" | "OR", Part::If) => premise(&t, names, &defined),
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
                match t[1..] {
                    [n] => number(n).map(drop),
                    _ => Err("The priority is one number.".into()),
                }
            }
            _ => misplaced("the actions"),
        };
        out.extend(result.err().map(|why| Problem::new(i, why)));
    }
    out.extend(incomplete(part, head));
    out.sort_by_key(|p| p.line);
    out
}

/// What the number after a comparison means.
fn unit_of(m: &SwmmModel, value: &str) -> String {
    let (length, volume, rain) = if m.is_si() { ("m", "m³", "mm") } else { ("ft", "ft³", "in") };
    let flow = m.options.flow_units.label();
    match value {
        "DEPTH" | "MAXDEPTH" | "FULLDEPTH" => format!("The depth in {length}."),
        "HEAD" => format!("The water level in {length}, as an elevation."),
        "LENGTH" => format!("The length in {length}."),
        "VOLUME" => format!("The volume in {volume}."),
        "INFLOW" | "FLOW" | "FULLFLOW" => format!("The flow in {flow}."),
        "VELOCITY" => format!("The velocity in {length}/s."),
        "INTENSITY" => format!("The rain intensity in {rain}/h."),
        "RAIN" => format!("The rain depth in {rain}."),
        "TIME" => "The time since the start, for example 6 or 6:30.".into(),
        "CLOCKTIME" => "The time of day from 0:00 to 24:00.".into(),
        "TIMEOPEN" | "TIMECLOSED" => "How long the link has been open or closed, for example 0:30.".into(),
        "DATE" => "A date as month/day/year.".into(),
        "DAY" => "The day of the week, 1 is Sunday.".into(),
        "MONTH" => "The month, 1 to 12.".into(),
        "DAYOFYEAR" => "A day as month/day, or 1 to 365.".into(),
        "SETTING" => "A number: 1 is fully open, or the normal speed of a pump.".into(),
        _ => "A number.".into(),
    }
}

/// Words that can follow. `above` are the lines before the one with the cursor.
pub fn next<'a>(m: &SwmmModel, above: impl DoubleEndedIterator<Item = &'a str>, line: &str, names: &Names) -> Next {
    let (t, partial) = before(line);
    let clauses = ["RULE", "IF", "THEN", "ELSE", "PRIORITY"];
    let part = above.rev().find_map(|l| split(l).first().and_then(|w| exactly(w, &clauses))).unwrap_or("");
    let Some(first) = t.first() else {
        let next = Next::words(match part {
            "RULE" => &["IF"],
            "IF" => &["AND", "OR", "THEN"],
            "THEN" => &["AND", "ELSE", "PRIORITY", "RULE"],
            "ELSE" => &["AND", "PRIORITY", "RULE"],
            "PRIORITY" => &["RULE"],
            _ => &["RULE", "VARIABLE", "EXPRESSION"],
        });
        return fitting(next, partial);
    };
    let clause = keyword(first, CLAUSES).unwrap_or("");
    let condition = clause == "IF" || clause == "OR" || (clause == "AND" && part == "IF");
    let ids = |object: &str| {
        let group = match object {
            "NODE" => Group::Node,
            "GAGE" => Group::Gage,
            _ => Group::Link,
        };
        Next::names(names.like(group, partial, |w| wanted(object).is_none_or(|k| k == w)))
    };
    let next = match clause {
        "RULE" if t.len() == 1 => Next::default().hint("A name for the rule, without spaces."),
        "PRIORITY" if t.len() == 1 => Next::default().hint("A number. When two rules disagree, the higher priority counts."),
        "VARIABLE" | "EXPRESSION" if t.len() == 1 => Next::default().hint("A name, without spaces."),
        "VARIABLE" | "EXPRESSION" if t.len() == 2 => Next::words(&["="]),
        "EXPRESSION" => Next::default().hint("A formula of variables that are defined above."),
        _ if condition || clause == "VARIABLE" => {
            // The second object of a comparison starts again after the sign.
            let start = t.iter().rposition(|w| exactly(w, SIGNS).is_some()).map_or(1, |i| i + 1);
            let object = t.get(start).and_then(|w| keyword(w, OBJECTS)).unwrap_or("");
            let value = |at: usize| t.get(at).and_then(|w| keyword(w, values_of(object)));
            let place = t.len() - start + usize::from(object == "SIMULATION" && t.len() > start);
            match place {
                0 if start > 1 && clause != "VARIABLE" => {
                    let known = variable(&t, 1, names).map(|(v, _)| v).unwrap_or_default();
                    let words: &[&str] = if known == "STATUS" { &["ON", "OFF", "OPEN", "CLOSED"] } else { &["NODE", "LINK"] };
                    Next::words(words).hint(if known == "STATUS" { String::new() } else { unit_of(m, known) })
                }
                0 => Next::words(OBJECTS),
                1 => return ids(object),
                2 if object == "GAGE" => Next::words(&["INTENSITY", "6HR_PRECIP"]).hint("Or the rain of the last 1 to 48 hours."),
                2 => Next::words(values_of(object)),
                3 if clause != "VARIABLE" && start == 1 => Next::words(SIGNS).hint(value(t.len() - 1).map(|v| unit_of(m, v)).unwrap_or_default()),
                _ => Next::default(),
            }
        }
        "THEN" | "ELSE" | "AND" => {
            let object = t.get(1).and_then(|w| keyword(w, LINKS)).unwrap_or("");
            let status = t.get(3).is_some_and(|w| keyword(w, &["STATUS"]).is_some());
            match t.len() {
                1 => Next::words(&LINKS[1..]),
                2 => return ids(object),
                3 => Next::words(match object {
                    "CONDUIT" => &["STATUS"],
                    "PUMP" => &["STATUS", "SETTING"],
                    _ => &["SETTING"],
                }),
                4 => Next::words(&["="]),
                5 if status && object == "PUMP" => Next::words(&["ON", "OFF"]),
                5 if status => Next::words(&["OPEN", "CLOSED"]),
                5 => Next::words(&["CURVE", "TIMESERIES", "PID"]).hint(match object {
                    "PUMP" => "Or a number: a relative speed, 1 is the normal speed.",
                    _ => "Or a number: 0 is closed, 1 is fully open.",
                }),
                6 if keyword(t[5], &["CURVE"]).is_some() => return Next::names(names.like(Group::Curve, partial, |_| true)),
                6 if keyword(t[5], &["TIMESERIES"]).is_some() => return Next::names(names.like(Group::Series, partial, |w| w != What::Rain)),
                6..=8 if keyword(t[5], &["PID"]).is_some() => Next::default().hint("Three numbers: gain, integral time and derivative time in minutes."),
                _ => Next::default(),
            }
        }
        _ => Next::default(),
    };
    fitting(next, partial)
}

/// Ready rules to start from. `Err` says what the project lacks.
pub fn templates(m: &SwmmModel, text: &str) -> Vec<(&'static str, Result<String, &'static str>)> {
    let used = |n: &str| text.lines().any(|l| split(l).get(1).is_some_and(|w| w.eq_ignore_ascii_case(n)));
    let mut free = (1..).map(|n| format!("R{n}")).filter(|n| !used(n));
    let (name, second) = (free.next().unwrap_or_default(), free.next().unwrap_or_default());
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let depth = |id: &str| {
        let storage = m.storages.iter().find(|n| n.id == id).map(|n| n.max_depth);
        let full = storage.or(m.junctions.iter().find(|n| n.id == id).map(|n| n.max_depth)).filter(|d| *d > 0.0);
        full.unwrap_or(if m.is_si() { 2.0 } else { 6.0 })
    };
    let pump = m.pumps.first().ok_or("The project has no pump.");
    let gate = m.orifices.first().map(|o| ("ORIFICE", &o.id, &o.from)).or(m.weirs.first().map(|w| ("WEIR", &w.id, &w.from)));
    let gate = gate.ok_or("The project has no orifice or weir.");
    vec![
        ("Pump by the depth of a node", pump.map(|p| {
            let (on, off) = (round(depth(&p.from) * 0.5), round(depth(&p.from) * 0.15));
            format!("RULE {name}\nIF NODE {0} DEPTH > {on}\nTHEN PUMP {1} STATUS = ON\n\nRULE {second}\nIF NODE {0} DEPTH < {off}\nTHEN PUMP {1} STATUS = OFF", p.from, p.id)
        })),
        ("Gate by the depth of a node", gate.map(|(object, id, start)| {
            format!("RULE {name}\nIF NODE {start} DEPTH > {}\nTHEN {object} {id} SETTING = 1\nELSE {object} {id} SETTING = 0.5", round(depth(start) * 0.5))
        })),
        ("Pump only at night", pump.map(|p| {
            format!("RULE {name}\nIF SIMULATION CLOCKTIME >= 22:00\nOR SIMULATION CLOCKTIME < 6:00\nTHEN PUMP {0} STATUS = ON\nELSE PUMP {0} STATUS = OFF", p.id)
        })),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::properties::tests::SWMM;

    fn model() -> SwmmModel {
        uyuflow_core::swmm::inp::parse(SWMM).model
    }

    /// The checks and the engine have to give the same answer.
    fn agree(m: &SwmmModel, text: &str) {
        let mut m = m.clone();
        let found = rules(text, &Names::swmm(&m));
        *crate::properties::sections::section_mut(&mut m, "CONTROLS") = text.lines().map(String::from).collect();
        let ran = uyuflow_core::swmm::engine::SwmmEngine::run(&m);
        assert_eq!(!found.iter().any(|p| p.serious), ran.is_ok(), "{text}\n{found:?}\n{:?}", ran.err());
    }

    #[test]
    fn templates_run_in_the_engine() {
        let m = model();
        for (_, text) in templates(&m, "RULE r1") {
            let text = text.unwrap();
            assert!(text.starts_with("RULE R2"));
            assert_eq!(rules(&text, &Names::swmm(&m)), [], "{text}");
            agree(&m, &text);
        }
    }

    #[test]
    fn the_engine_agrees_with_the_checks() {
        let m = model();
        let (p, o, n, c) = (&m.pumps[0].id, &m.orifices[0].id, &m.junctions[0].id, &m.conduits[0].id);
        let (g, s) = (&m.rain_gages[0].id, &m.time_series[0].id);
        let on = format!("THEN PUMP {p} STATUS = ON");
        for body in [
            format!("IF NODE {} DEPTH > 1\n{on}", n.to_lowercase()),
            format!("IF NODE {n} DEPTH > NODE {} DEPTH\n{on}\nPRIORITY 3", m.junctions[1].id),
            format!("IF LINK {c} VELOCITY >= 1\nAND LINK {p} TIMEOPEN > 0:30\nTHEN ORIFICE {o} SETTING = 0.4\nELSE CONDUIT {c} STATUS = OPEN"),
            format!("IF GAGE {g} 6HR_PRECIP > 1\n{on}"),
            format!("IF GAGE {g} 72HR_PRECIP > 1\n{on}"),
            format!("IF SIMULATION DAYOFYEAR > 3/15\nTHEN PUMP {p} SETTING = TIMESERIES {s}"),
            format!("IF SIMULATION DAYOFYEAR > 3/15\nTHEN PUMP {p} SETTING = TIMESERIES {}", m.time_series[1].id),
            format!("IF SIMULATION MONTH > 13\n{on}"),
            format!("IF SIMULATION DATE = 12/05/2026\n{on}"),
            format!("IF NODE {n} LEVEL > 1\n{on}"),
            format!("IF NODE {n} DEPTH>1\n{on}"),
            format!("IF NODE {n} DEPTH > high\n{on}"),
            format!("IF NODE {n} DEPTH > 1\nTHEN ORIFICE {o} SETTING = 1.4"),
            format!("IF NODE {n} DEPTH > 1\nTHEN ORIFICE {o} STATUS = OPEN"),
            format!("IF NODE {n} DEPTH > 1\nTHEN PUMP {c} STATUS = ON"),
            format!("IF NODE {n} DEPTH > 1\nTHEN ORIFICE {o} SETTING = PID 0.1 0.5"),
            format!("IF NODE {n} DEPTH > 1\nTHEN ORIFICE {o} SETTING = PID 0.1 0.5 0"),
            format!("IF NODE {n} DEPTH > 1\nTHEN PUMP {p} SETTING = CURVE nothing"),
            format!("IF NODE {n} DEPTH > 1 {on}"),
            format!("IF NODE {n} DEPTH > 1\nOR NODE {n} HEAD > 5\nPRIORITY 1"),
        ] {
            agree(&m, &format!("RULE 1\n{body}"));
        }
        let defined = format!("VARIABLE A = NODE {n} DEPTH\nVARIABLE B = LINK {c} FLOW\nEXPRESSION S = (A + 2) * abs(B)\nRULE 1\n");
        agree(&m, &format!("{defined}IF A > 1\nOR S > 3\n{on}"));
        agree(&m, &format!("{defined}IF X > 1\n{on}"));
        agree(&m, &format!("EXPRESSION S = A + 1\nRULE 1\nIF S > 1\n{on}"));
        agree(&m, &format!("RULE 1\nIF NODE {n} DEPTH > 1\n{on}\nRULE 1\nIF NODE {n} DEPTH > 1\n{on}"));
    }

    #[test]
    fn the_next_words_fit() {
        let m = model();
        let names = Names::swmm(&m);
        let (p, n) = (&m.pumps[0].id, &m.junctions[0].id);
        let after = |above: &[&str], line: &str| next(&m, above.iter().copied(), line, &names);
        assert_eq!(after(&[], "").words[0], "RULE");
        assert_eq!(after(&["RULE 1"], "").words, ["IF"]);
        assert_eq!(after(&["RULE 1"], &format!("IF NODE {n} ")).words, NODE_VALUES);
        assert!(after(&["RULE 1"], &format!("IF NODE {n} DEPTH > ")).hint.contains("depth in"));
        assert_eq!(after(&["RULE 1"], "IF SIMULATION ").words, TIMES);
        assert_eq!(after(&["RULE 1"], "IF SIMULATION TIME ").words, SIGNS);
        assert_eq!(after(&["RULE 1", "IF NODE N DEPTH > 1"], "THEN PUMP ").words[0], *p);
        assert_eq!(after(&["RULE 1", "IF NODE N DEPTH > 1"], &format!("THEN PUMP {p} STATUS = o")).words, ["ON", "OFF"]);
    }
}
