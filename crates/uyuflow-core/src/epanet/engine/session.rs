//! A network kept open in the solver, for analyses that solve it many times.

use super::*;
use crate::epanet::model::DemandModel;

/// Hydraulics of one network that can be solved again with other demands, link states or demand
/// model without parsing it anew. Nothing is saved to disk and the source model is not touched.
/// Element indexes are those of `node_ids` and `link_ids`; values are in project units.
///
/// The order of calls is `init`, then `solve` and `advance` in turn. `solve` may be repeated
/// before `advance` to try other states at the same instant.
pub struct HydraulicSession {
    p: Project,
    /// Holds the solver's files until the project is closed.
    _dir: tempfile::TempDir,
    pub node_ids: Vec<String>,
    pub link_ids: Vec<String>,
    node_index: HashMap<String, usize>,
    link_index: HashMap<String, usize>,
    kinds: Vec<c_int>,
}

/// Outcome of one hydraulic solution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Solved {
    pub time: i64,
    /// EPANET warning code; 0 when there is none.
    pub warning: i32,
}

impl Solved {
    /// The solution did not converge, so its values are not a hydraulic balance.
    pub fn unbalanced(self) -> bool {
        matches!(self.warning, 1 | 2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PumpState {
    Running,
    Off,
    /// The required head is above what the pump can deliver.
    CannotDeliverHead,
    /// The flow is beyond the end of the pump curve.
    BeyondCurve,
}

/// Link states at one instant, to undo what a trial solution switched.
#[derive(Debug, Clone)]
pub struct LinkStates(Vec<(f64, f64)>);

// Raw solver states reported by EN_PUMP_STATE.
const XHEAD: i32 = 0;
const CLOSED: i32 = 2;
const OPEN: i32 = 3;
const ACTIVE: i32 = 4;
const XFLOW: i32 = 5;

impl HydraulicSession {
    pub fn open(model: &EpanetModel) -> Result<Self, SimulationError> {
        let io = |e: std::io::Error| SimulationError::new(0, format!("Could not write the solver input: {e}"));
        let dir = tempfile::Builder::new().prefix("uyuflow-epanet-").tempdir().map_err(io)?;
        let inp = dir.path().join("network.inp");
        std::fs::write(&inp, inp::write_for_engine(model)).map_err(io)?;
        let mut p = Project::create()?;
        let rpt = dir.path().join("network.rpt");
        if let Err(e) = p.open(&inp, &rpt, &dir.path().join("network.out")) {
            p.close();
            let report = std::fs::read(&rpt).map(|b| tidy_report(&decode_text(&b))).unwrap_or_default();
            return Err(SimulationError { report, ..e });
        }
        // SAFETY: valid project handle, here and in every call below.
        unsafe {
            en::EN_setstatusreport(p.ph, en::EN_NO_REPORT);
            check("The hydraulic solver could not start", en::EN_openH(p.ph))?;
        }
        let node_ids = p.ids(p.count(en::EN_NODECOUNT), en::EN_getnodeid);
        let link_ids = p.ids(p.count(en::EN_LINKCOUNT), en::EN_getlinkid);
        let index = |ids: &[String]| ids.iter().cloned().zip(0..).collect::<HashMap<_, _>>();
        let kinds = (1..=link_ids.len() as c_int)
            .map(|i| {
                let mut t: c_int = 0;
                // SAFETY: as above, with a valid out-pointer.
                unsafe { en::EN_getlinktype(p.ph, i, &mut t) };
                t
            })
            .collect();
        Ok(Self { node_index: index(&node_ids), link_index: index(&link_ids), p, _dir: dir, node_ids, link_ids, kinds })
    }

    pub fn node(&self, id: &str) -> Option<usize> {
        self.node_index.get(id).copied()
    }

    pub fn link(&self, id: &str) -> Option<usize> {
        self.link_index.get(id).copied()
    }

    /// Back to 0:00 with initial tank levels, link states and flow estimates.
    pub fn init(&mut self) -> Result<(), SimulationError> {
        // SAFETY: as above.
        check("The hydraulic solver could not start", unsafe {
            en::EN_initH(self.p.ph, en::EN_NOSAVE + en::EN_INITFLOW)
        })?;
        Ok(())
    }

    /// Sets the end of the simulation in seconds; a solution always falls exactly on it.
    pub fn set_end(&mut self, seconds: i64) -> Result<(), SimulationError> {
        let t = c_long::try_from(seconds)
            .map_err(|_| SimulationError::new(213, format!("{seconds} s is not a usable simulation length")))?;
        // SAFETY: as above.
        check("The simulation length was refused", unsafe { en::EN_settimeparam(self.p.ph, en::EN_DURATION, t) })?;
        Ok(())
    }

    /// Solves the network at the current instant.
    pub fn solve(&mut self) -> Result<Solved, SimulationError> {
        let mut now: c_long = 0;
        // SAFETY: as above, with a valid out-pointer.
        let code = unsafe { en::EN_runH(self.p.ph, &mut now) };
        let time = i64::from(now);
        check(&format!("The hydraulic solution failed at {}", format_clock(time)), code)?;
        Ok(Solved { time, warning: code })
    }

    /// Moves tank levels and time on to the next event and returns the step in seconds, 0 at the end.
    pub fn advance(&mut self) -> Result<i64, SimulationError> {
        let mut step: c_long = 0;
        // SAFETY: as above, with a valid out-pointer.
        check("The hydraulic solution failed", unsafe { en::EN_nextH(self.p.ph, &mut step) })?;
        Ok(i64::from(step))
    }

    /// Base demand of a junction's demand category, counted from 0.
    pub fn set_base_demand(&mut self, node: usize, category: usize, base: f64) -> Result<(), SimulationError> {
        // SAFETY: as above; bad indexes return an error code.
        check("The demand could not be set", unsafe {
            en::EN_setbasedemand(self.p.ph, node as c_int + 1, category as c_int + 1, base)
        })?;
        Ok(())
    }

    /// Pressures in the project's pressure unit; they are ignored by the demand-driven model.
    pub fn set_demand_model(
        &mut self, model: DemandModel, minimum: f64, required: f64, exponent: f64,
    ) -> Result<(), SimulationError> {
        let kind = if model == DemandModel::Pda { en::EN_PDA } else { en::EN_DDA };
        // SAFETY: as above.
        check("The demand model was refused", unsafe {
            en::EN_setdemandmodel(self.p.ph, kind, minimum, required, exponent)
        })?;
        Ok(())
    }

    /// Whether a pipe, pump or valve is open when `init` starts the simulation. Check valves refuse.
    pub fn set_initially_open(&mut self, link: usize, open: bool) -> Result<(), SimulationError> {
        self.set_link(link, en::EN_INITSTATUS, f64::from(open))
    }

    /// Diameter of a pipe or valve in project units; its minor loss coefficient is kept.
    pub fn set_diameter(&mut self, link: usize, diameter: f64) -> Result<(), SimulationError> {
        self.set_link(link, en::EN_DIAMETER, diameter)
    }

    pub fn set_roughness(&mut self, link: usize, roughness: f64) -> Result<(), SimulationError> {
        self.set_link(link, en::EN_ROUGHNESS, roughness)
    }

    fn set_link(&mut self, link: usize, property: c_int, value: f64) -> Result<(), SimulationError> {
        // SAFETY: as above; bad indexes return an error code.
        check("The link state could not be set", unsafe {
            en::EN_setlinkvalue(self.p.ph, link as c_int + 1, property, value)
        })?;
        Ok(())
    }

    pub fn link_states(&self) -> LinkStates {
        let of = |i| (self.p.link(i, en::EN_PUMP_STATE), self.p.link(i, en::EN_SETTING));
        LinkStates((0..self.link_ids.len()).map(of).collect())
    }

    /// Puts pumps, pipes and valves back to `states`, so that a trial solution does not start from
    /// what an earlier one switched.
    pub fn restore(&mut self, states: &LinkStates) -> Result<(), SimulationError> {
        for (i, &(raw, setting)) in states.0.iter().enumerate() {
            let raw = raw as i32;
            // A temporarily closed pipe or pump is an open one that the solver may reopen.
            let open = f64::from(raw != CLOSED);
            match self.kinds[i] {
                en::EN_CVPIPE => {}
                en::EN_PIPE => self.set_link(i, en::EN_STATUS, open)?,
                en::EN_PUMP => {
                    self.set_link(i, en::EN_STATUS, open)?;
                    if raw != CLOSED {
                        self.set_link(i, en::EN_SETTING, setting)?;
                    }
                }
                // Fixed open or closed: the solver keeps no setting for the valve.
                kind if matches!(raw, CLOSED | OPEN) && (setting == 0.0 || kind == en::EN_GPV) => {
                    self.set_link(i, en::EN_STATUS, open)?;
                }
                en::EN_GPV => {}
                _ => {
                    self.set_link(i, en::EN_STATUS, 1.0)?;
                    self.set_link(i, en::EN_SETTING, setting)?;
                }
            }
        }
        Ok(())
    }

    pub fn pressure(&self, node: usize) -> f64 {
        self.p.node(node, en::EN_PRESSURE)
    }

    pub fn head(&self, node: usize) -> f64 {
        self.p.node(node, en::EN_HEAD)
    }

    /// Consumer demand asked for, without emitter and leakage flow.
    pub fn full_demand(&self, node: usize) -> f64 {
        self.p.node(node, en::EN_FULLDEMAND)
    }

    /// Part of the full demand that is not delivered (pressure-driven model only).
    pub fn demand_deficit(&self, node: usize) -> f64 {
        self.p.node(node, en::EN_DEMANDDEFICIT)
    }

    pub fn flow(&self, link: usize) -> f64 {
        self.p.link(link, en::EN_FLOW)
    }

    pub fn velocity(&self, link: usize) -> f64 {
        self.p.link(link, en::EN_VELOCITY)
    }

    /// Not shut by its status, a control or a rule; a link closed only by its own hydraulics counts
    /// as open.
    pub fn is_open(&self, link: usize) -> bool {
        self.p.link(link, en::EN_PUMP_STATE) as i32 != CLOSED
    }

    /// A control valve that holds its pressure or flow setting at the moment.
    pub fn is_active(&self, link: usize) -> bool {
        self.p.link(link, en::EN_PUMP_STATE) as i32 == ACTIVE
    }

    pub fn is_pump(&self, link: usize) -> bool {
        self.kinds[link] == en::EN_PUMP
    }

    pub fn is_check_valve(&self, link: usize) -> bool {
        self.kinds[link] == en::EN_CVPIPE
    }

    pub fn pump_state(&self, link: usize) -> PumpState {
        match self.p.link(link, en::EN_PUMP_STATE) as i32 {
            XHEAD => PumpState::CannotDeliverHead,
            XFLOW => PumpState::BeyondCurve,
            s if s <= CLOSED => PumpState::Off,
            _ => PumpState::Running,
        }
    }
}
