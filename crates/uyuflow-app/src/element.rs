//! One naming of network elements for both engines.

use openbridge_egui::Icon;
use uyuflow_core::epanet::model::{ElementKind, ElementRef};
use uyuflow_core::swmm::model::{SwmmElementKind, SwmmElementRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Junction,
    Reservoir,
    Tank,
    Pipe,
    Pump,
    Valve,
    Label,
    Manhole,
    Outfall,
    Storage,
    Divider,
    Conduit,
    SwmmPump,
    Orifice,
    Weir,
    Outlet,
    Subcatchment,
    RainGage,
}

use Kind::*;

impl Kind {
    pub const EPANET: &'static [Kind] = &[Junction, Reservoir, Tank, Pipe, Pump, Valve, Label];
    pub const SWMM: &'static [Kind] =
        &[Manhole, Outfall, Storage, Divider, Conduit, SwmmPump, Orifice, Weir, Outlet, Subcatchment, RainGage];

    pub const fn name(self) -> &'static str {
        match self {
            Junction => "Junction",
            Reservoir => "Reservoir",
            Tank => "Tank",
            Pipe => "Pipe",
            Pump | SwmmPump => "Pump",
            Valve => "Valve",
            Label => "Label",
            Manhole => "Manhole",
            Outfall => "Outfall",
            Storage => "Storage unit",
            Divider => "Flow divider",
            Conduit => "Conduit",
            Orifice => "Orifice",
            Weir => "Weir",
            Outlet => "Outlet",
            Subcatchment => "Subcatchment",
            RainGage => "Rain gage",
        }
    }

    pub const fn plural(self) -> &'static str {
        match self {
            Junction => "Junctions",
            Reservoir => "Reservoirs",
            Tank => "Tanks",
            Pipe => "Pipes",
            Pump | SwmmPump => "Pumps",
            Valve => "Valves",
            Label => "Labels",
            Manhole => "Manholes",
            Outfall => "Outfalls",
            Storage => "Storage units",
            Divider => "Flow dividers",
            Conduit => "Conduits",
            Orifice => "Orifices",
            Weir => "Weirs",
            Outlet => "Outlets",
            Subcatchment => "Subcatchments",
            RainGage => "Rain gages",
        }
    }

    pub const fn icon(self) -> Icon {
        match self {
            Junction => Icon::PIPE_THREEWAY,
            Reservoir => Icon::WATER,
            Tank | Storage => Icon::TANK,
            Pipe => Icon::PIPE_STRAIGHT,
            Conduit => Icon::PIPE_DIRECTION,
            Pump | SwmmPump => Icon::PUMP_ON_HORIZONTAL,
            Valve | Orifice | Weir | Outlet => Icon::TWOWAY_ANALOG_OPEN,
            Label => Icon::LABEL,
            Manhole | Divider => Icon::PIPE_CORNER,
            Outfall => Icon::PIPE_END_POINT,
            Subcatchment => Icon::CHART_CONTOUR_LABEL,
            RainGage => Icon::RAIN,
        }
    }

    pub const fn is_node(self) -> bool {
        matches!(self, Junction | Reservoir | Tank | Manhole | Outfall | Storage | Divider)
    }

    pub const fn is_link(self) -> bool {
        matches!(self, Pipe | Pump | Valve | Conduit | SwmmPump | Orifice | Weir | Outlet)
    }

    pub const fn epanet(self) -> Option<ElementKind> {
        Some(match self {
            Junction => ElementKind::Junction,
            Reservoir => ElementKind::Reservoir,
            Tank => ElementKind::Tank,
            Pipe => ElementKind::Pipe,
            Pump => ElementKind::Pump,
            Valve => ElementKind::Valve,
            Label => ElementKind::Label,
            _ => return None,
        })
    }

    pub const fn swmm(self) -> Option<SwmmElementKind> {
        Some(match self {
            Manhole => SwmmElementKind::Junction,
            Outfall => SwmmElementKind::Outfall,
            Storage => SwmmElementKind::Storage,
            Divider => SwmmElementKind::Divider,
            Conduit => SwmmElementKind::Conduit,
            SwmmPump => SwmmElementKind::Pump,
            Orifice => SwmmElementKind::Orifice,
            Weir => SwmmElementKind::Weir,
            Outlet => SwmmElementKind::Outlet,
            Subcatchment => SwmmElementKind::Subcatchment,
            RainGage => SwmmElementKind::RainGage,
            _ => return None,
        })
    }
}

impl From<ElementKind> for Kind {
    fn from(k: ElementKind) -> Self {
        *Self::EPANET.iter().find(|x| x.epanet() == Some(k)).expect("every EPANET kind is listed")
    }
}

impl From<SwmmElementKind> for Kind {
    fn from(k: SwmmElementKind) -> Self {
        *Self::SWMM.iter().find(|x| x.swmm() == Some(k)).expect("every SWMM kind is listed")
    }
}

/// Identifies one element. For labels the ID is the label's key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Element {
    pub kind: Kind,
    pub id: String,
}

impl Element {
    pub fn new(kind: Kind, id: impl Into<String>) -> Self {
        Self { kind, id: id.into() }
    }

    pub fn title(&self) -> String {
        if self.kind == Label { "Label".into() } else { format!("{} {}", self.kind.name(), self.id) }
    }

    /// `pipe P-12`, for the middle of a sentence.
    pub fn phrase(&self) -> String {
        let kind = self.kind.name().to_lowercase();
        if self.kind == Label { kind } else { format!("{kind} {}", self.id) }
    }

    pub fn epanet(&self) -> Option<ElementRef> {
        self.kind.epanet().map(|k| ElementRef::new(k, self.id.clone()))
    }

    pub fn swmm(&self) -> Option<SwmmElementRef> {
        self.kind.swmm().map(|k| SwmmElementRef::new(k, self.id.clone()))
    }
}

impl From<&ElementRef> for Element {
    fn from(r: &ElementRef) -> Self {
        Self::new(r.kind.into(), r.id.clone())
    }
}

impl From<&SwmmElementRef> for Element {
    fn from(r: &SwmmElementRef) -> Self {
        Self::new(r.kind.into(), r.id.clone())
    }
}
