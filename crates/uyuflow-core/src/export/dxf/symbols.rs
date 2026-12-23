//! Symbol blocks, drawn in millimetres of paper around their insertion point, and layers.

use super::writer::Layer;

pub(super) enum Prim {
    Circle(f64, f64, f64),
    /// Polyline and whether it is closed.
    Line(&'static [(f64, f64)], bool),
    Fill([(f64, f64); 3]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Block {
    Junction,
    Reservoir,
    Tank,
    Pump,
    Valve,
    Manhole,
    Outfall,
    Storage,
    Divider,
    Orifice,
    Weir,
    Outlet,
    RainGage,
    Flow,
    North,
    Hydrant,
    IsolationValve,
}

impl Block {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Junction => "UYU_JUNCTION",
            Self::Reservoir => "UYU_RESERVOIR",
            Self::Tank => "UYU_TANK",
            Self::Pump => "UYU_PUMP",
            Self::Valve => "UYU_VALVE",
            Self::Manhole => "UYU_MANHOLE",
            Self::Outfall => "UYU_OUTFALL",
            Self::Storage => "UYU_STORAGE",
            Self::Divider => "UYU_DIVIDER",
            Self::Orifice => "UYU_ORIFICE",
            Self::Weir => "UYU_WEIR",
            Self::Outlet => "UYU_OUTLET",
            Self::RainGage => "UYU_RAINGAGE",
            Self::Flow => "UYU_FLOW",
            Self::North => "UYU_NORTH",
            Self::Hydrant => "UYU_HYDRANT",
            Self::IsolationValve => "UYU_ISOLATION_VALVE",
        }
    }

    /// Name in the legend.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Junction => "Junction",
            Self::Reservoir => "Reservoir",
            Self::Tank => "Tank",
            Self::Pump => "Pump",
            Self::Valve => "Valve, with type",
            Self::Manhole => "Manhole",
            Self::Outfall => "Outfall",
            Self::Storage => "Storage unit or wet well",
            Self::Divider => "Flow divider",
            Self::Orifice => "Orifice",
            Self::Weir => "Weir",
            Self::Outlet => "Outlet with rating curve",
            Self::RainGage => "Rain gage",
            Self::Flow => "Flow direction",
            Self::North => "North",
            Self::Hydrant => "Hydrant, proposed",
            Self::IsolationValve => "Isolation valve, proposed",
        }
    }

    /// Distance from the insertion point that labels keep clear, mm.
    pub const fn radius(self) -> f64 {
        match self {
            Self::Junction => 0.7,
            Self::Manhole => 1.0,
            Self::Flow | Self::IsolationValve => 1.1,
            Self::Hydrant => 1.2,
            Self::North => 10.0,
            Self::Reservoir | Self::Storage | Self::Tank => 2.5,
            _ => 2.0,
        }
    }

    pub fn shape(self) -> &'static [Prim] {
        use Prim::{Circle, Fill, Line};
        match self {
            Self::Junction => &[Circle(0.0, 0.0, 0.7)],
            Self::Reservoir => &[
                Line(&[(-2.5, -1.7), (2.5, -1.7), (2.5, 1.7), (-2.5, 1.7)], true),
                Line(&[(-2.5, 0.6), (2.5, 0.6)], false),
                Fill([(-0.7, 1.5), (0.7, 1.5), (0.0, 0.6)]),
            ],
            Self::Tank => &[Circle(0.0, 0.0, 2.2), Circle(0.0, 0.0, 1.5)],
            Self::Pump => &[Circle(0.0, 0.0, 1.9), Fill([(-0.95, 1.64), (-0.95, -1.64), (1.9, 0.0)])],
            Self::Valve => &[Line(&[(-1.9, -1.1), (-1.9, 1.1), (1.9, -1.1), (1.9, 1.1)], true)],
            Self::Manhole => &[Circle(0.0, 0.0, 1.0), Circle(0.0, 0.0, 0.2)],
            Self::Outfall => {
                &[Line(&[(-1.9, 1.3), (1.9, 1.3), (0.0, -1.9)], true), Line(&[(-1.9, -1.9), (1.9, -1.9)], false)]
            }
            Self::Storage => &[
                Line(&[(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)], true),
                Line(&[(-2.0, 0.8), (2.0, 0.8)], false),
            ],
            Self::Divider => &[Line(&[(-1.8, 0.0), (0.0, -1.8), (1.8, 0.0), (0.0, 1.8)], true)],
            Self::Orifice => &[
                Circle(0.0, 0.0, 1.0),
                Line(&[(0.0, 1.0), (0.0, 1.9)], false),
                Line(&[(0.0, -1.0), (0.0, -1.9)], false),
            ],
            Self::Weir => &[Line(
                &[(-1.9, 1.2), (-1.9, -1.2), (1.9, -1.2), (1.9, 1.2), (0.8, 1.2), (0.0, -0.3), (-0.8, 1.2)],
                true,
            )],
            Self::Outlet => &[
                Line(&[(-1.6, -1.2), (1.6, -1.2), (1.6, 1.2), (-1.6, 1.2)], true),
                Fill([(-0.8, 0.8), (-0.8, -0.8), (0.9, 0.0)]),
            ],
            Self::RainGage => &[
                Circle(0.0, 0.0, 1.9),
                Line(&[(-0.9, 0.8), (-1.2, -0.7)], false),
                Line(&[(0.1, 0.8), (-0.2, -0.7)], false),
                Line(&[(1.1, 0.8), (0.8, -0.7)], false),
            ],
            Self::Flow => &[Fill([(-1.0, 0.55), (-1.0, -0.55), (1.1, 0.0)])],
            Self::North => &[
                Line(&[(0.0, 8.0), (-2.6, -4.0), (0.0, -1.8), (2.6, -4.0)], true),
                Fill([(0.0, 8.0), (0.0, -1.8), (2.6, -4.0)]),
            ],
            Self::Hydrant => &[
                Circle(0.0, 0.0, 0.8),
                Line(&[(-1.2, 0.0), (1.2, 0.0)], false),
                Line(&[(0.0, -1.2), (0.0, 1.2)], false),
            ],
            Self::IsolationValve => &[Line(&[(-1.0, -0.6), (-1.0, 0.6), (1.0, -0.6), (1.0, 0.6)], true)],
        }
    }
}

