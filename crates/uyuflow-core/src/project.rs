//! Settings that belong to a project rather than to the application, saved inside the `.inp` file.

use serde::{Deserialize, Serialize};

use crate::analysis::standards::DesignSettings;
use crate::epanet::model::ProjectDefaults;
use crate::export::boq::UnitRates;
use crate::geo::crs::Crs;
use crate::geometry::BBox;
use crate::swmm::model::SwmmDefaults;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSettings {
    /// Coordinate system confirmed by the engineer; `None` = not stated.
    pub crs: Option<Crs>,
    pub design: DesignSettings,
    pub rates: UnitRates,
    pub backdrop: Option<Backdrop>,
    /// Defaults of new elements where they differ from the usual ones for the units of the project. Only for files:
    /// readers move them to the model, writers take them from there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub epanet_defaults: Option<ProjectDefaults>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swmm_defaults: Option<SwmmDefaults>,
}

/// Picture below the network.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Backdrop {
    /// Full path. When the picture is not there, one of the same name beside the project is used.
    pub file: String,
    /// Edges of the picture in map coordinates.
    pub extent: BBox,
    /// 0 = invisible, 1 = opaque.
    pub opacity: f32,
    pub visible: bool,
}

/// Comment prefix of the record in `.inp` files.
pub(crate) const COMMENT_PREFIX: &str = ";;@UYU_SETTINGS ";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::standards::{Criterion, Override};
    use crate::geo::crs::Crs;

    #[test]
    fn settings_travel_with_both_file_types() {
        let mut s = ProjectSettings { crs: Some(Crs::Utm { zone: 35, north: true }), ..Default::default() };
        s.design.overrides.insert(Criterion::MaxFullness, Override { value: 0.6, reference: "Sözleşme 4.2".into() });
        s.rates = UnitRates::example();
        let extent = BBox::new(478_000.5, 4_421_000.0, 479_000.0, 4_422_000.25);
        s.backdrop = Some(Backdrop { file: "C:\\Çizim; plan\\plan 1.png".into(), extent, opacity: 0.6, visible: true });

        let m = crate::epanet::model::EpanetModel { settings: s.clone(), ..Default::default() };
        let back = crate::epanet::inp::parse(&crate::epanet::inp::write(&m));
        assert!(back.issues.is_empty(), "{:?}", back.issues);
        assert_eq!(back.model.settings, s);

        let m = crate::swmm::model::SwmmModel { settings: s.clone(), ..Default::default() };
        assert_eq!(crate::swmm::inp::parse(&crate::swmm::inp::write(&m)).model.settings, s);
    }

    #[test]
    fn defaults_of_new_elements_are_kept() {
        let mut m = crate::epanet::model::EpanetModel::default();
        assert!(!crate::epanet::inp::write(&m).contains(COMMENT_PREFIX), "usual values need no record");
        m.defaults.pipe_prefix = "Main-".into();
        m.defaults.pipe_diameter = 8.0;
        let back = crate::epanet::inp::parse(&crate::epanet::inp::write(&m)).model;
        assert_eq!((&back.defaults, &back.settings), (&m.defaults, &m.settings));

        use crate::swmm::model::{SwmmElementKind, SwmmModel};
        let mut m = SwmmModel::default();
        m.defaults.prefixes.insert(SwmmElementKind::Conduit, "sewer".into());
        m.defaults.id_increment = 10;
        let mut back = crate::swmm::inp::parse(&crate::swmm::inp::write(&m)).model;
        assert_eq!((&back.defaults, &back.settings), (&m.defaults, &m.settings));
        assert_eq!(back.next_id(SwmmElementKind::Conduit), "sewer1");
        back.conduits.push(crate::swmm::model::Conduit { id: "SEWER1".into(), ..Default::default() });
        assert_eq!(back.next_id(SwmmElementKind::Conduit), "sewer11", "names differ by more than their case");
        assert_eq!(back.next_id(SwmmElementKind::Junction), "MH-1");
    }
}
