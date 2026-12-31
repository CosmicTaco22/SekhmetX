//! Dual-Energy / Spectral CT Toolkit (Beta).
//!
//! Implements pure-Rust two-material (Water / Iodine) Alvarez-Macovski spectral CT
//! decomposition using tabulated NIST XCOM mass attenuation coefficients across
//! `40–190 keV`:
//! - **Virtual Monoenergetic Images (VMI, 40–190 keV)**
//! - **Virtual Non-Contrast (VNC)**
//! - **Quantitative Iodine Concentration Overlay (`mg/mL`)**
//! - **Uric Acid vs. Calcium Differentiation** (renal calculi & gout tophi)

use crate::dicom_index::{Series, Study};

/// Visual display mode in the Dual-Energy / Spectral CT toolkit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpectralMapMode {
    #[default]
    VirtualMonoenergetic,
    VirtualNonContrast,
    IodineOverlay,
    StoneGoutDiff,
}

impl SpectralMapMode {
    pub const ALL: [Self; 4] = [
        Self::VirtualMonoenergetic,
        Self::VirtualNonContrast,
        Self::IodineOverlay,
        Self::StoneGoutDiff,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::VirtualMonoenergetic => {
                crate::i18n::l("Virtual Monoenergetic (VMI)", "Monoenergética Virtual (VMI)")
            }
            Self::VirtualNonContrast => {
                crate::i18n::l("Virtual Non-Contrast (VNC)", "Sin Contraste Virtual (VNC)")
            }
            Self::IodineOverlay => {
                crate::i18n::l("Iodine Map (mg/mL)", "Mapa de Yodo (mg/mL)")
            }
            Self::StoneGoutDiff => crate::i18n::l(
                "Uric Acid vs. Calcium",
                "Ácido Úrico vs. Calcio",
            ),
        }
    }
}

/// Configuration for spectral CT reconstruction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualEnergyConfig {
    /// Low-energy tube voltage (kVp), typically `70–100`.
    pub low_kvp: f32,
    /// High-energy tube voltage (kVp), typically `135–150`.
    pub high_kvp: f32,
    /// Target monoenergetic photon energy in keV (`40.0..=190.0`).
    pub vmi_kev: f32,
    /// Display window level (HU) for grayscale VMI / VNC / background.
    pub window_level: f32,
    /// Display window width (HU) for grayscale VMI / VNC / background.
    pub window_width: f32,
    /// Minimum iodine concentration (`mg/mL`) highlighted in Iodine Overlay.
    pub iodine_threshold_mg_ml: f32,
    /// Upper display scale (`mg/mL`) for Iodine Overlay colour ramp.
    pub iodine_max_mg_ml: f32,
    /// Minimum high-kVp HU for Uric Acid vs. Calcium differentiation.
    pub stone_threshold_hu: f32,
    /// Dual-energy HU ratio (`HU_low / HU_high`) cutoff separating uric acid from calcium.
    /// Typically `~1.18–1.25` for 80/140 kVp or 100/Sn140 kVp.
    pub uric_acid_ratio_cutoff: f32,
}

impl Default for DualEnergyConfig {
    fn default() -> Self {
        Self {
            low_kvp: 80.0,
            high_kvp: 140.0,
            vmi_kev: 55.0,
            window_level: 40.0,
            window_width: 400.0,
            iodine_threshold_mg_ml: 0.8,
            iodine_max_mg_ml: 10.0,
            stone_threshold_hu: 150.0,
            uric_acid_ratio_cutoff: 1.22,
        }
    }
}

/// Auto-detected low-kVp / high-kVp series pair inside a CT study.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualEnergyPair {
    pub low_series_idx: usize,
    pub high_series_idx: usize,
    pub low_kvp: f32,
    pub high_kvp: f32,
}

