//! Names of the elements that controls refer to, and the words of a line.

use std::collections::{HashMap, HashSet};

use uyuflow_core::epanet::model::{EpanetModel, PipeStatus, ValveType};
use uyuflow_core::swmm::model::{RainSource, SwmmModel};

use crate::document::Model;
use crate::properties::sections::split;

/// A mistake in line `line`, counted from zero. A `serious` one keeps the simulation from starting.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Problem {
    pub line: usize,
    pub text: String,
    pub serious: bool,
}

impl Problem {
    pub fn new(line: usize, text: impl Into<String>) -> Self {
        Self { line, text: text.into(), serious: true }
    }

    pub fn remark(line: usize, text: impl Into<String>) -> Self {
        Self { line, text: text.into(), serious: false }
    }
}

/// Words that can follow in a line, and what else can stand there.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Next {
    pub words: Vec<String>,
    pub hint: String,
}

impl Next {
    pub fn words(words: &[&str]) -> Self {
        Self { words: words.iter().map(|w| (*w).to_owned()).collect(), hint: String::new() }
    }

    pub fn names(words: Vec<String>) -> Self {
        Self { words, hint: String::new() }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Node,
    Link,
    Gage,
    Curve,
    Series,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// Junction of EPANET, or any node of SWMM.
    Node,
    Reservoir,
    Tank,
    Pipe,
    CheckValve,
    Pump,
    Valve(ValveType),
    Conduit,
    Orifice,
    Weir,
    Outlet,
    /// Time series of a rain gage, which SWMM accepts for nothing else.
    Rain,
    Other,
}

impl What {
    fn name(self) -> &'static str {
        match self {
            What::Node => "a node",
            What::Reservoir => "a reservoir",
            What::Tank => "a tank",
            What::Pipe => "a pipe",
            What::CheckValve => "a pipe with a check valve",
            What::Pump => "a pump",
            What::Valve(_) => "a valve",
            What::Conduit => "a conduit",
            What::Orifice => "an orifice",
            What::Weir => "a weir",
            What::Outlet => "an outlet",
            What::Rain | What::Other => "something else",
        }
    }
}

#[derive(Default)]
pub struct Names {
    all: Vec<(Group, String, What)>,
    index: HashMap<(Group, String), usize>,
    /// SWMM does not tell upper from lower case.
    ignore_case: bool,
}

impl Names {
    pub fn of(model: &Model) -> Self {
        match model {
            Model::Epanet(m) => Self::epanet(m),
            Model::Swmm(m) => Self::swmm(m),
        }
    }

    pub fn epanet(m: &EpanetModel) -> Self {
        let mut out = Self::default();
        m.junctions.iter().for_each(|n| out.add(Group::Node, &n.id, What::Node));
        m.reservoirs.iter().for_each(|n| out.add(Group::Node, &n.id, What::Reservoir));
        m.tanks.iter().for_each(|n| out.add(Group::Node, &n.id, What::Tank));
        m.pumps.iter().for_each(|l| out.add(Group::Link, &l.id, What::Pump));
        m.valves.iter().for_each(|l| out.add(Group::Link, &l.id, What::Valve(l.kind)));
        for l in &m.pipes {
            out.add(Group::Link, &l.id, if l.status == PipeStatus::CheckValve { What::CheckValve } else { What::Pipe });
        }
        out
    }

    pub fn swmm(m: &SwmmModel) -> Self {
        let mut out = Self { ignore_case: true, ..Self::default() };
        m.storages.iter().for_each(|n| out.add(Group::Node, &n.id, What::Node));
        m.junctions.iter().for_each(|n| out.add(Group::Node, &n.id, What::Node));
        m.dividers.iter().for_each(|n| out.add(Group::Node, &n.id, What::Node));
        m.outfalls.iter().for_each(|n| out.add(Group::Node, &n.id, What::Node));
        m.pumps.iter().for_each(|l| out.add(Group::Link, &l.id, What::Pump));
        m.orifices.iter().for_each(|l| out.add(Group::Link, &l.id, What::Orifice));
        m.weirs.iter().for_each(|l| out.add(Group::Link, &l.id, What::Weir));
        m.outlets.iter().for_each(|l| out.add(Group::Link, &l.id, What::Outlet));
        m.conduits.iter().for_each(|l| out.add(Group::Link, &l.id, What::Conduit));
        m.rain_gages.iter().for_each(|g| out.add(Group::Gage, &g.id, What::Other));
        m.curves.iter().for_each(|c| out.add(Group::Curve, &c.id, What::Other));
        let rain: HashSet<String> = rain_series(m).map(str::to_lowercase).collect();
        for t in &m.time_series {
            out.add(Group::Series, &t.id, if rain.contains(&t.id.to_lowercase()) { What::Rain } else { What::Other });
        }
        out
    }

