//! Engineering units of EPANET projects and conversions to SI.

use crate::string_enum;

pub const FT_TO_M: f64 = 0.3048;
pub const IN_TO_M: f64 = 0.0254;
/// Pressure head of water per psi, as used by EPANET (`PSIperFT` = 0.4333).
pub const FT_PER_PSI: f64 = 1.0 / 0.4333;
pub const M_PER_PSI: f64 = FT_PER_PSI * FT_TO_M;
pub const KPA_PER_PSI: f64 = 6.895;
pub const BAR_PER_PSI: f64 = 0.068948;
pub const ACRE_M2: f64 = 4_046.856_422_4;
pub const HECTARE_M2: f64 = 10_000.0;
pub const GALLON_L: f64 = 3.785_411_784;
pub const IMPERIAL_GALLON_L: f64 = 4.546_09;
pub const FT3_L: f64 = 28.316_846_592;

string_enum! {
    /// Flow units of an EPANET project. The choice also fixes US or SI units for every
    /// other quantity.
    pub enum FlowUnit {
        Cfs = "CFS",
        Gpm = "GPM",
        Mgd = "MGD",
        Imgd = "IMGD",
        Afd = "AFD",
        Lps = "LPS",
        Lpm = "LPM",
        Mld = "MLD",
        Cmh = "CMH",
        Cmd = "CMD",
        Cms = "CMS",
    }
}

impl FlowUnit {
    pub const fn is_si(self) -> bool {
        matches!(self, Self::Lps | Self::Lpm | Self::Mld | Self::Cmh | Self::Cmd | Self::Cms)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Cfs => "cfs",
            Self::Gpm => "gpm",
            Self::Mgd => "MGD",
            Self::Imgd => "IMGD",
            Self::Afd => "ac-ft/d",
            Self::Lps => "L/s",
            Self::Lpm => "L/min",
            Self::Mld => "ML/d",
            Self::Cmh => "m³/h",
            Self::Cmd => "m³/d",
            Self::Cms => "m³/s",
        }
    }

    /// Litres per second in one unit of flow.
    pub const fn lps_per_unit(self) -> f64 {
        const DAY: f64 = 86_400.0;
        match self {
            Self::Cfs => FT3_L,
            Self::Gpm => GALLON_L / 60.0,
            Self::Mgd => GALLON_L * 1e6 / DAY,
            Self::Imgd => IMPERIAL_GALLON_L * 1e6 / DAY,
            Self::Afd => 43_560.0 * FT3_L / DAY,
            Self::Lps => 1.0,
            Self::Lpm => 1.0 / 60.0,
            Self::Mld => 1e6 / DAY,
            Self::Cmh => 1.0 / 3.6,
            Self::Cmd => 1e3 / DAY,
            Self::Cms => 1e3,
        }
    }

    pub const fn to_lps(self, q: f64) -> f64 {
        q * self.lps_per_unit()
    }

    pub const fn from_lps(self, q: f64) -> f64 {
        q / self.lps_per_unit()
    }

    pub const fn length_label(self) -> &'static str {
        if self.is_si() { "m" } else { "ft" }
    }

    pub const fn diameter_label(self) -> &'static str {
        if self.is_si() { "mm" } else { "in" }
    }

    pub const fn velocity_label(self) -> &'static str {
        if self.is_si() { "m/s" } else { "ft/s" }
    }

    pub const fn unit_headloss_label(self) -> &'static str {
        if self.is_si() { "m/km" } else { "ft/kft" }
    }

    pub const fn volume_label(self) -> &'static str {
        if self.is_si() { "m³" } else { "ft³" }
    }

    /// Unit in which EPANET reports pumping energy intensity.
    pub const fn energy_volume_label(self) -> &'static str {
        if self.is_si() { "m³" } else { "Mgal" }
    }

    /// Metres in one model length unit.
    pub const fn meters_per_length(self) -> f64 {
        if self.is_si() { 1.0 } else { FT_TO_M }
    }

    /// Millimetres in one model diameter unit.
    pub const fn mm_per_diameter(self) -> f64 {
        if self.is_si() { 1.0 } else { 25.4 }
    }
}

string_enum! {
    /// Pressure units accepted by EPANET 2.3's `PRESSURE` option.
    pub enum PressureUnit {
        Psi = "PSI",
        Kpa = "KPA",
        Meters = "METERS",
        Bar = "BAR",
        Feet = "FEET",
    }
}

impl PressureUnit {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Psi => "psi",
            Self::Kpa => "kPa",
            Self::Meters => "m",
            Self::Bar => "bar",
            Self::Feet => "ft",
        }
    }

    pub const fn default_for(flow: FlowUnit) -> Self {
        if flow.is_si() { Self::Meters } else { Self::Psi }
    }

    /// Metres of water head per unit (specific gravity 1), using EPANET's own constants.
    pub const fn meters_per_unit(self) -> f64 {
        match self {
            Self::Psi => M_PER_PSI,
            Self::Kpa => M_PER_PSI / KPA_PER_PSI,
            Self::Meters => 1.0,
            Self::Bar => M_PER_PSI / BAR_PER_PSI,
            Self::Feet => FT_TO_M,
        }
    }

    pub const fn to_meters(self, p: f64) -> f64 {
        p * self.meters_per_unit()
    }

    pub const fn from_meters(self, p: f64) -> f64 {
        p / self.meters_per_unit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_conversions_agree_with_reference_values() {
        assert!((FlowUnit::Gpm.to_lps(1000.0) - 63.090_196_4).abs() < 1e-6);
        assert!((FlowUnit::Mgd.to_lps(1.0) - 43.812_636_4).abs() < 1e-6);
        assert!((FlowUnit::Afd.to_lps(1.0) - 14.276_410_2).abs() < 1e-6);
        for u in FlowUnit::ALL {
            assert!((u.from_lps(u.to_lps(7.5)) - 7.5).abs() < 1e-12);
        }
    }

    #[test]
    fn pressure_conversions() {
        assert!((PressureUnit::Psi.to_meters(20.0) - 14.069).abs() < 0.01);
        assert!((PressureUnit::Bar.to_meters(1.0) - 10.2).abs() < 0.05);
    }
}
