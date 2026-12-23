//! Fields that ask where coordinates belong.

use egui::{Context, RichText, Ui};
use openbridge_egui::{Severity, choice, message, palette, property, segmented};
use uyuflow_core::geo::crs::{Crs, GeoCoord};
use uyuflow_core::geometry::Point2;
use uyuflow_core::gis::Placement;

use crate::fields;

#[derive(Debug, Clone, Copy, PartialEq)]
enum System {
    Unknown,
    Utm,
    Turef,
    Geographic,
    WebMercator,
    Epsg,
    /// The project's own system, which has no code.
    Own,
    Local,
}

impl System {
    fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Choose…",
            Self::Utm => "UTM on WGS 84",
            Self::Turef => "TUREF / ITRF96, 3° zones",
            Self::Geographic => "Longitude and latitude",
            Self::WebMercator => "Web Mercator",
            Self::Epsg => "By EPSG code",
            Self::Own => "As in the project",
            Self::Local => "Plan without a map position",
        }
    }
}

/// Choice of a coordinate system. Nothing is preselected unless it is known.
#[derive(Debug, Clone)]
pub struct CrsPicker {
    system: System,
    zone: u8,
    north: bool,
    meridian: u8,
    code: String,
    own: Option<Crs>,
}

impl CrsPicker {
    pub fn new(known: Option<&Crs>) -> Self {
        let mut p = Self { system: System::Unknown, zone: 36, north: true, meridian: 33, code: String::new(), own: None };
        match known {
            None => {}
            Some(Crs::Wgs84) => p.system = System::Geographic,
            Some(Crs::WebMercator) => p.system = System::WebMercator,
            Some(Crs::Utm { zone, north }) => (p.system, p.zone, p.north) = (System::Utm, *zone, *north),
            Some(c) => match c.epsg() {
                Some(e @ 5253..=5259) => (p.system, p.meridian) = (System::Turef, (27 + (e - 5253) * 3) as u8),
                _ => (p.system, p.own) = (System::Own, Some(c.clone())),
            },
        }
        p
    }

    pub fn crs(&self) -> Option<Crs> {
        match self.system {
            System::Unknown | System::Local => None,
            System::Utm => Some(Crs::Utm { zone: self.zone, north: self.north }),
            System::Turef => Some(Crs::turef(self.meridian)),
            System::Geographic => Some(Crs::Wgs84),
            System::WebMercator => Some(Crs::WebMercator),
            System::Epsg => self.code.trim().parse().ok().and_then(Crs::from_epsg),
            System::Own => self.own.clone(),
        }
    }

    /// `None` until the choice is complete.
    pub fn placement(&self) -> Option<Placement> {
        if self.system == System::Local { Some(Placement::Local) } else { self.crs().map(Placement::Crs) }
    }

    /// `sample` is a point of the data; its position on the earth helps to recognise a wrong choice.
    pub fn show(&mut self, ui: &mut Ui, id: &str, local: bool, sample: Option<Point2>) {
        let systems = [
            System::Unknown, System::Utm, System::Turef, System::Geographic, System::WebMercator, System::Epsg, System::Own,
            System::Local,
        ];
        let own = self.own.is_some();
        let shown = systems.into_iter().filter(|s| match s {
            System::Unknown => self.system == System::Unknown,
            System::Own => own,
            System::Local => local,
            _ => true,
        });
        let shown: Vec<System> = shown.collect();
        property(ui, "Coordinate system", |ui| choice(ui, (id, "system"), &mut self.system, shown, |s| s.label().into()));
        match self.system {
            System::Utm => {
                property(ui, "Zone", |ui| {
                    ui.horizontal(|ui| {
                        ui.scope(|ui| {
                            ui.set_max_width(110.0);
                            choice(ui, (id, "zone"), &mut self.zone, 1..=60, |z| z.to_string());
                        });
                        segmented(ui, &mut self.north, &[(true, "North"), (false, "South")]);
                    })
                });
            }
            System::Turef => {
                property(ui, "Central meridian", |ui| {
                    choice(ui, (id, "meridian"), &mut self.meridian, (27..=45).step_by(3), |m| format!("{m}° E"))
                });
            }
            System::Epsg => {
                property(ui, "EPSG code", |ui| fields::text(ui, (id, "code"), &mut self.code, "e.g. 32636"));
                if self.crs().is_none() && !self.code.trim().is_empty() {
                    let text = "Not supported. Known are WGS 84 (4326), Web Mercator (3857), UTM (32601–32660, 32701–32760, \
                                25828–25838) and TUREF (5253–5259).";
                    message(ui, Severity::Caution, text);
                }
            }
            _ => {}
        }
        if let (Some(c), Some(p)) = (self.crs(), sample) {
            match place(&c, p) {
                Some(text) => {
                    ui.label(RichText::new(format!("The middle lies at {text}")).small().color(neutral(ui.ctx())));
                }
                None => _ = message(ui, Severity::Caution, "The coordinates do not fit this system."),
            }
        }
    }
}

fn neutral(ctx: &Context) -> egui::Color32 {
    palette(ctx).element_neutral
}

/// Latitude and longitude of a point, if it can belong to the system.
fn place(c: &Crs, p: Point2) -> Option<String> {
    let g: GeoCoord = c.to_geo(p);
    let far = match c {
        // Transverse Mercator grids are used a few degrees around their meridian only.
        Crs::Utm { .. } | Crs::TransverseMercator { .. } => !(-1e6..=2e6).contains(&p.x) || !(-1e6..=1.1e7).contains(&p.y),
        _ => false,
    };
    if !g.is_valid() || far {
        return None;
    }
    let side = |v: f64, plus: &'static str, minus: &'static str| format!("{:.4}° {}", v.abs(), if v < 0.0 { minus } else { plus });
    Some(format!("{}, {}", side(g.lat, "N", "S"), side(g.lon, "E", "W")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_systems_survive_the_fields() {
        let systems = [
            Crs::Wgs84,
            Crs::WebMercator,
            Crs::Utm { zone: 56, north: false },
            Crs::turef(39),
            Crs::Local { origin: Point2::new(1.0, 2.0), geo: GeoCoord::new(39.0, 32.0), meters_per_unit: 0.3048, rotation_deg: 5.0 },
        ];
        for c in systems {
            assert_eq!(CrsPicker::new(Some(&c)).crs(), Some(c));
        }
        assert_eq!(CrsPicker::new(None).placement(), None);
    }

    #[test]
    fn misplaced_coordinates_are_noticed() {
        let utm = Crs::Utm { zone: 36, north: true };
        assert_eq!(place(&utm, Point2::new(500_000.0, 4_428_000.0)).unwrap(), "40.0022° N, 33.0000° E");
        assert_eq!(place(&utm, Point2::new(3.6e6, 4.8e6)), None);
        assert_eq!(place(&Crs::Wgs84, Point2::new(500_000.0, 4_428_000.0)), None);
    }
}