    fn key(&self, id: &str) -> String {
        if self.ignore_case { id.to_lowercase() } else { id.to_owned() }
    }

    fn add(&mut self, group: Group, id: &str, what: What) {
        self.index.insert((group, self.key(id)), self.all.len());
        self.all.push((group, id.to_owned(), what));
    }

    pub fn find(&self, group: Group, id: &str) -> Result<What, String> {
        if let Some(i) = self.index.get(&(group, self.key(id))) {
            return Ok(self.all[*i].2);
        }
        let what = match group {
            Group::Node => "node",
            Group::Link => "link",
            Group::Gage => "rain gage",
            Group::Curve => "curve",
            Group::Series => "time series",
        };
        let close = self.all.iter().find(|(g, n, _)| *g == group && n.eq_ignore_ascii_case(id));
        let close = close.map(|(_, n, _)| format!(" There is \"{n}\", and upper and lower case count.")).unwrap_or_default();
        Err(format!("There is no {what} with the ID \"{id}\".{close}"))
    }

    /// Looks for a link that the object word of a rule allows. `None` allows every link.
    pub fn link(&self, id: &str, wanted: Option<What>) -> Result<What, String> {
        let found = self.find(Group::Link, id)?;
        match wanted {
            Some(w) if std::mem::discriminant(&w) != std::mem::discriminant(&found) => {
                Err(format!("\"{id}\" is {}, not {}.", found.name(), w.name()))
            }
            _ => Ok(found),
        }
    }

    /// Names that begin with `start`, then those that contain it.
    pub fn like(&self, group: Group, start: &str, fits: impl Fn(What) -> bool) -> Vec<String> {
        const MOST: usize = 12;
        let start = start.to_lowercase();
        let (mut first, mut second) = (Vec::new(), Vec::new());
        for (g, name, what) in &self.all {
            if *g != group || !fits(*what) {
                continue;
            }
            match name.to_lowercase().find(&start) {
                Some(0) => first.push(name),
                Some(_) if second.len() < MOST => second.push(name),
                _ => {}
            }
            if first.len() == MOST {
                break;
            }
        }
        first.into_iter().chain(second).take(MOST).cloned().collect()
    }
}

/// Time series of the rain gages that a subcatchment uses. The engine does not look at the other gages.
fn rain_series(m: &SwmmModel) -> impl Iterator<Item = &str> {
    let used: HashSet<String> = m.subcatchments.iter().map(|s| s.rain_gage.to_lowercase()).collect();
    m.rain_gages.iter().filter(move |g| used.contains(&g.id.to_lowercase())).filter_map(|g| match &g.source {
        RainSource::TimeSeries(t) => Some(t.as_str()),
        RainSource::File { .. } => None,
    })
}

/// First of the `words` that `text` begins with, as both engines read their keywords.
pub fn keyword(text: &str, words: &[&'static str]) -> Option<&'static str> {
    words.iter().copied().find(|w| text.get(..w.len()).is_some_and(|t| t.eq_ignore_ascii_case(w)))
}

/// The word in upper case when it is exactly one of `words`.
pub fn exactly(text: &str, words: &[&'static str]) -> Option<&'static str> {
    words.iter().copied().find(|w| w.eq_ignore_ascii_case(text))
}

pub fn list(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// The words before the cursor and the one it is in, up to the cursor.
pub fn before(line: &str) -> (Vec<&str>, &str) {
    let mut words = split(line);
    let open = line.chars().next_back().is_some_and(|c| !c.is_whitespace());
    let partial = if open { words.pop().unwrap_or_default() } else { "" };
    (words, partial)
}

/// Words that fit to what was typed so far. All of them when it is already complete.
pub fn fitting(next: Next, partial: &str) -> Next {
    let start = partial.to_lowercase();
    let words = next.words.into_iter().filter(|w| w.to_lowercase().contains(&start) && !w.eq_ignore_ascii_case(partial));
    Next { words: words.collect(), hint: next.hint }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_at_the_cursor() {
        assert_eq!(before("LINK P"), (vec!["LINK"], "P"));
        assert_eq!(before("LINK P1 "), (vec!["LINK", "P1"], ""));
        assert_eq!(before(""), (vec![], ""));
        assert_eq!(keyword("Closed", &["OPEN", "CLOSED"]), Some("CLOSED"));
        assert_eq!(keyword("CLOCKTIME", &["TIME", "CLOCKTIME"]), Some("CLOCKTIME"));
        assert_eq!(list(&["A", "B", "C"]), "A, B or C");
    }

    #[test]
    fn a_wrong_case_is_explained() {
        let names = Names { all: vec![(Group::Link, "P1".into(), What::Pump)], ..Names::default() };
        assert!(names.find(Group::Link, "p1").unwrap_err().contains("There is \"P1\""));
    }
}
