// SPDX-License-Identifier: LGPL-3.0-only
//! Horos's 29 volume-rendering presets ("Bone CT", "Soft Tissue CT" and
//! "Basic" groups), as colour and opacity points for SekhmetX's transfer
//! function.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/vr_presets.rs` (`parse`, `opacity_table`, its
//! tests), which reads them as Horos does (`VRView.mm` `setAdvancedCLUT`,
//! `setOpacity`; `DefaultsOsiriX.m`). The table below was converted once from
//! the presets' `.plist` files (Horos, LGPL-3.0) instead of reading them at run
//! time: an *advanced* preset is its points (value in HU, red, green, blue,
//! opacity already squared, as Horos squares it); a *classic* one is a window,
//! an 8-bit colour table (SekhmetX's Horos tables) and an opacity table.
//!
//! Difference from Horos/Ruthos: SekhmetX's transfer function holds its end
//! values beyond the first and last point, where Horos fades an advanced
//! preset to clear at the volume's lowest and highest value.

use super::clut::ColourTableBook;
use super::vr_presets::TfStop;
use super::Window;

/// How a preset gives its colours and opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HorosVrKind {
    /// (HU, red, green, blue, opacity), in order of HU.
    Advanced(&'static [(f32, f32, f32, f32, f32)]),
    /// A colour table and an opacity table spread over a window.
    Classic { wl: f32, ww: f32, clut: &'static str, opacity: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HorosVrPreset {
    pub name: &'static str,
    pub group: &'static str,
    pub kind: HorosVrKind,
}

/// Points a classic preset's window is sampled at (as Ruthos).
const TABLE_STEPS: usize = 48;

/// Horos's named opacity tables, from clear at the bottom of the window to
/// opaque at the top.
fn opacity_table(name: &str) -> fn(f32) -> f32 {
    match name {
        "Logarithmic Table" => |t| (1.0 + 9.0 * t).log10(),
        "Logarithmic Inverse Table" => |t| 1.0 - (1.0 + 9.0 * (1.0 - t)).log10(),
        // One point, 0.05 at 180 of 256, between clear and opaque.
        "Smooth Table" => |t| {
            const KNEE: f32 = 180.0 / 256.0;
            if t <= KNEE { 0.05 * t / KNEE } else { 0.05 + 0.95 * (t - KNEE) / (1.0 - KNEE) }
        },
        _ => |t| t,
    }
}

impl HorosVrPreset {
    /// The preset as (value, [r, g, b, a]) points in HU, in order.
    pub fn points(&self) -> Vec<(f32, [f32; 4])> {
        match self.kind {
            HorosVrKind::Advanced(p) => p.iter().map(|&(x, r, g, b, a)| (x, [r, g, b, a])).collect(),
            HorosVrKind::Classic { wl, ww, clut, opacity } => {
                let table = ColourTableBook::table_named(clut);
                let opacity = opacity_table(opacity);
                let start = wl - ww / 2.0;
                (0..=TABLE_STEPS)
                    .map(|i| {
                        let t = i as f32 / TABLE_STEPS as f32;
                        let k = ((t * 255.0).round() as usize).min(255);
                        let [r, g, b] = match &table {
                            Some(c) => [c.red[k], c.green[k], c.blue[k]].map(|v| v as f32 / 255.0),
                            None => [t; 3],
                        };
                        (start + t * ww, [r, g, b, opacity(t)])
                    })
                    .collect()
            }
        }
    }

    /// The window the points span, and the points as SekhmetX stops over it.
    pub fn window_and_stops(&self) -> (Window, Vec<TfStop>) {
        let pts = self.points();
        let (lo, hi) = (pts.first().map_or(0.0, |p| p.0), pts.last().map_or(1.0, |p| p.0));
        let width = (hi - lo).max(1.0);
        let stops = pts
            .iter()
            .map(|&(x, [r, g, b, a])| TfStop { t: ((x - lo) / width).clamp(0.0, 1.0), r, g, b, a })
            .collect();
        (Window::new(lo + width / 2.0, width), stops)
    }
}

/// Every Horos preset, by group and then name.
pub const HOROS_VR_PRESETS: &[HorosVrPreset] = &[
    HorosVrPreset { name: "High Contrast", group: "Basic", kind: HorosVrKind::Classic { wl: 304.16705, ww: 269.9179, clut: "VR Muscles-Bones", opacity: "Logarithmic Table" } },
    HorosVrPreset { name: "Low Contrast", group: "Basic", kind: HorosVrKind::Classic { wl: 304.16705, ww: 269.9179, clut: "VR Muscles-Bones", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Mid Contrast", group: "Basic", kind: HorosVrKind::Classic { wl: 257.05038, ww: 296.28323, clut: "VR Muscles-Bones", opacity: "Linear Table" } },
    HorosVrPreset { name: "No Shading", group: "Basic", kind: HorosVrKind::Classic { wl: 257.05038, ww: 296.28323, clut: "VR Muscles-Bones", opacity: "Linear Table" } },
    HorosVrPreset { name: "Black & White", group: "Bone CT", kind: HorosVrKind::Classic { wl: 166.27124, ww: 176.72563, clut: "No CLUT", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Bone + Skin", group: "Bone CT", kind: HorosVrKind::Advanced(&[(-713.844, 0.0, 0.42801556, 0.0, 0.0), (-653.9807, 0.0, 0.42801556, 0.0, 0.043680934), (-640.24927, 0.0, 0.42801556, 0.0, 0.08409981), (-590.33484, 0.0, 0.42801556, 0.0, 0.043680934), (-544.6476, 0.0, 0.42801556, 0.0, 0.043680934), (72.29489, 0.0, 0.0, 0.0, 0.0), (164.57277, 1.0, 0.0, 0.0, 0.11155585), (262.67883, 1.0, 0.99920654, 0.0, 0.11155585), (333.10153, 1.0, 1.0, 1.0, 0.11155585)]) },
    HorosVrPreset { name: "Bone + Skin II", group: "Bone CT", kind: HorosVrKind::Advanced(&[(-713.844, 0.0719768, 0.9942016, 1.0, 0.0), (-653.9807, 0.0719768, 0.9942016, 1.0, 0.043680934), (-640.24927, 0.0719768, 0.9942016, 1.0, 0.08409981), (-590.33484, 0.0719768, 0.9942016, 1.0, 0.043680934), (-544.6476, 0.0719768, 0.9942016, 1.0, 0.043680934), (66.72595, 0.0, 0.0, 0.0, 0.0), (84.34326, 1.0, 0.0, 0.0, 0.035720874), (366.8341, 1.0, 0.99920654, 0.0, 0.4160249), (1585.4342, 1.0, 1.0, 1.0, 0.6225207)]) },
    HorosVrPreset { name: "Dark Bone", group: "Bone CT", kind: HorosVrKind::Advanced(&[(-812.0496, 0.0, 1.0, 1.0, 0.0), (-622.0498, 0.0, 1.0, 1.0, 0.02699994), (-420.05, 0.0, 1.0, 1.0, 0.13299987), (-262.84738, 0.0, 1.0, 1.0, 0.0), (46.733612, 0.0, 0.0, 0.0, 0.0), (134.97621, 1.0, 1.0, 1.0, 0.0676), (244.7269, 0.2, 0.2, 0.2, 0.28090256)]) },
    HorosVrPreset { name: "Glossy", group: "Bone CT", kind: HorosVrKind::Classic { wl: 163.47519, ww: 133.55328, clut: "VR Bones", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Glossy II", group: "Bone CT", kind: HorosVrKind::Classic { wl: 145.89743, ww: 137.93507, clut: "VR Bones", opacity: "Smooth Table" } },
    HorosVrPreset { name: "Gold Bone", group: "Bone CT", kind: HorosVrKind::Advanced(&[(-812.0496, 0.0, 1.0, 1.0, 0.0), (-622.0498, 0.0, 1.0, 1.0, 0.02699994), (-420.05, 0.0, 1.0, 1.0, 0.13299987), (-262.84738, 0.0, 1.0, 1.0, 0.0), (-104.60327, 0.0, 0.0, 0.0, 0.0), (266.51865, 1.0, 0.9992523, 0.0, 0.0676), (728.0978, 1.0, 0.9992523, 0.0, 0.28090256)]) },
    HorosVrPreset { name: "Pencil", group: "Bone CT", kind: HorosVrKind::Classic { wl: 381.52954, ww: 640.47156, clut: "No CLUT", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Soft", group: "Bone CT", kind: HorosVrKind::Classic { wl: 163.47519, ww: 133.55328, clut: "VR Bones", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Yellow Bone", group: "Bone CT", kind: HorosVrKind::Advanced(&[(-812.0496, 0.0, 1.0, 1.0, 0.0), (-622.0498, 0.0, 1.0, 1.0, 0.02699994), (-420.05, 0.0, 1.0, 1.0, 0.13299987), (-262.84738, 0.0, 1.0, 1.0, 0.0), (50.735962, 0.0, 0.0, 0.0, 0.0), (123.51996, 1.0, 0.9992523, 0.0, 0.0676), (214.04431, 1.0, 0.9992523, 0.0, 0.28090256)]) },
    HorosVrPreset { name: "Airways", group: "Soft Tissue CT", kind: HorosVrKind::Advanced(&[(-643.78107, 0.0, 0.6053712, 0.70577556, 0.0), (-584.6589, 0.0, 0.6053712, 0.70577556, 0.07253141), (-382.65924, 0.0, 0.6053712, 0.70577556, 0.22060992), (-235.15527, 0.0, 0.6053712, 0.70577556, 0.0)]) },
    HorosVrPreset { name: "Airways II", group: "Soft Tissue CT", kind: HorosVrKind::Advanced(&[(-742.11304, 0.0, 0.6053712, 0.70577556, 0.0), (-682.99097, 0.0, 0.6053712, 0.70577556, 0.0024321164), (-480.9917, 0.0, 0.6053712, 0.70577556, 0.06234564), (-333.48758, 0.0, 0.6053712, 0.70577556, 0.0)]) },
    HorosVrPreset { name: "Red on White", group: "Soft Tissue CT", kind: HorosVrKind::Classic { wl: 372.8383, ww: 449.3427, clut: "VR Red Vessels", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Skin On Blue", group: "Soft Tissue CT", kind: HorosVrKind::Advanced(&[(-923.2499, 0.9878538, 1.0, 1.0, 0.0), (-733.25037, 0.9878538, 1.0, 1.0, 0.0075077007), (-531.2505, 0.9878538, 1.0, 1.0, 0.07335691), (-372.82068, 0.9878538, 1.0, 1.0, 0.0), (142.25903, 0.0, 0.0, 0.0, 0.0), (332.25928, 1.0, 0.0, 0.0, 0.13202026), (534.2588, 1.0, 0.99920654, 0.0, 0.31778123), (679.2588, 1.0, 1.0, 1.0, 0.9406553)]) },
    HorosVrPreset { name: "Skin On Blue II", group: "Soft Tissue CT", kind: HorosVrKind::Advanced(&[(-923.2499, 0.9878538, 1.0, 1.0, 0.0), (-733.25037, 0.9878538, 1.0, 1.0, 0.0075077007), (-531.2505, 0.9878538, 1.0, 1.0, 0.07335691), (-372.82068, 0.9878538, 1.0, 1.0, 0.0), (142.25903, 0.0, 0.0, 0.0, 0.0), (332.25928, 1.0, 0.0, 0.0, 0.13202026), (534.2588, 1.0, 0.99920654, 0.0, 0.31778123), (679.2588, 1.0, 1.0, 1.0, 0.9406553)]) },
    HorosVrPreset { name: "Soft + Skin", group: "Soft Tissue CT", kind: HorosVrKind::Advanced(&[(-643.78107, 0.0, 0.0, 0.0, 0.0), (-584.6589, 1.0, 0.0, 0.0, 0.07253141), (-382.65924, 1.0, 0.99920654, 0.0, 0.22060992), (-237.65839, 1.0, 1.0, 1.0, 0.26936093), (-75.40607, 0.0, 0.0, 0.0, 0.0), (114.59412, 1.0, 0.0, 0.0, 0.078017765), (316.59363, 1.0, 0.99920654, 0.0, 0.08352097), (461.59375, 1.0, 1.0, 1.0, 0.08352097)]) },
    HorosVrPreset { name: "Soft + Skin II", group: "Soft Tissue CT", kind: HorosVrKind::Advanced(&[(-643.78107, 0.0, 0.6053712, 0.70577556, 0.0), (-584.6589, 0.0, 0.6053712, 0.70577556, 0.07253141), (-382.65924, 0.0, 0.6053712, 0.70577556, 0.22060992), (-235.15527, 0.0, 0.6053712, 0.70577556, 0.0), (-75.40607, 0.0, 0.0, 0.0, 0.0), (114.59412, 1.0, 0.0, 0.0, 0.078017765), (316.59363, 1.0, 0.99920654, 0.0, 0.08352097), (461.59375, 1.0, 1.0, 1.0, 0.08352097)]) },
    HorosVrPreset { name: "Soft + Skin III", group: "Soft Tissue CT", kind: HorosVrKind::Advanced(&[(-643.78107, 0.0, 0.6053712, 0.70577556, 0.0), (-584.6589, 0.0, 0.6053712, 0.70577556, 0.07253141), (-382.65924, 0.0, 0.6053712, 0.70577556, 0.22060992), (-235.15527, 0.0, 0.6053712, 0.70577556, 0.0), (-75.40607, 0.0, 0.0, 0.0, 0.0), (114.59412, 1.0, 0.0, 0.0, 0.078017765), (316.59363, 1.0, 0.99920654, 0.0, 0.08352097), (461.59375, 1.0, 1.0, 1.0, 0.08352097)]) },
    HorosVrPreset { name: "Soft On Blue", group: "Soft Tissue CT", kind: HorosVrKind::Classic { wl: 372.8383, ww: 449.3427, clut: "VR Muscles-Bones", opacity: "Linear Table" } },
    HorosVrPreset { name: "Soft on White", group: "Soft Tissue CT", kind: HorosVrKind::Classic { wl: 372.8383, ww: 449.3427, clut: "VR Muscles-Bones", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Standard", group: "Soft Tissue CT", kind: HorosVrKind::Classic { wl: 199.6426, ww: 243.73239, clut: "VR Muscles-Bones", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Vascular", group: "Soft Tissue CT", kind: HorosVrKind::Classic { wl: 362.95044, ww: 388.8092, clut: "Stern", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Vascular II", group: "Soft Tissue CT", kind: HorosVrKind::Classic { wl: 262.36008, ww: 189.62798, clut: "VR Red Vessels", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Vascular III", group: "Soft Tissue CT", kind: HorosVrKind::Classic { wl: 341.69717, ww: 284.4662, clut: "VR Muscles-Bones", opacity: "Logarithmic Inverse Table" } },
    HorosVrPreset { name: "Vascular IV", group: "Soft Tissue CT", kind: HorosVrKind::Classic { wl: 310.9742, ww: 272.5304, clut: "VR Red Vessels", opacity: "Linear Table" } },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn named(n: &str) -> &'static HorosVrPreset {
        HOROS_VR_PRESETS.iter().find(|p| p.name == n).unwrap()
    }

    // From Ruthos vr_presets.rs tests.
    #[test]
    fn every_horos_preset_reads() {
        assert_eq!(HOROS_VR_PRESETS.len(), 29);
        let groups: std::collections::BTreeSet<&str> = HOROS_VR_PRESETS.iter().map(|p| p.group).collect();
        assert_eq!(groups.into_iter().collect::<Vec<_>>(), ["Basic", "Bone CT", "Soft Tissue CT"]);
        for p in HOROS_VR_PRESETS {
            let pts = p.points();
            assert!(pts.windows(2).all(|w| w[0].0 <= w[1].0), "{} in order", p.name);
            assert!(pts.iter().all(|s| s.1.iter().all(|c| (0.0..=1.0).contains(c))), "{}", p.name);
            let (w, stops) = p.window_and_stops();
            assert!(w.width > 0.0 && stops.len() == pts.len(), "{}", p.name);
            if let HorosVrKind::Classic { clut, .. } = p.kind {
                assert!(clut == "No CLUT" || ColourTableBook::table_named(clut).is_some(), "{clut}");
            }
        }
    }

    // From Ruthos vr_presets.rs tests.
    #[test]
    fn an_advanced_preset_squares_its_curves() {
        let p = named("Bone + Skin").points();
        assert_eq!(p.len(), 9, "five points and four");
        assert!((p[0].0 + 713.844).abs() < 0.01 && p[0].1[3] == 0.0);
        // y = 0.334 on the bone curve, so 0.1116 once squared.
        let last = p.last().unwrap();
        assert!((last.0 - 333.10).abs() < 0.01);
        assert!((last.1[3] - 0.334f32.powi(2)).abs() < 1e-3, "{}", last.1[3]);
    }

    // From Ruthos vr_presets.rs tests.
    #[test]
    fn a_classic_preset_spans_its_window() {
        let p = named("Mid Contrast").points();
        let (low, high) = (p[0], *p.last().unwrap());
        assert!((low.0 - (257.05 - 296.28 / 2.0)).abs() < 0.01);
        assert!((high.0 - (257.05 + 296.28 / 2.0)).abs() < 0.01);
        assert_eq!((low.1[3], high.1[3]), (0.0, 1.0), "linear: clear to opaque");
        let middle = TABLE_STEPS / 2;
        assert!(named("High Contrast").points()[middle].1[3] > 0.7);
        assert!(named("Low Contrast").points()[middle].1[3] < 0.3);
        let grey = named("Pencil").points()[middle].1;
        assert!(grey[0] == grey[1] && grey[1] == grey[2], "no colour table is grey");
    }
}