/// Quantitative summary and rendered RGBA preview produced from a dual-energy slice pair.
#[derive(Debug, Clone)]
pub struct DualEnergySliceResult {
    pub width: usize,
    pub height: usize,
    /// Rendered RGBA8 image (`width * height * 4`).
    pub rgba: Vec<u8>,
    /// Mean iodine concentration (`mg/mL`) across enhancing pixels (`>= threshold`).
    pub mean_iodine_mg_ml: f32,
    /// Peak (99th percentile / max) iodine concentration (`mg/mL`).
    pub max_iodine_mg_ml: f32,
    /// Count of enhancing pixels above `iodine_threshold_mg_ml`.
    pub iodine_pixel_count: usize,
    /// Count of dense pixels classified as Uric Acid (`ratio < cutoff`).
    pub uric_acid_pixels: usize,
    /// Count of dense pixels classified as Calcium (`ratio >= cutoff`).
    pub calcium_pixels: usize,
    /// Mean `HU_low / HU_high` ratio over dense (`>= stone_threshold_hu`) pixels.
    pub mean_stone_de_ratio: Option<f32>,
    /// Mean VMI HU across non-air tissue (`HU_high > -500`).
    pub mean_vmi_hu: f32,
    /// Mean VNC HU across non-air tissue (`HU_high > -500`).
    pub mean_vnc_hu: f32,
}

/// NIST XCOM mass attenuation coefficient of liquid water `mu/rho` (`cm²/g`) at `kev` (`40..=190`).
pub fn mu_water(kev: f32) -> f32 {
    const TABLE: [(f32, f32); 9] = [
        (40.0, 0.2683),
        (50.0, 0.2269),
        (60.0, 0.2059),
        (70.0, 0.1929),
        (80.0, 0.1837),
        (100.0, 0.1707),
        (120.0, 0.1610),
        (150.0, 0.1505),
        (200.0, 0.1370),
    ];
    interp_table(&TABLE, kev.clamp(40.0, 190.0))
}

/// NIST XCOM mass attenuation coefficient of elemental iodine `mu/rho` (`cm²/g`) at `kev` (`40..=190`, above 33.2 keV K-edge).
pub fn mu_iodine(kev: f32) -> f32 {
    const TABLE: [(f32, f32); 9] = [
        (40.0, 22.29),
        (50.0, 12.32),
        (60.0, 7.579),
        (70.0, 5.012),
        (80.0, 3.510),
        (100.0, 1.942),
        (120.0, 1.212),
        (150.0, 0.696),
        (200.0, 0.374),
    ];
    interp_table(&TABLE, kev.clamp(40.0, 190.0))
}

fn interp_table(table: &[(f32, f32)], x: f32) -> f32 {
    if x <= table[0].0 {
        return table[0].1;
    }
    for w in table.windows(2) {
        if x <= w[1].0 {
            let t = (x - w[0].0) / (w[1].0 - w[0].0).max(1e-6);
            // Log-linear interpolation matches photon attenuation power-law accurately.
            let y0 = w[0].1.ln();
            let y1 = w[1].1.ln();
            return (y0 + t * (y1 - y0)).exp();
        }
    }
    table[table.len() - 1].1
}

/// Effective polychromatic beam energy (keV) approximated from tube peak voltage (kVp).
pub fn effective_energy_kev(kvp: f32) -> f32 {
    let k = kvp.clamp(60.0, 160.0);
    // Standard clinical CT filtration yields E_eff ≈ 0.60–0.65 × kVp (slightly higher for Sn-filtered 140–150 kVp).
    if k >= 145.0 {
        (k * 0.65).clamp(42.0, 115.0)
    } else {
        (k * 0.62).clamp(42.0, 115.0)
    }
}

