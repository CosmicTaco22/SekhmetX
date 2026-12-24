//! 1D Transfer Function LUTs & clinical 3D Volume Rendering presets.
//!
//! Includes presets inspired by Horos/OsiriX, and the four "(Slicer)" presets carry 3D Slicer's
//! colour and opacity curves from `Modules/Loadable/VolumeRendering/Resources/presets.xml`
//! (`https://www.slicer.org`, 3D Slicer License, BSD-style; see NOTICE). Slicer's shading
//! and gradient-opacity settings are not carried over.

use super::clut::ColorLookupTable;
use super::Window;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VrPreset {
    #[default]
    Default,
    Bone,
    CtBoneHq,
    Vascular,
    CtAaa,
    CoronaryCta,
    CtChestVessels,
    SoftTissue,
    MuscleSkin,
    Lung,
    Airways,
    RenalCalculi,
    Dental,
    MrAngio,
    Colon,
    Endoscopy,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TfStop {
    pub t: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

const fn stop(t: f32, r: f32, g: f32, b: f32, a: f32) -> TfStop {
    TfStop { t, r, g, b, a }
}

impl VrPreset {
    pub const ALL: [Self; 16] = [
        Self::Default,
        Self::Bone,
        Self::CtBoneHq,
        Self::Vascular,
        Self::CtAaa,
        Self::CoronaryCta,
        Self::CtChestVessels,
        Self::SoftTissue,
        Self::MuscleSkin,
        Self::Lung,
        Self::Airways,
        Self::RenalCalculi,
        Self::Dental,
        Self::MrAngio,
        Self::Colon,
        Self::Endoscopy,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Bone => "Bone",
            Self::CtBoneHq => "CT Bone (Slicer)",
            Self::Vascular => "Angio / Vascular",
            Self::CtAaa => "CT AAA (Slicer)",
            Self::CoronaryCta => "Coronary CTA",
            Self::CtChestVessels => "CT Chest (Slicer)",
            Self::SoftTissue => "Soft Tissue",
            Self::MuscleSkin => "Muscle / Skin",
            Self::Lung => "Lung / Airway",
            Self::Airways => "Airways (Bronchial Tree)",
            Self::RenalCalculi => "Renal Calculi",
            Self::Dental => "Dental / Maxillofacial",
            Self::MrAngio => "MR Angio (Slicer)",
            Self::Colon => "Colon",
            Self::Endoscopy => "Endoscopy",
        }
    }

    pub const fn default_window(self) -> Window {
        match self {
            Self::Default => Window::new(300.0, 1200.0),
            Self::Bone => Window::new(500.0, 1400.0),
            Self::CtBoneHq => Window::new(270.0, 740.0),
            Self::Vascular => Window::new(220.0, 520.0),
            Self::CtAaa => Window::new(260.0, 320.0),
            Self::CoronaryCta => Window::new(280.0, 620.0),
            Self::CtChestVessels => Window::new(220.0, 440.0),
            Self::SoftTissue => Window::new(60.0, 380.0),
            Self::MuscleSkin => Window::new(40.0, 420.0),
            Self::Lung => Window::new(-550.0, 950.0),
            Self::Airways => Window::new(-750.0, 520.0),
            Self::RenalCalculi => Window::new(280.0, 560.0),
            Self::Dental => Window::new(950.0, 1900.0),
            Self::MrAngio => Window::new(155.0, 110.0),
            Self::Colon => Window::new(-400.0, 1000.0),
            Self::Endoscopy => Window::new(-300.0, 800.0),
        }
    }

    fn stops(self) -> &'static [TfStop] {
        const DEFAULT_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.18, 0.45, 0.18, 0.10, 0.00),
            stop(0.32, 0.78, 0.38, 0.20, 0.08),
            stop(0.55, 0.92, 0.65, 0.42, 0.25),
            stop(0.78, 0.98, 0.94, 0.84, 0.72),
            stop(1.00, 1.00, 1.00, 0.97, 0.95),
        ];
        const BONE_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.28, 0.60, 0.48, 0.36, 0.00),
            stop(0.42, 0.85, 0.75, 0.60, 0.14),
            stop(0.65, 0.96, 0.92, 0.84, 0.68),
            stop(0.88, 1.00, 0.99, 0.95, 0.94),
            stop(1.00, 1.00, 1.00, 1.00, 1.00),
        ];
        const VASCULAR_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.22, 0.45, 0.06, 0.04, 0.00),
            stop(0.38, 0.85, 0.18, 0.08, 0.18),
            stop(0.58, 0.98, 0.48, 0.16, 0.52),
            stop(0.80, 1.00, 0.88, 0.68, 0.85),
            stop(1.00, 1.00, 0.98, 0.95, 0.98),
        ];
        const SOFT_TISSUE_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.15, 0.55, 0.22, 0.18, 0.00),
            stop(0.35, 0.82, 0.36, 0.28, 0.16),
            stop(0.60, 0.92, 0.58, 0.48, 0.34),
            stop(0.85, 0.96, 0.86, 0.78, 0.58),
            stop(1.00, 1.00, 0.96, 0.92, 0.82),
        ];
        const LUNG_STOPS: &[TfStop] = &[
            stop(0.00, 0.05, 0.12, 0.24, 0.00),
            stop(0.20, 0.18, 0.46, 0.72, 0.05),
            stop(0.45, 0.45, 0.74, 0.88, 0.18),
            stop(0.70, 0.88, 0.82, 0.72, 0.48),
            stop(0.90, 0.98, 0.96, 0.92, 0.82),
            stop(1.00, 1.00, 1.00, 1.00, 0.95),
        ];
        // Bronchial tree / trachea wall highlight (window -1010..-490 HU): keeps air lumen
        // transparent and highlights airway walls cleanly in cool ice-cyan to warm ivory.
        const AIRWAYS_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.18, 0.08, 0.35, 0.55, 0.00),
            stop(0.35, 0.22, 0.68, 0.92, 0.24),
            stop(0.58, 0.55, 0.86, 0.98, 0.52),
            stop(0.82, 0.90, 0.94, 0.96, 0.76),
            stop(1.00, 0.98, 0.98, 0.98, 0.88),
        ];
        // Urinary tract stones & calcifications (window 0..560 HU): suppresses soft tissue
        // up to ~150 HU and highlights calculi in vivid amber-gold to bright white.
        const RENAL_CALCULI_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.26, 0.38, 0.18, 0.14, 0.00),
            stop(0.34, 0.72, 0.28, 0.12, 0.06),
            stop(0.52, 0.98, 0.68, 0.12, 0.58),
            stop(0.76, 1.00, 0.92, 0.45, 0.88),
            stop(1.00, 1.00, 1.00, 0.95, 0.98),
        ];
        // Dental / Maxillofacial CBCT & CT (window 0..1900 HU): translucent trabecular bone,
        // crisp ivory cortex, and gleaming bright enamel above ~1400 HU.
        const DENTAL_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.16, 0.62, 0.48, 0.34, 0.00),
            stop(0.28, 0.84, 0.74, 0.58, 0.16),
            stop(0.52, 0.95, 0.90, 0.80, 0.64),
            stop(0.78, 0.99, 0.98, 0.94, 0.92),
            stop(1.00, 1.00, 1.00, 1.00, 1.00),
        ];
        const CORONARY_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.24, 0.50, 0.05, 0.04, 0.00),
            stop(0.42, 0.90, 0.14, 0.08, 0.24),
            stop(0.66, 1.00, 0.56, 0.24, 0.65),
            stop(0.86, 1.00, 0.92, 0.78, 0.92),
            stop(1.00, 1.00, 1.00, 0.98, 1.00),
        ];
        const MUSCLE_SKIN_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.16, 0.76, 0.56, 0.44, 0.00),
            stop(0.32, 0.86, 0.64, 0.50, 0.18),
            stop(0.56, 0.78, 0.28, 0.22, 0.36),
            stop(0.82, 0.95, 0.88, 0.80, 0.68),
            stop(1.00, 1.00, 0.98, 0.94, 0.92),
        ];
        const COLON_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.25, 0.68, 0.38, 0.32, 0.00),
            stop(0.42, 0.88, 0.56, 0.46, 0.48),
            stop(0.70, 0.96, 0.74, 0.62, 0.76),
            stop(1.00, 1.00, 0.92, 0.86, 0.94),
        ];
        const ENDOSCOPY_STOPS: &[TfStop] = &[
            stop(0.00, 0.00, 0.00, 0.00, 0.00),
            stop(0.30, 0.72, 0.34, 0.28, 0.00),
            stop(0.45, 0.92, 0.58, 0.48, 0.72),
            stop(0.75, 0.98, 0.80, 0.70, 0.90),
            stop(1.00, 1.00, 0.96, 0.92, 0.98),
        ];
        // 3D Slicer `CT-Bone` (presets.xml), HU -100..641 mapped onto the default window.
        const CT_BONE_HQ_STOPS: &[TfStop] = &[
            stop(0.000, 0.709, 0.248, 0.294, 0.000),
            stop(0.113, 0.729, 0.255, 0.302, 0.000),
            stop(1.000, 0.906, 0.816, 0.553, 0.716),
        ];
        // 3D Slicer `CT-AAA` (presets.xml), HU 100..420 mapped onto the default window.
        const CT_AAA_STOPS: &[TfStop] = &[
            stop(0.000, 0.607, 0.352, 0.182, 0.000),
            stop(0.136, 0.616, 0.357, 0.184, 0.000),
            stop(0.207, 0.882, 0.604, 0.290, 0.686),
            stop(0.357, 1.000, 1.000, 1.000, 0.696),
            stop(1.000, 1.000, 0.937, 0.955, 0.833),
        ];
        // 3D Slicer `CT-Chest-Contrast-Enhanced` (presets.xml), HU 0..440 mapped onto the default window.
        const CT_CHEST_STOPS: &[TfStop] = &[
            stop(0.000, 0.537, 0.246, 0.146, 0.000),
            stop(0.152, 0.549, 0.251, 0.149, 0.000),
            stop(0.571, 0.882, 0.604, 0.290, 0.446),
            stop(1.000, 1.000, 0.937, 0.955, 0.625),
        ];
        // 3D Slicer `MR-Angio` (presets.xml), signal 100..210 mapped onto the default window
        // (MR signal has no fixed scale: use the Shift slider to fit a study).
        const MR_ANGIO_STOPS: &[TfStop] = &[
            stop(0.000, 0.000, 0.000, 0.000, 0.000),
            stop(0.467, 0.000, 0.000, 0.000, 0.000),
            stop(0.530, 0.749, 0.376, 0.000, 0.438),
            stop(0.819, 1.000, 0.867, 0.733, 0.580),
            stop(0.917, 0.937, 0.937, 0.937, 0.732),
            stop(1.000, 0.937, 0.937, 0.937, 0.732),
        ];
        match self {
            Self::Default => DEFAULT_STOPS,
            Self::Bone => BONE_STOPS,
            Self::CtBoneHq => CT_BONE_HQ_STOPS,
            Self::Vascular => VASCULAR_STOPS,
            Self::CtAaa => CT_AAA_STOPS,
            Self::CoronaryCta => CORONARY_STOPS,
            Self::CtChestVessels => CT_CHEST_STOPS,
            Self::SoftTissue => SOFT_TISSUE_STOPS,
            Self::MuscleSkin => MUSCLE_SKIN_STOPS,
            Self::Lung => LUNG_STOPS,
            Self::Airways => AIRWAYS_STOPS,
            Self::RenalCalculi => RENAL_CALCULI_STOPS,
            Self::Dental => DENTAL_STOPS,
            Self::MrAngio => MR_ANGIO_STOPS,
            Self::Colon => COLON_STOPS,
            Self::Endoscopy => ENDOSCOPY_STOPS,
        }
    }

    /// Returns an editable copy of this preset's control points.
    pub fn default_stops(self) -> Vec<TfStop> {
        self.stops().to_vec()
    }
}