pub(super) static MAINS: Layer = Layer::titled("UYU_PIPES_MAINS", 5, 35, "Pipe");
pub(super) static FORCE_MAINS: Layer = Layer::titled("UYU_PIPES_FORCE_MAINS", 6, 35, "Force main");
pub(super) static CHANNELS: Layer = Layer::titled("UYU_CHANNELS", 134, 25, "Open channel");
pub(super) static JUNCTIONS: Layer = Layer::new("UYU_JUNCTIONS", 94, 18);
pub(super) static RESERVOIRS: Layer = Layer::new("UYU_RESERVOIRS", 150, 25);
pub(super) static TANKS: Layer = Layer::new("UYU_TANKS", 136, 25);
pub(super) static PUMPS: Layer = Layer::new("UYU_PUMPS", 30, 25);
pub(super) static VALVES: Layer = Layer::new("UYU_VALVES", 200, 25);
pub(super) static MANHOLES: Layer = Layer::new("UYU_MANHOLES", 94, 18);
pub(super) static OUTFALLS: Layer = Layer::new("UYU_OUTFALLS", 150, 25);
pub(super) static STORAGES: Layer = Layer::new("UYU_STORAGES", 136, 25);
pub(super) static DIVIDERS: Layer = Layer::new("UYU_DIVIDERS", 42, 25);
pub(super) static ORIFICES: Layer = Layer::new("UYU_ORIFICES", 202, 25);
pub(super) static WEIRS: Layer = Layer::new("UYU_WEIRS", 212, 25);
pub(super) static OUTLETS: Layer = Layer::new("UYU_OUTLETS", 222, 25);
pub(super) static RAINGAGES: Layer = Layer::new("UYU_RAINGAGES", 160, 18);
pub(super) static SUBCATCHMENTS: Layer = Layer::new("UYU_SUBCATCHMENTS", 74, 18);
pub(super) static SUBCATCHMENT_OUTLETS: Layer = Layer::dashed("UYU_SUBCATCHMENT_OUTLETS", 74, 9);
pub(super) static SUBCATCHMENT_LABELS: Layer = Layer::new("UYU_SUBCATCHMENT_LABELS", 76, 13);
pub(super) static FLOW_ARROWS: Layer = Layer::new("UYU_FLOW_ARROWS", 7, 13);
pub(super) static ROADS: Layer = Layer::new("UYU_ROADS", 9, 9);
pub(super) static ROAD_NAMES: Layer = Layer::new("UYU_ROAD_NAMES", 8, 13);
pub(super) static HYDRANTS: Layer = Layer::new("UYU_PROPOSED_HYDRANTS", 1, 25);
pub(super) static ISOLATION_VALVES: Layer = Layer::new("UYU_PROPOSED_ISOLATION_VALVES", 1, 18);
pub(super) static SERVICE_PIPES: Layer = Layer::dashed("UYU_PROPOSED_SERVICE_PIPES", 1, 13);
pub(super) static PIPE_LABELS: Layer = Layer::new("UYU_LABELS_PIPES", 7, 13);
pub(super) static NODE_LABELS: Layer = Layer::new("UYU_LABELS_NODES", 7, 13);
pub(super) static DEVICE_LABELS: Layer = Layer::new("UYU_LABELS_DEVICES", 7, 13);
pub(super) static RESULT_LABELS: Layer = Layer::new("UYU_LABELS_RESULTS", 14, 13);
pub(super) static MAP_LABELS: Layer = Layer::new("UYU_LABELS_MAP", 7, 13);
pub(super) static GRID: Layer = Layer::new("UYU_GRID_COORDS", 8, 9);
pub(super) static TITLE: Layer = Layer::new("UYU_TITLE_BLOCK", 7, 25);
pub(super) static LEGEND: Layer = Layer::new("UYU_LEGEND", 7, 13);
pub(super) static NOTES: Layer = Layer::new("UYU_NOTES", 7, 13);
pub(super) static BOQ: Layer = Layer::new("UYU_BOQ", 7, 13);