/// Decomposes one voxel's `(hu_low, hu_high)` pair into `(water_density_g_cm3, iodine_mg_ml)`
/// using the exact 2×2 Alvarez-Macovski linear system.
#[inline]
pub fn decompose_water_iodine(
    hu_low: f32,
    hu_high: f32,
    e_low_kev: f32,
    e_high_kev: f32,
) -> (f32, f32) {
    let mw_l = mu_water(e_low_kev);
    let mi_l = mu_iodine(e_low_kev);
    let mw_h = mu_water(e_high_kev);
    let mi_h = mu_iodine(e_high_kev);

    let att_l = (hu_low * 0.001 + 1.0) * mw_l;
    let att_h = (hu_high * 0.001 + 1.0) * mw_h;

    let det = mw_l * mi_h - mi_l * mw_h;
    if det.abs() < 1e-9 {
        return (hu_high * 0.001 + 1.0, 0.0);
    }
    let rho_w = (att_l * mi_h - mi_l * att_h) / det;
    let rho_i_g_cm3 = (mw_l * att_h - att_l * mw_h) / det;
    (rho_w, rho_i_g_cm3 * 1000.0)
}

/// Computes Virtual Monoenergetic HU at `target_kev` from `(hu_low, hu_high)`.
#[inline]
pub fn compute_vmi_hu(
    hu_low: f32,
    hu_high: f32,
    e_low_kev: f32,
    e_high_kev: f32,
    target_kev: f32,
) -> f32 {
    let (rho_w, iodine_mg_ml) = decompose_water_iodine(hu_low, hu_high, e_low_kev, e_high_kev);
    let mw_t = mu_water(target_kev);
    let mi_t = mu_iodine(target_kev);
    let mu_t = rho_w * mw_t + (iodine_mg_ml * 0.001) * mi_t;
    1000.0 * (mu_t / mw_t - 1.0)
}

/// Computes Virtual Non-Contrast HU by subtracting positive iodine attenuation while
/// preserving unenhanced soft-tissue and fat attenuation.
#[inline]
pub fn compute_vnc_hu(hu_low: f32, hu_high: f32, e_low_kev: f32, e_high_kev: f32) -> f32 {
    let (rho_w, iodine_mg_ml) = decompose_water_iodine(hu_low, hu_high, e_low_kev, e_high_kev);
    if iodine_mg_ml <= 0.0 {
        // Non-iodinated tissue (fat, air, fluid): keep blended baseline HU without over-subtraction.
        return 0.5 * (hu_low + hu_high);
    }
    (1000.0 * (rho_w - 1.0)).clamp(-1024.0, 3071.0)
}

fn parse_kvp_from_series(s: &Series) -> Option<f32> {
    if !s.modality.eq_ignore_ascii_case("CT") || s.slices.len() < 4 {
        return None;
    }
    let d = s.description.to_ascii_lowercase();
    for (needle, kvp) in [
        ("sn150", 150.0),
        ("150kv", 150.0),
        ("150 kv", 150.0),
        ("sn140", 140.0),
        ("140kv", 140.0),
        ("140 kv", 140.0),
        ("135kv", 135.0),
        ("135 kv", 135.0),
        ("100kv", 100.0),
        ("100 kv", 100.0),
        ("90kv", 90.0),
        ("90 kv", 90.0),
        ("80kv", 80.0),
        ("80 kv", 80.0),
        ("70kv", 70.0),
        ("70 kv", 70.0),
    ] {
        if d.contains(needle) {
            return Some(kvp);
        }
    }
    if d.contains("low kv") || d.contains("low_kv") || d.contains("low energy") {
        return Some(80.0);
    }
    if d.contains("high kv") || d.contains("high_kv") || d.contains("high energy") {
        return Some(140.0);
    }
    None
}

/// Searches `study` for a paired Low-kVp and High-kVp CT acquisition.
pub fn detect_dual_energy_pair(study: &Study) -> Option<DualEnergyPair> {
    let mut tagged: Vec<(usize, f32, usize)> = study
        .series
        .iter()
        .enumerate()
        .filter_map(|(ri, s)| parse_kvp_from_series(s).map(|kvp| (ri, kvp, s.slices.len())))
        .collect();
    if tagged.len() < 2 {
        return None;
    }
    // Sort by kVp ascending, preferring larger slice counts on ties.
    tagged.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.2.cmp(&a.2)));
    let low = tagged.first().copied()?;
    let high = tagged
        .iter()
        .rev()
        .find(|&&(ri, kvp, _)| ri != low.0 && kvp - low.1 >= 25.0)
        .copied()?;
    Some(DualEnergyPair {
        low_series_idx: low.0,
        high_series_idx: high.0,
        low_kvp: low.1,
        high_kvp: high.1,
    })
}