/// Evaluates a 256-entry RGBA8 1D Transfer Function LUT from sorted control points.
/// If `clut` is `Some`, its RGB overrides the stop colors while preserving the opacity curve.
pub fn build_lut_from_stops(stops: &[TfStop], clut: Option<&ColorLookupTable>) -> [u8; 256 * 4] {
    if stops.is_empty() {
        return [0u8; 256 * 4];
    }
    let mut out = [0u8; 256 * 4];
    for i in 0..256 {
        let t = i as f32 / 255.0;
        let mut s0 = stops[0];
        let mut s1 = stops[stops.len() - 1];
        if t <= s0.t {
            s1 = s0;
        } else if t >= s1.t {
            s0 = s1;
        } else {
            for w in stops.windows(2) {
                if t >= w[0].t && t <= w[1].t {
                    s0 = w[0];
                    s1 = w[1];
                    break;
                }
            }
        }
        let span = (s1.t - s0.t).max(1e-5);
        let f = ((t - s0.t) / span).clamp(0.0, 1.0);
        let mut r = s0.r + (s1.r - s0.r) * f;
        let mut g = s0.g + (s1.g - s0.g) * f;
        let mut b = s0.b + (s1.b - s0.b) * f;
        let a = s0.a + (s1.a - s0.a) * f;
        if let Some(c) = clut {
            r = c.red[i] as f32 / 255.0;
            g = c.green[i] as f32 / 255.0;
            b = c.blue[i] as f32 / 255.0;
        }
        let base = i * 4;
        out[base] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
        out[base + 1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
        out[base + 2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
        out[base + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    out
}

/// Fast FNV-1a 64-bit hash of a 256-entry RGBA8 LUT for GPU dirty-checking.
pub fn lut_hash(lut: &[u8; 256 * 4]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in lut {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_produce_monotonic_or_valid_alpha_luts() {
        for preset in VrPreset::ALL {
            let lut = build_lut_from_stops(&preset.default_stops(), None);
            assert_eq!(lut[3], 0, "{:?} should start transparent", preset);
            // Opacity per sample is accumulated along the ray, so 0.6 is already near
            // solid; 3D Slicer's `CT-Chest-Contrast-Enhanced` ends at 0.625.
            assert!(
                lut[255 * 4 + 3] >= 150,
                "{:?} should end opaque at high density",
                preset
            );
            assert!(preset.default_window().width > 0.0);
        }
    }
}