#[inline]
fn window_to_u8(hu: f32, level: f32, width: f32) -> u8 {
    let w = width.max(1.0);
    let low = level - 0.5 * w;
    let t = ((hu - low) / w).clamp(0.0, 1.0);
    (t * 255.0).round() as u8
}

/// Hot amber/gold iodine colour ramp (`t` in `0..=1`).
#[inline]
fn iodine_ramp(t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let r = (180.0 + 75.0 * t).min(255.0) as u8;
    let g = (40.0 + 195.0 * t.powf(0.85)).min(255.0) as u8;
    let b = (15.0 + 160.0 * t.powf(2.2)).min(255.0) as u8;
    [r, g, b]
}

/// Computes spectral CT RGBA preview and quantitative metrics for a co-registered
/// `(hu_low, hu_high)` 2D slice pair.
pub fn compute_dual_energy_slice(
    hu_low: &[f32],
    hu_high: &[f32],
    width: usize,
    height: usize,
    mode: SpectralMapMode,
    cfg: &DualEnergyConfig,
) -> DualEnergySliceResult {
    let n = (width * height).min(hu_low.len()).min(hu_high.len());
    let mut rgba = vec![0u8; width * height * 4];

    let e_low = effective_energy_kev(cfg.low_kvp);
    let e_high = effective_energy_kev(cfg.high_kvp);

    let mut iodine_sum = 0.0f64;
    let mut iodine_max = 0.0f32;
    let mut iodine_count = 0usize;
    let mut uric_count = 0usize;
    let mut calcium_count = 0usize;
    let mut stone_ratio_sum = 0.0f64;
    let mut stone_count = 0usize;
    let mut vmi_sum = 0.0f64;
    let mut vnc_sum = 0.0f64;
    let mut tissue_count = 0usize;

    for i in 0..n {
        let hl = hu_low[i];
        let hh = hu_high[i];
        let (_, iodine_mg) = decompose_water_iodine(hl, hh, e_low, e_high);
        let vmi = compute_vmi_hu(hl, hh, e_low, e_high, cfg.vmi_kev);
        let vnc = compute_vnc_hu(hl, hh, e_low, e_high);

        if hh > -500.0 {
            vmi_sum += vmi as f64;
            vnc_sum += vnc as f64;
            tissue_count += 1;
        }
        if iodine_mg >= cfg.iodine_threshold_mg_ml && hh > -200.0 && hh < 2000.0 {
            iodine_sum += iodine_mg as f64;
            if iodine_mg > iodine_max {
                iodine_max = iodine_mg;
            }
            iodine_count += 1;
        }
        let is_stone = hh >= cfg.stone_threshold_hu && hl >= cfg.stone_threshold_hu * 0.7;
        let de_ratio = if is_stone && hh.abs() > 1.0 {
            let r = hl / hh;
            stone_ratio_sum += r as f64;
            stone_count += 1;
            if r < cfg.uric_acid_ratio_cutoff {
                uric_count += 1;
            } else {
                calcium_count += 1;
            }
            Some(r)
        } else {
            None
        };

        let px = match mode {
            SpectralMapMode::VirtualMonoenergetic => {
                let g = window_to_u8(vmi, cfg.window_level, cfg.window_width);
                [g, g, g, 255]
            }
            SpectralMapMode::VirtualNonContrast => {
                let g = window_to_u8(vnc, cfg.window_level, cfg.window_width);
                [g, g, g, 255]
            }
            SpectralMapMode::IodineOverlay => {
                let g = window_to_u8(vnc, cfg.window_level, cfg.window_width);
                if iodine_mg >= cfg.iodine_threshold_mg_ml && hh > -200.0 {
                    let t = ((iodine_mg - cfg.iodine_threshold_mg_ml)
                        / (cfg.iodine_max_mg_ml - cfg.iodine_threshold_mg_ml).max(0.5))
                    .clamp(0.0, 1.0);
                    let [cr, cg, cb] = iodine_ramp(t);
                    let alpha = 0.35 + 0.55 * t;
                    let blend = |bg: u8, fg: u8| -> u8 {
                        ((bg as f32) * (1.0 - alpha) + (fg as f32) * alpha)
                            .round()
                            .clamp(0.0, 255.0) as u8
                    };
                    [blend(g, cr), blend(g, cg), blend(g, cb), 255]
                } else {
                    [g, g, g, 255]
                }
            }
            SpectralMapMode::StoneGoutDiff => {
                let g = window_to_u8(hh, cfg.window_level, cfg.window_width);
                if let Some(r) = de_ratio {
                    if r < cfg.uric_acid_ratio_cutoff {
                        // Uric Acid: vivid magenta/red
                        [245, 55, 130, 255]
                    } else {
                        // Calcium / Hydroxyapatite: vivid cyan/blue
                        [45, 195, 255, 255]
                    }
                } else {
                    [g, g, g, 255]
                }
            }
        };
        let off = i * 4;
        rgba[off..off + 4].copy_from_slice(&px);
    }

    let mean_iodine = if iodine_count > 0 {
        (iodine_sum / iodine_count as f64) as f32
    } else {
        0.0
    };
    let mean_stone_de_ratio = if stone_count > 0 {
        Some((stone_ratio_sum / stone_count as f64) as f32)
    } else {
        None
    };
    let mean_vmi_hu = if tissue_count > 0 {
        (vmi_sum / tissue_count as f64) as f32
    } else {
        0.0
    };
    let mean_vnc_hu = if tissue_count > 0 {
        (vnc_sum / tissue_count as f64) as f32
    } else {
        0.0
    };

    DualEnergySliceResult {
        width,
        height,
        rgba,
        mean_iodine_mg_ml: mean_iodine,
        max_iodine_mg_ml: iodine_max,
        iodine_pixel_count: iodine_count,
        uric_acid_pixels: uric_count,
        calcium_pixels: calcium_count,
        mean_stone_de_ratio,
        mean_vmi_hu,
        mean_vnc_hu,
    }
}

/// Formats a concise structured summary suitable for pasting into the Report Editor.
pub fn format_spectral_report(cfg: &DualEnergyConfig, res: &DualEnergySliceResult) -> String {
    let mut lines = vec![format!(
        "DUAL-ENERGY / SPECTRAL CT ANALYSIS (Beta, {:.0}/{:.0} kVp):",
        cfg.low_kvp, cfg.high_kvp
    )];
    lines.push(format!(
        "- Virtual Monoenergetic ({:.0} keV): mean tissue {:.1} HU | Virtual Non-Contrast (VNC): {:.1} HU",
        cfg.vmi_kev, res.mean_vmi_hu, res.mean_vnc_hu
    ));
    if res.iodine_pixel_count > 0 {
        lines.push(format!(
            "- Iodine quantification (>= {:.1} mg/mL): mean {:.2} mg/mL, peak {:.2} mg/mL ({} px)",
            cfg.iodine_threshold_mg_ml,
            res.mean_iodine_mg_ml,
            res.max_iodine_mg_ml,
            res.iodine_pixel_count
        ));
    }
    if let Some(ratio) = res.mean_stone_de_ratio {
        let comp = if res.uric_acid_pixels > res.calcium_pixels {
            "predominantly uric acid"
        } else if res.calcium_pixels > res.uric_acid_pixels {
            "predominantly calcium-containing"
        } else {
            "mixed uric acid / calcium"
        };
        lines.push(format!(
            "- Stone / Crystal differentiation (>= {:.0} HU): mean DE ratio {:.2} ({comp}; uric acid {} px, calcium {} px)",
            cfg.stone_threshold_hu, ratio, res.uric_acid_pixels, res.calcium_pixels
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dicom_index::SliceRef;

    #[test]
    fn water_and_air_are_invariant_across_vmi_energies() {
        let e_low = effective_energy_kev(80.0);
        let e_high = effective_energy_kev(140.0);
        for kev in [40.0, 55.0, 70.0, 120.0, 190.0] {
            let water_vmi = compute_vmi_hu(0.0, 0.0, e_low, e_high, kev);
            assert!(water_vmi.abs() < 1e-2, "water at {kev} keV = {water_vmi}");
            let air_vmi = compute_vmi_hu(-1000.0, -1000.0, e_low, e_high, kev);
            assert!(
                (air_vmi + 1000.0).abs() < 1e-2,
                "air at {kev} keV = {air_vmi}"
            );
        }
    }

    #[test]
    fn iodine_solution_quantifies_concentration_and_boosts_low_kev_vmi() {
        let e_low = effective_energy_kev(80.0);
        let e_high = effective_energy_kev(140.0);
        // Synthesize 5 mg/mL (0.005 g/cm³) iodine in water (rho_w = 1.0).
        let c_true_g = 0.005f32;
        let hu_low = 1000.0 * ((mu_water(e_low) + c_true_g * mu_iodine(e_low)) / mu_water(e_low) - 1.0);
        let hu_high =
            1000.0 * ((mu_water(e_high) + c_true_g * mu_iodine(e_high)) / mu_water(e_high) - 1.0);

        let (rho_w, c_mg_ml) = decompose_water_iodine(hu_low, hu_high, e_low, e_high);
        assert!((rho_w - 1.0).abs() < 1e-3);
        assert!((c_mg_ml - 5.0).abs() < 0.05, "got {c_mg_ml} mg/mL");

        let vmi_45 = compute_vmi_hu(hu_low, hu_high, e_low, e_high, 45.0);
        let vmi_140 = compute_vmi_hu(hu_low, hu_high, e_low, e_high, 140.0);
        assert!(vmi_45 > hu_low && vmi_45 > vmi_140 * 4.0);

        let vnc = compute_vnc_hu(hu_low, hu_high, e_low, e_high);
        assert!(vnc.abs() < 1.0, "VNC of pure water+iodine should return ~0 HU, got {vnc}");
    }

    #[test]
    fn differentiates_uric_acid_and_calcium_stones() {
        let cfg = DualEnergyConfig::default();
        // 4 pixels: background, uric acid stone (420/400 -> ratio 1.05), calcium stone (780/450 -> ratio 1.73), soft tissue
        let low = [40.0, 420.0, 780.0, 35.0];
        let high = [40.0, 400.0, 450.0, 35.0];
        let res = compute_dual_energy_slice(&low, &high, 2, 2, SpectralMapMode::StoneGoutDiff, &cfg);
        assert_eq!(res.uric_acid_pixels, 1);
        assert_eq!(res.calcium_pixels, 1);
        assert!(res.mean_stone_de_ratio.unwrap() > 1.2);
        // Pixel 1 should be magenta (uric acid), pixel 2 cyan (calcium).
        assert_eq!(&res.rgba[4..8], &[245, 55, 130, 255]);
        assert_eq!(&res.rgba[8..12], &[45, 195, 255, 255]);
    }

    #[test]
    fn detects_low_and_high_kvp_series_pair() {
        let mk = |desc: &str| Series {
            modality: "CT".into(),
            description: desc.into(),
            slices: (0..20).map(|_| SliceRef::default()).collect(),
            ..Default::default()
        };
        let study = Study {
            series: vec![mk("Scout"), mk("Abdomen 80kV"), mk("Abdomen Sn150kV")],
            ..Default::default()
        };
        let pair = detect_dual_energy_pair(&study).expect("dual-energy pair");
        assert_eq!(pair.low_series_idx, 1);
        assert_eq!(pair.high_series_idx, 2);
        assert_eq!(pair.low_kvp, 80.0);
        assert_eq!(pair.high_kvp, 150.0);
    }
}
