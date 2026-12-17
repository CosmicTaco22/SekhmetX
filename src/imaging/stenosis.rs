//! Vessel lumen, plaque & NASCET stenosis analysis along a Curved MPR centerline.
//!
//! Direct port of IsiX (`Modules/IsiXImaging/Sources/ViewerReconstruction/
//! StenosisMeasurement.swift`, `StenosisPlaque.swift`, and `StenosisSummary.swift`,
//! LGPL-3.0-or-later):
//! - Per-section lumen segmentation between `lower_fraction` and `upper_fraction` of
//!   the centerline intensity (with neck morphological opening and dark-tissue hole
//!   exclusion).
//! - Stent-strut ring detection (sharp and blurred readings, circle & ellipse fit,
//!   along-vessel consensus) so neointima inside a stent stays out of the lumen.
//! - Reference-anchored calcified plaque exclusion (plus optional blooming margin)
//!   and optional hand-erased strokes, never enlarging the lumen beyond what the
//!   centerline alone finds.
//! - NASCET stenosis by area and by minimum Feret diameter, against a single distal
//!   reference (carotid) or linearly interpolated proximal + distal references
//!   (coronary), plus coronary outer-wall plaque volume and 4 HU composition bands.

#![allow(dead_code)]

use rayon::prelude::*;

use crate::imaging::cpr::Straightened;
use crate::volume::{add3, cross3, dot3, len3, normalize3, scale3, sub3, Volume3D};

/// A transverse sampling frame along the vessel centerline in patient space (mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StenosisFrame {
    pub point: [f64; 3],
    pub tangent: [f64; 3],
    pub normal: [f64; 3],
}

impl StenosisFrame {
    pub fn new(point: [f64; 3], tangent: [f64; 3], normal: [f64; 3]) -> Self {
        Self { point, tangent, normal }
    }

    /// In-plane orthonormal axes `(x, y)` of the transverse section.
    pub fn axes(&self) -> ([f64; 3], [f64; 3]) {
        let x = normalize3(cross3(self.tangent, self.normal));
        let y = normalize3(cross3(x, self.tangent));
        (x, y)
    }
}

/// Vessel preset matching IsiX `Stenosis.Vessel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Vessel {
    Carotid,
    Coronary,
}

/// HU boundaries for coronary outer-wall and plaque composition (`StenosisPlaque.swift`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaqueLimits {
    /// Below this (HU) is epicardial fat where the outer vessel wall ends (`-30` HU).
    pub fat: f32,
    /// Upper HU limits for `[lipid/necrotic, fibro-fatty, fibrous]`; above `bands[2]` is calcium.
    pub bands: [f32; 3],
}

impl Default for PlaqueLimits {
    fn default() -> Self {
        Self {
            fat: -30.0,
            bands: Self::DEFAULT_BANDS,
        }
    }
}

impl PlaqueLimits {
    pub const DEFAULT_BANDS: [f32; 3] = [30.0, 130.0, 350.0];

    pub fn with_bands(bands: [f32; 3]) -> Self {
        let mut out = Self::default();
        if bands[0] > out.fat && bands[0] < bands[1] && bands[1] < bands[2] {
            out.bands = bands;
        }
        out
    }
}

/// Measurement settings matching IsiX `Stenosis.Settings`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StenosisSettings {
    /// Step between consecutive transverse sections along the centerline (mm).
    pub step: f64,
    /// In-plane sampling spacing of each section (mm).
    pub pixel: f64,
    /// Maximum lumen radius from the centerline (mm).
    pub max_radius: f64,
    /// Lumen edge as a fraction of each section's centerline intensity (`0.5`).
    pub lower_fraction: f64,
    /// Calcium threshold as a fraction of centerline and reference contrast (`1.6`, range `1.3..=2.0`).
    pub upper_fraction: f64,
    /// Extra margin excluded around detected calcium (mm, default `0.0`).
    pub calcium_margin: f64,
    /// Minimum 8-connected area (mm²) for a bright region to count as calcium (`0.5`).
    pub smallest_calcium: f64,
    /// Minimum centerline intensity (HU) to count as contrast-filled lumen (`150` carotid, `130` coronary).
    pub minimum_lumen_value: f32,
    /// Neck opening radius (mm) to separate touching vessels/side branches (`0.5` carotid, `0.3` coronary).
    pub neck: f64,
    pub vessel: Vessel,
    pub plaque: Option<PlaqueLimits>,
}

impl Default for StenosisSettings {
    fn default() -> Self {
        Self::for_vessel(Vessel::Carotid)
    }
}

impl StenosisSettings {
    pub const CALCIUM_LIMITS: (f64, f64) = (1.3, 2.0);

    pub fn for_vessel(vessel: Vessel) -> Self {
        let mut s = Self {
            step: 0.5,
            pixel: 0.1,
            max_radius: 8.0,
            lower_fraction: 0.5,
            upper_fraction: 1.6,
            calcium_margin: 0.0,
            smallest_calcium: 0.5,
            minimum_lumen_value: 150.0,
            neck: 0.5,
            vessel: Vessel::Carotid,
            plaque: None,
        };
        s.measure_as(vessel);
        s
    }

    pub fn measure_as(&mut self, vessel: Vessel) {
        self.vessel = vessel;
        match vessel {
            Vessel::Carotid => {
                self.max_radius = 8.0;
                self.minimum_lumen_value = 150.0;
                self.neck = 0.5;
                self.plaque = None;
            }
            Vessel::Coronary => {
                self.max_radius = 4.0;
                self.minimum_lumen_value = 130.0;
                self.neck = 0.3;
                if self.plaque.is_none() {
                    self.plaque = Some(PlaqueLimits::default());
                }
            }
        }
    }
}

/// Hand-erased round brush stroke in patient space (mm).
#[derive(Debug, Clone, PartialEq)]
pub struct Erasure {
    pub points: Vec<[f64; 3]>,
    pub radius: f64,
}

/// Cause when a contrast-bearing section loses its entire lumen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LumenTaken {
    ByCalcium,
    ByHand,
}

/// Outer vessel wall and plaque areas for one section (`Stenosis.Wall`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wall {
    pub vessel_area: f64,
    pub plaque_area: f64,
    /// `[lipid/necrotic, fibro-fatty, fibrous, calcium]` areas in mm².
    pub band_areas: [f64; 4],
}

/// Aggregated plaque volume and composition along a stretch (`Stenosis.Plaque`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plaque {
    pub vessel_volume: f64,
    pub lumen_volume: f64,
    pub plaque_volume: f64,
    /// `[lipid/necrotic, fibro-fatty, fibrous, calcium]` volumes in mm³.
    pub band_volumes: [f64; 4],
    pub section_count: usize,
    pub without_wall_count: usize,
    pub limits: PlaqueLimits,
}

impl Plaque {
    /// Share of total vessel volume taken by plaque (%).
    pub fn burden(&self) -> f64 {
        if self.vessel_volume > 0.0 {
            self.plaque_volume / self.vessel_volume * 100.0
        } else {
            0.0
        }
    }

    /// Share of plaque volume in each HU band (%).
    pub fn band_shares(&self) -> [f64; 4] {
        if self.plaque_volume > 0.0 {
            self.band_volumes.map(|v| v / self.plaque_volume * 100.0)
        } else {
            [0.0; 4]
        }
    }
}

/// One measured transverse section along the stretch (`Stenosis.Section`).
#[derive(Debug, Clone)]
pub struct StenosisSection {
    /// Column index into `Straightened::path` (when measured from a CPR).
    pub col: usize,
    /// Distance from the start of the stretch (mm).
    pub position_mm: f64,
    /// Normalized position `0.0..=1.0` on the whole centerline.
    pub relative_position: f64,
    pub frame: StenosisFrame,
    /// Cross-sectional lumen area (mm²); `0.0` when invalid.
    pub area_mm2: f64,
    /// Minimum Feret diameter (mm).
    pub min_diameter_mm: f64,
    /// Centerline median intensity (HU).
    pub center_value: f32,
    /// Reference contrast used for calcium discrimination.
    pub contrast: f32,
    /// Lumen outer contour in patient space (mm).
    pub contour: Vec<[f64; 3]>,
    /// Excluded inner-hole contours in patient space (mm).
    pub hole_contours: Vec<Vec<[f64; 3]>>,
    pub corrected: bool,
    pub lumen_taken: Option<LumenTaken>,
    pub calcium_beside: bool,
    pub strut_ring_missed: bool,
    pub stretch_holds_stent: bool,
    pub wall: Option<Wall>,
}

impl StenosisSection {
    pub fn is_valid(&self) -> bool {
        self.area_mm2 > 0.0
    }

    /// Equivalent circular diameter `sqrt(4A / pi)` in mm.
    pub fn equivalent_diameter_mm(&self) -> f64 {
        (4.0 * self.area_mm2 / std::f64::consts::PI).sqrt()
    }
}

/// Sampling location along a stretch (`Stenosis.Place`).
#[derive(Debug, Clone)]
pub struct Place {
    pub col: usize,
    pub position: f64,
    pub relative_position: f64,
    pub frame: StenosisFrame,
    pub erasures: Vec<Erasure>,
}

/// One reference side along the stretch (`Stenosis.ReferenceSide`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReferenceSide {
    pub range: (f64, f64),
    pub position: f64,
    pub area: f64,
    pub diameter: f64,
}

/// Stenosis measurement result matching IsiX `Stenosis.Result`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StenosisResult {
    pub minimum_area: f64,
    pub minimum_position: f64,
    pub minimum_index: usize,
    pub reference_area: f64,
    pub mean_area: f64,
    pub nascet_by_area: f64,
    pub minimum_diameter: f64,
    pub equivalent_diameter: f64,
    pub reference_diameter: f64,
    pub nascet_by_diameter: f64,
    pub minimum_corrected: bool,
    pub minimum_diameter_corrected: bool,
    pub reference_corrected: bool,
    pub corrected_count: usize,
    pub taken_by_calcium_count: usize,
    pub taken_by_hand_count: usize,
    pub taken_by_calcium_outside_reference: bool,
    pub sections_with_contrast: usize,
    pub calcium_beside_count: usize,
    pub minimum_calcium_beside: bool,
    pub contrast: f64,
    pub strut_ring_missed_count: usize,
    pub minimum_strut_ring_missed: bool,
    pub reference_strut_ring_missed: bool,
    pub proximal_reference: Option<ReferenceSide>,
    pub distal_reference: Option<ReferenceSide>,
}

/// Complete profile returned for the Curved MPR window.
#[derive(Debug, Clone)]
pub struct StenosisProfile {
    pub sections: Vec<StenosisSection>,
    pub stretch_length_mm: f64,
    pub settings: StenosisSettings,
    pub reference: (f64, f64),
    pub proximal_reference: Option<(f64, f64)>,
    pub result: StenosisResult,
    pub plaque: Option<Plaque>,
}

impl StenosisProfile {
    /// Column index of the narrowest lumen (MLA).
    pub fn min_col(&self) -> usize {
        self.sections
            .get(self.result.minimum_index)
            .map(|s| s.col)
            .unwrap_or(0)
    }

    /// Plain-language copyable report summary matching IsiX `StenosisSummary`.
    pub fn summary_text(&self) -> String {
        let t = crate::i18n::l;
        let r = &self.result;
        let bound = r.taken_by_calcium_outside_reference;
        let marked = |line: String, corrected: bool, at_least: bool| -> String {
            let mut s = line;
            if corrected {
                s.push_str(" *");
            }
            if at_least {
                s.push_str(" †");
            }
            s
        };
        let by_area = r.minimum_corrected || r.reference_corrected;
        let by_diam = r.minimum_diameter_corrected || r.reference_corrected;
        let mut lines = Vec::new();
        let is_coronary = self.settings.vessel == Vessel::Coronary
            && r.proximal_reference.is_some()
            && r.distal_reference.is_some();

        if is_coronary {
            lines.push(format!(
                "{}: {:.1} mm",
                t("Coronary stenosis, curved MPR stretch", "Estenosis coronaria, tramo MPR curva"),
                self.stretch_length_mm
            ));
            let prox = r.proximal_reference.unwrap();
            let dist = r.distal_reference.unwrap();
            lines.push(marked(
                format!("{}: {:.0}%", t("Stenosis by diameter", "Estenosis por diámetro"), r.nascet_by_diameter),
                by_diam,
                bound,
            ));
            lines.push(marked(
                format!(
                    "{}: {:.2} mm ({} {:.2} mm)",
                    t("Minimum diameter", "Diámetro mínimo"),
                    r.minimum_diameter,
                    t("equivalent", "equivalente"),
                    r.equivalent_diameter
                ),
                r.minimum_diameter_corrected,
                bound,
            ));
            lines.push(marked(
                format!(
                    "{}: {:.2} mm ({} {:.2} mm, {} {:.2} mm)",
                    t("Reference diameter", "Diámetro de referencia"),
                    r.reference_diameter,
                    t("proximal", "proximal"),
                    prox.diameter,
                    t("distal", "distal"),
                    dist.diameter
                ),
                r.reference_corrected,
                false,
            ));
            lines.push(marked(
                format!("{}: {:.0}%", t("Stenosis by area", "Estenosis por área"), r.nascet_by_area),
                by_area,
                bound,
            ));
            lines.push(marked(
                format!(
                    "{}: {:.1} mm² @ {:.1} mm",
                    t("Minimum area", "Área mínima"),
                    r.minimum_area,
                    r.minimum_position
                ),
                r.minimum_corrected,
                bound,
            ));
            lines.push(marked(
                format!(
                    "{}: {:.1} mm² ({} {:.1} mm², {} {:.1} mm²)",
                    t("Reference area", "Área de referencia"),
                    r.reference_area,
                    t("proximal", "proximal"),
                    prox.area,
                    t("distal", "distal"),
                    dist.area
                ),
                r.reference_corrected,
                false,
            ));
        } else {
            lines.push(format!(
                "{}: {:.1} mm",
                t("Stenosis, curved MPR stretch", "Estenosis, tramo MPR curva"),
                self.stretch_length_mm
            ));
            lines.push(marked(
                format!(
                    "{}: {:.1} mm² @ {:.1} mm",
                    t("Minimum area", "Área mínima"),
                    r.minimum_area,
                    r.minimum_position
                ),
                r.minimum_corrected,
                bound,
            ));
            lines.push(marked(
                format!(
                    "{}: {:.1} mm² ({:.1}–{:.1} mm)",
                    t("Reference area", "Área de referencia"),
                    r.reference_area,
                    self.reference.0,
                    self.reference.1
                ),
                r.reference_corrected,
                false,
            ));
            lines.push(marked(
                format!("{}: {:.0}%", t("NASCET by area", "NASCET por área"), r.nascet_by_area),
                by_area,
                bound,
            ));
            lines.push(marked(
                format!(
                    "{}: {:.2} mm ({} {:.2} mm)",
                    t("Minimum diameter", "Diámetro mínimo"),
                    r.minimum_diameter,
                    t("equivalent", "equivalente"),
                    r.equivalent_diameter
                ),
                r.minimum_diameter_corrected || r.minimum_corrected,
                bound,
            ));
            lines.push(marked(
                format!("{}: {:.2} mm", t("Reference diameter", "Diámetro de referencia"), r.reference_diameter),
                r.reference_corrected,
                false,
            ));
            lines.push(marked(
                format!("{}: {:.0}%", t("NASCET by diameter", "NASCET por diámetro"), r.nascet_by_diameter),
                by_diam,
                bound,
            ));
        }
        lines.push(format!(
            "{}: {:.1} mm²",
            t("Mean area of the stretch", "Área media del tramo"),
            r.mean_area
        ));

        if let Some(p) = &self.plaque {
            let shares = p.band_shares();
            let b = p.limits.bands;
            lines.push(format!(
                "{}: {:.1} mm³ ({:.0}% {} {:.1} mm³)",
                t("Plaque volume", "Volumen de placa"),
                p.plaque_volume,
                p.burden(),
                t("of vessel", "del vaso"),
                p.vessel_volume
            ));
            lines.push(format!(
                "  {} (<{:.0} HU): {:.1} mm³ ({:.0}%)",
                t("Lipid/necrotic", "Lípido/necrótico"),
                b[0],
                p.band_volumes[0],
                shares[0]
            ));
            lines.push(format!(
                "  {} ({:.0}–{:.0} HU): {:.1} mm³ ({:.0}%)",
                t("Fibro-fatty", "Fibrolipídico"),
                b[0],
                b[1],
                p.band_volumes[1],
                shares[1]
            ));
            lines.push(format!(
                "  {} ({:.0}–{:.0} HU): {:.1} mm³ ({:.0}%)",
                t("Fibrous", "Fibroso"),
                b[1],
                b[2],
                p.band_volumes[2],
                shares[2]
            ));
            lines.push(format!(
                "  {} (>{:.0} HU): {:.1} mm³ ({:.0}%)",
                t("Calcium", "Calcio"),
                b[2],
                p.band_volumes[3],
                shares[3]
            ));
        }

        if r.taken_by_calcium_count > 0 {
            lines.push(format!(
                "{}: {}",
                t("Sections excluded by dense calcium", "Secciones excluidas por calcio denso"),
                r.taken_by_calcium_count
            ));
        }
        lines.push(format!(
            "{}: {:.0}% · {}: {:.0}% ({:.0} HU){}",
            t("Lumen edge", "Borde luminal"),
            self.settings.lower_fraction * 100.0,
            t("Calcium limit", "Límite de calcio"),
            self.settings.upper_fraction * 100.0,
            self.settings.upper_fraction * r.contrast,
            if self.settings.calcium_margin > 0.0 {
                format!(" · {} {:.1} mm", t("margin", "margen"), self.settings.calcium_margin)
            } else {
                String::new()
            }
        ));
        lines.join("\n")
    }
}

/// High-level entry point wired from Curved MPR (`src/app/cpr_view.rs`).
pub fn analyze_vessel_stenosis(
    vol: &Volume3D,
    straight: &Straightened,
    settings: StenosisSettings,
) -> Option<StenosisProfile> {
    let n_cols = straight.path.len();
    if straight.length_mm < 2.0 || n_cols < 3 {
        return None;
    }
    let stretch = straight.length_mm;
    let count = ((stretch / settings.step).floor() as usize + 1).clamp(3, 400);
    let places: Vec<Place> = (0..count)
        .map(|i| {
            let position = (i as f64 * settings.step).min(stretch);
            let rel = (position / stretch).clamp(0.0, 1.0);
            let col = ((rel * (n_cols - 1) as f64).round() as usize).min(n_cols - 1);
            let a = straight.path[col.saturating_sub(1)];
            let b = straight.path[(col + 1).min(n_cols - 1)];
            let tangent = normalize3(sub3(b, a));
            let normal = straight.normals[col];
            Place {
                col,
                position,
                relative_position: rel,
                frame: StenosisFrame::new(straight.path[col], tangent, normal),
                erasures: Vec::new(),
            }
        })
        .collect();

    let distal_ref = default_reference(stretch);
    let proximal_ref = if settings.vessel == Vessel::Coronary {
        Some(default_proximal_reference(stretch))
    } else {
        None
    };

    let bg = vol.background_value();
    let sample = |p: [f64; 3]| vol.sample_lps(p).unwrap_or(bg);
    let (sections, _contrast) = measure_sections(&places, &settings, Some(distal_ref), proximal_ref, None, &sample);

    let result = if let Some(prox) = proximal_ref {
        compute_result_two(&sections, prox, distal_ref)
            .or_else(|| compute_result(&sections, distal_ref))?
    } else {
        compute_result(&sections, distal_ref)?
    };

    let plaque = settings
        .plaque
        .and_then(|limits| compute_plaque(&sections, settings.step, limits));

    Some(StenosisProfile {
        sections,
        stretch_length_mm: stretch,
        settings,
        reference: distal_ref,
        proximal_reference: proximal_ref,
        result,
        plaque,
    })
}

// ---------------------------------------------------------------------------
// Core IsiX StenosisMeasurement.swift & StenosisPlaque.swift port
// ---------------------------------------------------------------------------

pub fn grid_size(settings: &StenosisSettings) -> usize {
    2 * (settings.max_radius / settings.pixel).round() as usize + 1
}

pub fn default_reference(stretch: f64) -> (f64, f64) {
    let width = (stretch / 4.0).clamp(2.0, 10.0).min(stretch);
    (stretch - width, stretch)
}

pub fn default_proximal_reference(stretch: f64) -> (f64, f64) {
    let width = (stretch / 4.0).clamp(2.0, 10.0).min(stretch);
    (0.0, width)
}

fn in_range(range: (f64, f64), pos: f64) -> bool {
    pos >= range.0 - 1e-9 && pos <= range.1 + 1e-9
}

pub fn center_value(values: &[f32], size: usize) -> f32 {
    median_around(values, size, (size / 2) * size + size / 2)
}

fn median_around(values: &[f32], size: usize, pixel: usize) -> f32 {
    let px = (pixel % size) as isize;
    let py = (pixel / size) as isize;
    let max_i = size as isize - 1;
    let mut around = Vec::with_capacity(25);
    for y in (py - 2).max(0)..=(py + 2).min(max_i) {
        for x in (px - 2).max(0)..=(px + 2).min(max_i) {
            around.push(values[y as usize * size + x as usize]);
        }
    }
    around.sort_by(|a, b| a.total_cmp(b));
    around[around.len() / 2]
}

fn median_slice(values: &[f32]) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    Some(sorted[sorted.len() / 2])
}

#[derive(Clone)]
struct LumenFound {
    mask: Vec<bool>,
    center_value: f32,
    seed: usize,
}

#[derive(Debug, Clone)]
pub struct Segmentation {
    pub mask: Vec<bool>,
    pub center_value: f32,
    pub lumen_taken: Option<LumenTaken>,
    pub calcium_beside: bool,
    pub erased_some: bool,
}

fn middle_value(values: &[f32], size: usize, settings: &StenosisSettings) -> Option<f32> {
    let mut whole = *settings;
    whole.upper_fraction = f64::INFINITY;
    let found = find_lumen_with_contrast(values, size, &whole, None)?;
    let depth = distance_transform(&found.mask, size, true);
    let mut deepest = found.seed;
    for (i, &d) in depth.iter().enumerate() {
        if d > depth[deepest] {
            deepest = i;
        }
    }
    Some(found.center_value.max(median_around(values, size, deepest)))
}

fn find_lumen_with_contrast(
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    contrast: Option<f32>,
) -> Option<LumenFound> {
    let verdict = match strut_ring(values, size, settings, contrast) {
        Some(beyond) => StrutVerdict::Told(beyond),
        None => StrutVerdict::None,
    };
    find_lumen(values, size, settings, &verdict)
}

fn find_lumen(
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    struts: &StrutVerdict,
) -> Option<LumenFound> {
    let beyond_struts = match struts {
        StrutVerdict::Told(b) => Some(b.as_slice()),
        _ => None,
    };
    let c = (size / 2) as isize;
    let pixels_per_mm = 1.0 / settings.pixel;
    let radius = settings.max_radius * pixels_per_mm;
    let r2 = radius * radius;
    let center = center_value(values, size);
    if center < settings.minimum_lumen_value || center <= 0.0 {
        return None;
    }
    let lower = settings.lower_fraction as f32 * center;
    let upper = if settings.upper_fraction.is_infinite() {
        f32::INFINITY
    } else {
        settings.upper_fraction as f32 * center
    };

    let mut inside = vec![false; size * size];
    for y in 0..size {
        let dy = (y as isize - c) as f64;
        for x in 0..size {
            let dx = (x as isize - c) as f64;
            let idx = y * size + x;
            let v = values[idx];
            inside[idx] = dx * dx + dy * dy <= r2
                && v >= lower
                && v <= upper
                && !beyond_struts.is_some_and(|b| b[idx]);
        }
    }
    let center_px = (size / 2) * size + size / 2;
    let seed = nearest_in_mask(&inside, size, center_px, pixels_per_mm as usize)?;

    let neck = settings.neck * pixels_per_mm;
    let dist_out = distance_transform(&inside, size, true);
    let eroded: Vec<bool> = dist_out.iter().map(|&d| d > neck).collect();
    let mut lumen = if let Some(core) = nearest_in_mask(&eroded, size, seed, neck as usize + 1) {
        let kept = component(&eroded, size, core);
        let not_kept: Vec<bool> = kept.iter().map(|&b| !b).collect();
        let dist_in = distance_transform(&not_kept, size, true);
        let grown: Vec<bool> = dist_in
            .iter()
            .zip(&inside)
            .map(|(&d, &inc)| d <= neck + 0.5 && inc)
            .collect();
        component(&grown, size, seed)
    } else {
        component(&inside, size, seed)
    };

    fill_holes_excluding_tissue(
        &mut lumen,
        size,
        values,
        lower,
        tissue_radius(neck, settings.lower_fraction, matches!(struts, StrutVerdict::Missed)),
        seed,
    );
    Some(LumenFound {
        mask: lumen,
        center_value: center,
        seed,
    })
}

pub fn tissue_radius(neck: f64, lower_fraction: f64, ring_missed: bool) -> f64 {
    let nearness = 0.5 / (1.0 - lower_fraction).max(0.05);
    neck * (if ring_missed { 0.5 } else { 1.5 }) * (nearness * nearness * nearness).max(1.0)
}

pub fn calcium_mask(
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    center: f32,
    contrast: Option<f32>,
) -> Option<Vec<bool>> {
    let contrast = contrast?;
    let c = (size / 2) as isize;
    let pixels_per_mm = 1.0 / settings.pixel;
    let radius = settings.max_radius * pixels_per_mm;
    let r2 = radius * radius;
    let fraction = settings.upper_fraction as f32;
    let own = fraction * center;
    let limit = fraction * center.max(contrast);
    let mut bright = vec![false; size * size];
    let mut above = vec![false; size * size];
    for y in 0..size {
        let dy = (y as isize - c) as f64;
        for x in 0..size {
            let dx = (x as isize - c) as f64;
            if dx * dx + dy * dy > r2 {
                continue;
            }
            let idx = y * size + x;
            let v = values[idx];
            bright[idx] = v > own;
            above[idx] = v > limit;
        }
    }
    let min_px = (settings.smallest_calcium * pixels_per_mm * pixels_per_mm).round() as usize;
    let calc = regions(&above, size, min_px);
    if !calc.iter().any(|&b| b) {
        return None;
    }
    Some(reach(&calc, &bright, size))
}

pub fn segment(
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    contrast: Option<f32>,
    erased: &[bool],
) -> Option<Segmentation> {
    let found = find_lumen_with_contrast(values, size, settings, contrast)?;
    Some(segment_found(&found, values, size, settings, contrast, erased))
}

fn segment_found(
    found: &LumenFound,
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    contrast: Option<f32>,
    erased: &[bool],
) -> Segmentation {
    let mut mask = found.mask.clone();
    let mut cut = false;
    let mut beside = false;
    if let Some(calc) = calcium_mask(values, size, settings, found.center_value, contrast) {
        let margin = if settings.calcium_margin > 0.0 {
            settings.calcium_margin / settings.pixel + 1e-6
        } else {
            0.0
        };
        let to_calc = if margin > 0.0 {
            let inv: Vec<bool> = calc.iter().map(|&b| !b).collect();
            distance_transform(&inv, size, false)
        } else {
            Vec::new()
        };
        for i in 0..mask.len() {
            if mask[i] && (calc[i] || (margin > 0.0 && to_calc[i] <= margin)) {
                mask[i] = false;
                cut = true;
            }
        }
        beside = cut || touches(&found.mask, &calc, size);
    }
    let taken_by_calcium = cut && !mask.iter().any(|&b| b);
    let mut erased_some = false;
    if erased.len() == mask.len() {
        for i in 0..mask.len() {
            if mask[i] && erased[i] {
                mask[i] = false;
                erased_some = true;
            }
        }
    }
    if (cut || erased_some)
        && let Some(kept) = nearest_in_mask(&mask, size, found.seed, size)
    {
        mask = component(&mask, size, kept);
    }
    let lumen_taken = if taken_by_calcium {
        Some(LumenTaken::ByCalcium)
    } else if erased_some && !mask.iter().any(|&b| b) {
        Some(LumenTaken::ByHand)
    } else {
        None
    };
    Segmentation {
        mask,
        center_value: found.center_value,
        lumen_taken,
        calcium_beside: beside,
        erased_some,
    }
}

pub fn erased_mask(erasures: &[Erasure], frame: &StenosisFrame, size: usize, pixel: f64) -> Vec<bool> {
    let mut mask = vec![false; size * size];
    let c = (size / 2) as f64;
    let (x_axis, y_axis) = frame.axes();
    for erasure in erasures {
        if erasure.points.is_empty() {
            continue;
        }
        let radius = erasure.radius / pixel;
        let r2 = radius * radius;
        let pts: Vec<[f64; 2]> = erasure
            .points
            .iter()
            .map(|&p| {
                let d = sub3(p, frame.point);
                [dot3(d, x_axis) / pixel + c, dot3(d, y_axis) / pixel + c]
            })
            .collect();
        let mut prev = pts[0];
        for &b in &pts {
            let a = prev;
            let low_x = a[0].min(b[0]) - radius;
            let high_x = a[0].max(b[0]) + radius;
            let low_y = a[1].min(b[1]) - radius;
            let high_y = a[1].max(b[1]) + radius;
            let x0 = (low_x.floor() as isize).max(0) as usize;
            let x1 = (high_x.ceil() as isize).min(size as isize - 1);
            let y0 = (low_y.floor() as isize).max(0) as usize;
            let y1 = (high_y.ceil() as isize).min(size as isize - 1);
            if (x0 as isize) <= x1 && (y0 as isize) <= y1 {
                let ab = [b[0] - a[0], b[1] - a[1]];
                let sq = ab[0] * ab[0] + ab[1] * ab[1];
                for y in y0..=(y1 as usize) {
                    for x in x0..=(x1 as usize) {
                        let px = x as f64;
                        let py = y as f64;
                        let u = if sq > 0.0 {
                            (((px - a[0]) * ab[0] + (py - a[1]) * ab[1]) / sq).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let dx = px - (a[0] + u * ab[0]);
                        let dy = py - (a[1] + u * ab[1]);
                        if dx * dx + dy * dy <= r2 {
                            mask[y * size + x] = true;
                        }
                    }
                }
            }
            prev = b;
        }
    }
    mask
}

pub fn minimum_width(mask: &[bool], size: usize) -> f64 {
    let mut pts = Vec::new();
    for y in 0..size {
        for x in 0..size {
            if mask[y * size + x] {
                pts.push([x as f64, y as f64]);
            }
        }
    }
    if pts.len() <= 1 {
        return if pts.is_empty() { 0.0 } else { 1.0 };
    }
    let mut best = f64::INFINITY;
    for step in 0..90 {
        let angle = step as f64 * std::f64::consts::PI / 90.0;
        let (s, c) = angle.sin_cos();
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for &[x, y] in &pts {
            let t = x * c + y * s;
            if t < low {
                low = t;
            }
            if t > high {
                high = t;
            }
        }
        best = best.min(high - low);
    }
    best
}

pub fn outline(mask: &[bool], size: usize) -> Vec<[f64; 2]> {
    let out = outside_mask(mask, size);
    let c = (size / 2) as f64;
    let mut origin = [c, c];
    if !mask[(size / 2) * size + size / 2] {
        let mut sx = 0.0;
        let mut sy = 0.0;
        let mut count = 0.0;
        for y in 0..size {
            for x in 0..size {
                if mask[y * size + x] {
                    sx += x as f64;
                    sy += y as f64;
                    count += 1.0;
                }
            }
        }
        if count <= 0.0 {
            return Vec::new();
        }
        let cx = (sx / count).round().clamp(0.0, (size - 1) as f64) as usize;
        let cy = (sy / count).round().clamp(0.0, (size - 1) as f64) as usize;
        let Some(px) = nearest_in_mask(mask, size, cy * size + cx, size) else {
            return Vec::new();
        };
        origin = [(px % size) as f64, (px / size) as f64];
    }
    let mut points = Vec::with_capacity(180);
    for step in 0..180 {
        let angle = step as f64 * std::f64::consts::PI / 90.0;
        let (dy, dx) = angle.sin_cos();
        let mut last = 0.0;
        let mut r = 0.0;
        while r < 2.0 * c {
            let x = (origin[0] + r * dx).round() as isize;
            let y = (origin[1] + r * dy).round() as isize;
            if x < 0 || y < 0 || x >= size as isize || y >= size as isize || out[y as usize * size + x as usize] {
                break;
            }
            if mask[y as usize * size + x as usize] {
                last = r;
            }
            r += 0.5;
        }
        points.push([
            origin[0] - c + dx * (last + 0.5),
            origin[1] - c + dy * (last + 0.5),
        ]);
    }
    points
}

pub fn hole_outlines(mask: &[bool], size: usize) -> Vec<Vec<[f64; 2]>> {
    let out = outside_mask(mask, size);
    let hole: Vec<bool> = mask.iter().zip(&out).map(|(&m, &o)| !m && !o).collect();
    if !hole.iter().any(|&h| h) {
        return Vec::new();
    }
    let is_hole = |x: isize, y: isize| -> bool {
        x >= 0 && y >= 0 && x < size as isize && y < size as isize && hole[y as usize * size + x as usize]
    };
    let corners = size + 1;
    let mut sides: Vec<(usize, usize, [isize; 2])> = Vec::new();
    let mut leaving: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for y in 0..size {
        for x in 0..size {
            if !hole[y * size + x] {
                continue;
            }
            let xi = x as isize;
            let yi = y as isize;
            let around = [
                ((xi, yi - 1), (x, y), (x + 1, y)),
                ((xi + 1, yi), (x + 1, y), (x + 1, y + 1)),
                ((xi, yi + 1), (x + 1, y + 1), (x, y + 1)),
                ((xi - 1, yi), (x, y + 1), (x, y)),
            ];
            for (nb, a, b) in around {
                if !is_hole(nb.0, nb.1) {
                    let from = a.1 * corners + a.0;
                    let to = b.1 * corners + b.0;
                    let step = [b.0 as isize - a.0 as isize, b.1 as isize - a.1 as isize];
                    leaving.entry(from).or_default().push(sides.len());
                    sides.push((from, to, step));
                }
            }
        }
    }
    let c = (size / 2) as f64;
    let point = |corner: usize| -> [f64; 2] {
        [(corner % corners) as f64 - 0.5 - c, (corner / corners) as f64 - 0.5 - c]
    };
    let mut used = vec![false; sides.len()];
    let mut outlines = Vec::new();
    for start in 0..sides.len() {
        if used[start] {
            continue;
        }
        let mut poly = Vec::new();
        let mut current = start;
        let mut previous: Option<[isize; 2]> = None;
        loop {
            used[current] = true;
            let (from, to, step) = sides[current];
            if previous != Some(step) {
                poly.push(point(from));
            }
            previous = Some(step);
            if to == sides[start].0 {
                break;
            }
            let left = [-step[1], step[0]];
            let next: Vec<usize> = leaving
                .get(&to)
                .map(|v| v.iter().copied().filter(|&id| !used[id]).collect())
                .unwrap_or_default();
            let chosen = next
                .iter()
                .copied()
                .find(|&id| sides[id].2 == left)
                .or_else(|| next.iter().copied().find(|&id| sides[id].2 == step))
                .or_else(|| next.first().copied());
            let Some(chosen) = chosen else { break };
            current = chosen;
        }
        outlines.push(poly);
    }
    outlines
}

fn sample_grid<F: Fn([f64; 3]) -> f32>(
    frame: &StenosisFrame,
    settings: &StenosisSettings,
    sample: &F,
) -> Vec<f32> {
    let size = grid_size(settings);
    let c = (size / 2) as isize;
    let (x_axis, y_axis) = frame.axes();
    let mut values = vec![0.0f32; size * size];
    for y in 0..size {
        let v = (y as isize - c) as f64 * settings.pixel;
        let row_base = add3(frame.point, scale3(y_axis, v));
        for x in 0..size {
            let u = (x as isize - c) as f64 * settings.pixel;
            values[y * size + x] = sample(add3(row_base, scale3(x_axis, u)));
        }
    }
    values
}

pub fn reference_contrast<F: Fn([f64; 3]) -> f32 + Sync>(
    frames: &[StenosisFrame],
    settings: &StenosisSettings,
    sample: &F,
) -> Option<f32> {
    let size = grid_size(settings);
    let middles: Vec<f32> = frames
        .iter()
        .filter_map(|f| middle_value(&sample_grid(f, settings, sample), size, settings))
        .collect();
    median_slice(&middles)
}

fn measure_one_section(
    place: &Place,
    values: &[f32],
    struts: &StrutVerdict,
    settings: &StenosisSettings,
    contrast: Option<f32>,
) -> StenosisSection {
    let size = grid_size(settings);
    let (x_axis, y_axis) = place.frame.axes();
    let erased = if place.erasures.iter().any(|e| !e.points.is_empty()) {
        erased_mask(&place.erasures, &place.frame, size, settings.pixel)
    } else {
        Vec::new()
    };
    let Some(grown) = find_lumen(values, size, settings, struts) else {
        return StenosisSection {
            col: place.col,
            position_mm: place.position,
            relative_position: place.relative_position,
            frame: place.frame,
            area_mm2: 0.0,
            min_diameter_mm: 0.0,
            center_value: 0.0,
            contrast: contrast.unwrap_or(0.0),
            contour: Vec::new(),
            hole_contours: Vec::new(),
            corrected: false,
            lumen_taken: None,
            calcium_beside: false,
            strut_ring_missed: matches!(struts, StrutVerdict::Missed),
            stretch_holds_stent: false,
            wall: None,
        };
    };
    let found = segment_found(&grown, values, size, settings, contrast, &erased);
    let pixel_area = settings.pixel * settings.pixel;
    let area = found.mask.iter().filter(|&&b| b).count() as f64 * pixel_area;
    let in_patient = |p: [f64; 2]| -> [f64; 3] {
        add3(
            add3(place.frame.point, scale3(x_axis, p[0] * settings.pixel)),
            scale3(y_axis, p[1] * settings.pixel),
        )
    };
    let contour = outline(&found.mask, size).into_iter().map(in_patient).collect();
    let hole_contours = hole_outlines(&found.mask, size)
        .into_iter()
        .map(|poly| poly.into_iter().map(in_patient).collect())
        .collect();
    let wall = settings
        .plaque
        .and_then(|limits| measure_wall(values, size, &found.mask, settings, limits));
    StenosisSection {
        col: place.col,
        position_mm: place.position,
        relative_position: place.relative_position,
        frame: place.frame,
        area_mm2: area,
        min_diameter_mm: minimum_width(&found.mask, size) * settings.pixel,
        center_value: found.center_value,
        contrast: contrast.unwrap_or(found.center_value),
        contour,
        hole_contours,
        corrected: found.erased_some,
        lumen_taken: found.lumen_taken,
        calcium_beside: found.calcium_beside,
        strut_ring_missed: matches!(struts, StrutVerdict::Missed),
        stretch_holds_stent: false,
        wall,
    }
}

pub fn measure_sections<F: Fn([f64; 3]) -> f32 + Sync>(
    places: &[Place],
    settings: &StenosisSettings,
    reference: Option<(f64, f64)>,
    proximal_reference: Option<(f64, f64)>,
    explicit_contrast: Option<f32>,
    sample: &F,
) -> (Vec<StenosisSection>, Option<f32>) {
    let size = grid_size(settings);
    let grids: Vec<Vec<f32>> = places
        .par_iter()
        .map(|p| sample_grid(&p.frame, settings, sample))
        .collect();

    let contrast = if explicit_contrast.is_some() {
        explicit_contrast
    } else {
        let mut ref_middles = Vec::new();
        for (i, p) in places.iter().enumerate() {
            let in_ref = reference.is_some_and(|r| in_range(r, p.position))
                || proximal_reference.is_some_and(|r| in_range(r, p.position));
            if in_ref && let Some(m) = middle_value(&grids[i], size, settings) {
                ref_middles.push(m);
            }
        }
        median_slice(&ref_middles).or_else(|| {
            let all_middles: Vec<f32> = grids
                .iter()
                .filter_map(|g| middle_value(g, size, settings))
                .collect();
            median_slice(&all_middles)
        })
    };

    let sharp: Vec<(Option<Vec<bool>>, bool)> = grids
        .par_iter()
        .map(|g| sharp_strut_ring(g, size, settings, contrast))
        .collect();

    let blurred_cache: Vec<Option<Vec<bool>>> = if sharp.iter().any(|s| s.0.is_some()) {
        vec![None; places.len()]
    } else {
        grids
            .par_iter()
            .enumerate()
            .map(|(i, g)| {
                if sharp[i].1 {
                    blurred_strut_ring(g, size, settings, contrast)
                } else {
                    None
                }
            })
            .collect()
    };

    let stented = holds_stent(&sharp, places, &blurred_cache);
    let rings: Vec<Option<Vec<bool>>> = (0..places.len())
        .map(|i| {
            if let Some(ref b) = sharp[i].0 {
                Some(b.clone())
            } else if stented && sharp[i].1 {
                blurred_cache[i]
                    .clone()
                    .or_else(|| blurred_strut_ring(&grids[i], size, settings, contrast))
            } else {
                None
            }
        })
        .collect();

    let sections: Vec<StenosisSection> = (0..places.len())
        .into_par_iter()
        .map(|i| {
            let verdict = strut_verdict(i, places, &rings, settings);
            let mut sec = measure_one_section(&places[i], &grids[i], &verdict, settings, contrast);
            sec.stretch_holds_stent = stented;
            sec
        })
        .collect();

    (sections, contrast)
}

pub fn compute_result(sections: &[StenosisSection], reference: (f64, f64)) -> Option<StenosisResult> {
    compute_result_refs(sections, &[reference])
}

pub fn compute_result_two(
    sections: &[StenosisSection],
    proximal: (f64, f64),
    distal: (f64, f64),
) -> Option<StenosisResult> {
    compute_result_refs(sections, &[proximal, distal])
}

fn compute_result_refs(
    sections: &[StenosisSection],
    references: &[(f64, f64)],
) -> Option<StenosisResult> {
    let valid: Vec<usize> = sections
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.is_valid().then_some(i))
        .collect();
    if valid.is_empty() {
        return None;
    }
    let in_any_ref = |pos: f64| references.iter().any(|&r| in_range(r, pos));
    let ref_sections: Vec<&StenosisSection> = valid
        .iter()
        .map(|&i| &sections[i])
        .filter(|s| in_any_ref(s.position_mm))
        .collect();

    let mut sides = Vec::with_capacity(references.len());
    for &range in references {
        let within: Vec<&StenosisSection> = valid
            .iter()
            .map(|&i| &sections[i])
            .filter(|s| in_range(range, s.position_mm))
            .collect();
        if within.is_empty() {
            return None;
        }
        let n = within.len() as f64;
        sides.push(ReferenceSide {
            range,
            position: within.iter().map(|s| s.position_mm).sum::<f64>() / n,
            area: within.iter().map(|s| s.area_mm2).sum::<f64>() / n,
            diameter: within.iter().map(|s| s.min_diameter_mm).sum::<f64>() / n,
        });
    }
    let min_idx = *valid
        .iter()
        .min_by(|&&a, &&b| sections[a].area_mm2.total_cmp(&sections[b].area_mm2))?;
    let first = *sides.first()?;
    let last = *sides.last()?;

    let interp_ref = |pos: f64, f: fn(&ReferenceSide) -> f64| -> f64 {
        if last.position > first.position {
            let share = ((pos - first.position) / (last.position - first.position)).clamp(0.0, 1.0);
            f(&first) + share * (f(&last) - f(&first))
        } else {
            0.5 * (f(&first) + f(&last))
        }
    };

    let minimum = &sections[min_idx];
    let narrowest_idx = *valid
        .iter()
        .min_by(|&&a, &&b| sections[a].min_diameter_mm.total_cmp(&sections[b].min_diameter_mm))?;
    let narrowest = &sections[narrowest_idx];

    let ref_area = interp_ref(minimum.position_mm, |s| s.area);
    let ref_diam = interp_ref(narrowest.position_mm, |s| s.diameter);
    let min_diam = narrowest.min_diameter_mm;
    let mean_area = valid.iter().map(|&i| sections[i].area_mm2).sum::<f64>() / valid.len() as f64;
    let mut contrasts: Vec<f32> = sections
        .iter()
        .map(|s| s.contrast)
        .filter(|&c| c > 0.0)
        .collect();
    contrasts.sort_by(|a, b| a.total_cmp(b));
    let contrast = contrasts
        .get(contrasts.len() / 2)
        .copied()
        .unwrap_or(0.0) as f64;

    Some(StenosisResult {
        minimum_area: minimum.area_mm2,
        minimum_position: minimum.position_mm,
        minimum_index: min_idx,
        reference_area: ref_area,
        mean_area,
        nascet_by_area: if ref_area > 0.0 {
            (1.0 - minimum.area_mm2 / ref_area) * 100.0
        } else {
            0.0
        },
        minimum_diameter: min_diam,
        equivalent_diameter: minimum.equivalent_diameter_mm(),
        reference_diameter: ref_diam,
        nascet_by_diameter: if ref_diam > 0.0 {
            (1.0 - min_diam / ref_diam) * 100.0
        } else {
            0.0
        },
        minimum_corrected: minimum.corrected,
        minimum_diameter_corrected: narrowest.corrected,
        reference_corrected: ref_sections.iter().any(|s| s.corrected),
        corrected_count: valid.iter().filter(|&&i| sections[i].corrected).count(),
        taken_by_calcium_count: sections
            .iter()
            .filter(|s| s.lumen_taken == Some(LumenTaken::ByCalcium))
            .count(),
        taken_by_hand_count: sections
            .iter()
            .filter(|s| s.lumen_taken == Some(LumenTaken::ByHand))
            .count(),
        taken_by_calcium_outside_reference: sections
            .iter()
            .any(|s| s.lumen_taken == Some(LumenTaken::ByCalcium) && !in_any_ref(s.position_mm)),
        sections_with_contrast: sections.iter().filter(|s| s.center_value > 0.0).count(),
        calcium_beside_count: sections
            .iter()
            .filter(|s| s.center_value > 0.0 && s.calcium_beside)
            .count(),
        minimum_calcium_beside: minimum.calcium_beside,
        contrast,
        strut_ring_missed_count: valid.iter().filter(|&&i| sections[i].strut_ring_missed).count(),
        minimum_strut_ring_missed: minimum.strut_ring_missed,
        reference_strut_ring_missed: ref_sections.iter().any(|s| s.strut_ring_missed),
        proximal_reference: if references.len() == 2 { Some(first) } else { None },
        distal_reference: if references.len() == 2 { Some(last) } else { None },
    })
}

// ---------------------------------------------------------------------------
// StenosisPlaque.swift port (coronary outer wall & HU plaque bands)
// ---------------------------------------------------------------------------

pub fn measure_wall(
    values: &[f32],
    size: usize,
    lumen: &[bool],
    settings: &StenosisSettings,
    limits: PlaqueLimits,
) -> Option<Wall> {
    if !lumen.iter().any(|&b| b) {
        return None;
    }
    let c = (size / 2) as isize;
    let reach_px = settings.max_radius / settings.pixel;
    let r2 = reach_px * reach_px;
    let mut tissue = vec![false; size * size];
    for y in 0..size {
        let dy = (y as isize - c) as f64;
        for x in 0..size {
            let dx = (x as isize - c) as f64;
            let idx = y * size + x;
            tissue[idx] = dx * dx + dy * dy <= r2 && (values[idx] > limits.fat || lumen[idx]);
        }
    }
    let neck = settings.neck / settings.pixel;
    let inside_dt = distance_transform(&tissue, size, true);
    let core: Vec<bool> = inside_dt.iter().map(|&d| d > neck).collect();
    let seeds: Vec<bool> = lumen.iter().zip(&core).map(|(&l, &co)| l && co).collect();
    if !seeds.iter().any(|&b| b) {
        return None;
    }
    let kept = reach(&seeds, &core, size);
    let not_kept: Vec<bool> = kept.iter().map(|&b| !b).collect();
    let from_kept = distance_transform(&not_kept, size, false);
    let mut vessel: Vec<bool> = (0..tissue.len())
        .map(|i| (tissue[i] && (kept[i] || from_kept[i] <= neck)) || lumen[i])
        .collect();
    fill_holes(&mut vessel, size);

    let limit = reach_px - 1.5;
    let lim2 = limit * limit;
    let mut band_counts = [0usize; 4];
    let mut vessel_count = 0usize;
    for y in 0..size {
        let dy = (y as isize - c) as f64;
        for x in 0..size {
            let idx = y * size + x;
            if !vessel[idx] {
                continue;
            }
            let dx = (x as isize - c) as f64;
            if dx * dx + dy * dy >= lim2 {
                return None;
            }
            vessel_count += 1;
            if lumen[idx] {
                continue;
            }
            let v = values[idx];
            let band = if v <= limits.bands[0] {
                0
            } else if v <= limits.bands[1] {
                1
            } else if v <= limits.bands[2] {
                2
            } else {
                3
            };
            band_counts[band] += 1;
        }
    }
    let px_area = settings.pixel * settings.pixel;
    let band_areas = band_counts.map(|n| n as f64 * px_area);
    let plaque_area = band_areas.iter().sum();
    Some(Wall {
        vessel_area: vessel_count as f64 * px_area,
        plaque_area,
        band_areas,
    })
}

pub fn compute_plaque(
    sections: &[StenosisSection],
    step: f64,
    limits: PlaqueLimits,
) -> Option<Plaque> {
    let walls: Vec<(f64, Wall)> = sections
        .iter()
        .filter_map(|s| s.wall.map(|w| (s.area_mm2, w)))
        .collect();
    if walls.is_empty() {
        return None;
    }
    let mut band_volumes = [0.0f64; 4];
    let mut vessel_vol = 0.0;
    let mut lumen_vol = 0.0;
    let mut plaque_vol = 0.0;
    for &(lumen_area, w) in &walls {
        vessel_vol += w.vessel_area * step;
        lumen_vol += lumen_area * step;
        plaque_vol += w.plaque_area * step;
        for i in 0..4 {
            band_volumes[i] += w.band_areas[i] * step;
        }
    }
    let without_wall_count = sections.iter().filter(|s| s.is_valid() && s.wall.is_none()).count();
    Some(Plaque {
        vessel_volume: vessel_vol,
        lumen_volume: lumen_vol,
        plaque_volume: plaque_vol,
        band_volumes,
        section_count: walls.len(),
        without_wall_count,
        limits,
    })
}

// ---------------------------------------------------------------------------
// Stent strut ring detection (Stenosis.Struts)
// ---------------------------------------------------------------------------

const STRUT_RAYS: usize = 180;
const STRUT_BRIGHTER: f32 = 0.15;
const STRUT_BRIGHTER_RING: f32 = 0.25;
const STRUT_RUNNING_INTO: f64 = 0.9;
const STRUT_LUMEN_MM: f64 = 1.0;
const STRUT_DIP: f32 = 0.75;
const STRUT_THIN_MM: f64 = 1.0;
const STRUT_RIDGE_MM: f64 = 2.0;
const STRUT_BLURRED_THIN_MM: f64 = 1.2;
const STRUT_SHALLOW_DIP: f32 = 0.82;
const STRUT_STEEPER_RISE: f32 = 0.2;
const STRUT_BLURRED_HALF_MM: f64 = 2.0;
const STRUT_WEAK_COVERAGE: f64 = 0.45;
const STRUT_WEAK_RISE: f32 = 0.15;
const STRUT_QUIET: f32 = 0.062;
const STRUT_TOLERANCE_MM: f64 = 0.3;
const STRUT_COVERAGE: f64 = 0.65;
const STRUT_OVAL_RATIO: f64 = 1.6;
const STRUT_OVAL_GAIN: f64 = 0.1;
const STRUT_PARTIAL_COVERAGE: f64 = 0.3;
const STRUT_OFF_CENTER_MM: f64 = 0.2;
const STRUT_BRIGHTENED_CENTERLINE: f32 = 0.25;
const STRUT_AWAY_MM: f64 = 0.75;
const STRUT_SMALLEST_LUMEN_MM2: f64 = 0.3;
const STRUT_BRIGHTER_THAN_LUMEN: f32 = 0.05;
const STRUT_GAP_DEG: f64 = 50.0;
const STRUT_INSET_MM: f64 = 0.3;
const STRUT_INSET_MIDDLE_MM: f64 = 0.15;
const STRUT_SMALLEST_RADIUS_MM: f64 = 0.75;
const STRUT_FURTHER_IN_MM: f64 = 1.0;
const STRUT_BRIGHTER_FURTHER_IN: f32 = 0.05;
const STRUT_DIP_WITHIN_MM: f64 = 1.0;
const STRUT_ALONG_VESSEL: usize = 3;
const STRUT_STENT_LEN_MM: f64 = 8.0;
const STRUT_ALONG_STENT: f64 = 0.5;

fn strut_directions() -> [[f64; 2]; STRUT_RAYS] {
    let mut dirs = [[0.0; 2]; STRUT_RAYS];
    for (r, slot) in dirs.iter_mut().enumerate() {
        let angle = r as f64 * 2.0 * std::f64::consts::PI / STRUT_RAYS as f64;
        let (s, c) = angle.sin_cos();
        *slot = [c, s];
    }
    dirs
}

fn strut_reach(settings: &StenosisSettings) -> f64 {
    (STRUT_ALONG_VESSEL as f64 * settings.step).max(1.0) + 1e-6
}

#[derive(Clone, PartialEq)]
enum StrutVerdict {
    None,
    Told(Vec<bool>),
    Missed,
}

fn strut_verdict(
    index: usize,
    places: &[Place],
    rings: &[Option<Vec<bool>>],
    settings: &StenosisSettings,
) -> StrutVerdict {
    let reach_mm = strut_reach(settings);
    let around = places
        .iter()
        .enumerate()
        .filter(|&(j, p)| j != index && rings[j].is_some() && (p.position - places[index].position).abs() <= reach_mm)
        .count();
    if around < STRUT_ALONG_VESSEL {
        return StrutVerdict::None;
    }
    match &rings[index] {
        Some(b) => StrutVerdict::Told(b.clone()),
        None => StrutVerdict::Missed,
    }
}

fn holds_stent(
    sharp: &[(Option<Vec<bool>>, bool)],
    places: &[Place],
    blurred: &[Option<Vec<bool>>],
) -> bool {
    if sharp.iter().any(|s| s.0.is_some()) {
        return true;
    }
    let (Some(first), Some(last)) = (places.first(), places.last()) else {
        return false;
    };
    if last.position - first.position < STRUT_STENT_LEN_MM - 1e-6 {
        return false;
    }
    let shows: Vec<bool> = (0..sharp.len())
        .map(|i| sharp[i].1 && blurred[i].is_some())
        .collect();
    let mut end = 0usize;
    let mut count = 0usize;
    for start in 0..places.len() {
        while end < places.len() && places[end].position - places[start].position <= STRUT_STENT_LEN_MM + 1e-6 {
            if shows[end] {
                count += 1;
            }
            end += 1;
        }
        if end == places.len() && places[end - 1].position - places[start].position < STRUT_STENT_LEN_MM - 1e-6 {
            break;
        }
        if count as f64 >= STRUT_ALONG_STENT * (end - start) as f64 {
            return true;
        }
        if shows[start] {
            count -= 1;
        }
    }
    false
}

#[derive(Clone, Copy)]
struct RingShape {
    center: [f64; 2],
    axes: [f64; 2],
    dir: [f64; 2],
}

impl RingShape {
    fn from_circle(center: [f64; 2], radius: f64) -> Self {
        Self {
            center,
            axes: [radius, radius],
            dir: [1.0, 0.0],
        }
    }

    fn is_circle(&self) -> bool {
        (self.axes[0] - self.axes[1]).abs() == 0.0
    }

    fn radius(&self) -> f64 {
        if self.is_circle() {
            self.axes[0]
        } else {
            (self.axes[0] * self.axes[1]).sqrt()
        }
    }

    fn shortest(&self) -> f64 {
        self.axes[0].min(self.axes[1])
    }

    fn ratio(&self) -> f64 {
        self.axes[0].max(self.axes[1]) / self.axes[0].min(self.axes[1])
    }

    fn local(&self, v: [f64; 2]) -> [f64; 2] {
        [
            v[0] * self.dir[0] + v[1] * self.dir[1],
            self.dir[0] * v[1] - self.dir[1] * v[0],
        ]
    }

    fn reach_toward(&self, u: [f64; 2]) -> f64 {
        if self.is_circle() {
            self.axes[0]
        } else {
            let l = self.local(u);
            let qx = l[0] / self.axes[0];
            let qy = l[1] / self.axes[1];
            1.0 / (qx * qx + qy * qy).sqrt()
        }
    }

    fn distance(&self, p: [f64; 2]) -> f64 {
        let d = [p[0] - self.center[0], p[1] - self.center[1]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if self.is_circle() {
            return (len - self.axes[0]).abs();
        }
        if len > 0.0 {
            (len - self.reach_toward([d[0] / len, d[1] / len])).abs()
        } else {
            self.shortest()
        }
    }

    fn crossing(&self, d: [f64; 2]) -> Option<f64> {
        if self.is_circle() {
            let along = d[0] * self.center[0] + d[1] * self.center[1];
            let c2 = self.center[0] * self.center[0] + self.center[1] * self.center[1];
            let disc = along * along - c2 + self.axes[0] * self.axes[0];
            return (disc > 0.0).then(|| along + disc.sqrt());
        }
        let ld = self.local(d);
        let lc = self.local(self.center);
        let q = [ld[0] / self.axes[0], ld[1] / self.axes[1]];
        let w = [lc[0] / self.axes[0], lc[1] / self.axes[1]];
        let a = q[0] * q[0] + q[1] * q[1];
        let b = q[0] * w[0] + q[1] * w[1];
        let w2 = w[0] * w[0] + w[1] * w[1];
        let disc = b * b - a * (w2 - 1.0);
        (disc > 0.0).then(|| (b + disc.sqrt()) / a)
    }

    fn holds(&self, p: [f64; 2], inset: f64) -> bool {
        let d = [p[0] - self.center[0], p[1] - self.center[1]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if self.is_circle() {
            return len <= self.axes[0] - inset;
        }
        if len > 0.0 {
            len <= self.reach_toward([d[0] / len, d[1] / len]) - inset
        } else {
            self.shortest() >= inset
        }
    }

    fn moved(&self, offset: [f64; 2]) -> Self {
        let mut out = *self;
        out.center[0] += offset[0];
        out.center[1] += offset[1];
        out
    }
}

#[derive(Clone, Copy)]
struct StrutLevels {
    center: f32,
    lumen: f32,
    runs_into: f32,
}

#[derive(Clone, Copy)]
struct StrutAgain {
    centerline: StrutLevels,
    contrast: f32,
}

#[derive(Clone, Copy)]
struct StrutHidden {
    limit: f32,
    within: Option<usize>,
}

#[derive(Clone, Copy)]
struct StrutReading {
    thin: f64,
    dip: f32,
    rise: f32,
    weak: bool,
}

impl StrutReading {
    const SHARP: Self = Self {
        thin: STRUT_THIN_MM,
        dip: STRUT_DIP,
        rise: STRUT_BRIGHTER,
        weak: false,
    };
    const BLURRED: Self = Self {
        thin: STRUT_BLURRED_THIN_MM,
        dip: STRUT_SHALLOW_DIP,
        rise: STRUT_STEEPER_RISE,
        weak: true,
    };
}

enum StrutTold {
    Told(Vec<bool>),
    Around([f64; 2], f64),
    Seen,
    None,
}

fn strut_ring(
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    contrast: Option<f32>,
) -> Option<Vec<bool>> {
    sharp_strut_ring(values, size, settings, contrast).0
}

fn sharp_strut_ring(
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    contrast: Option<f32>,
) -> (Option<Vec<bool>>, bool) {
    let center = center_value(values, size);
    if center < settings.minimum_lumen_value || center <= 0.0 {
        return (None, false);
    }
    strut_ring_reading(values, size, settings, center, contrast, StrutReading::SHARP)
}

fn blurred_strut_ring(
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    contrast: Option<f32>,
) -> Option<Vec<bool>> {
    let center = center_value(values, size);
    if center < settings.minimum_lumen_value || center <= 0.0 {
        return None;
    }
    let lumen = lumen_level(values, size, settings, center);
    if section_noise(values, size, settings) > STRUT_QUIET * lumen {
        return None;
    }
    strut_ring_reading(values, size, settings, center, contrast, StrutReading::BLURRED).0
}

fn lumen_level(values: &[f32], size: usize, settings: &StenosisSettings, center: f32) -> f32 {
    let c = (size / 2) as f64;
    let px_per_mm = 1.0 / settings.pixel;
    let within = ((STRUT_LUMEN_MM * px_per_mm).round() as usize)
        .min((settings.max_radius * px_per_mm).floor() as usize);
    let dirs = strut_directions();
    let mut near = Vec::with_capacity(STRUT_RAYS * (within + 1));
    for d in &dirs {
        for k in 0..=within {
            let kf = k as f64;
            near.push(interpolated(values, size, [c + kf * d[0], c + kf * d[1]]));
        }
    }
    near.sort_by(|a, b| a.total_cmp(b));
    center.max(near[near.len() / 2])
}

fn section_noise(values: &[f32], size: usize, settings: &StenosisSettings) -> f32 {
    let c = (size / 2) as isize;
    let step = ((0.5 / settings.pixel).round() as usize).max(1);
    let inner = 3.0 / settings.pixel;
    let outer = (7.0f64.min(settings.max_radius - 0.5)) / settings.pixel;
    let in_ring = |x: usize, y: usize| -> bool {
        let dx = (x as isize - c) as f64;
        let dy = (y as isize - c) as f64;
        let d = (dx * dx + dy * dy).sqrt();
        d >= inner && d <= outer
    };
    let mut diffs = Vec::new();
    let start = (size / 2) % step;
    let mut y = start;
    while y + step < size {
        let mut x = start;
        while x + step < size {
            if in_ring(x, y) {
                let v = values[y * size + x];
                if in_ring(x + step, y) {
                    diffs.push((values[y * size + x + step] - v).abs());
                }
                if in_ring(x, y + step) {
                    diffs.push((values[(y + step) * size + x] - v).abs());
                }
            }
            x += step;
        }
        y += step;
    }
    if diffs.is_empty() {
        return 0.0;
    }
    diffs.sort_by(|a, b| a.total_cmp(b));
    diffs[diffs.len() / 2] / 0.954
}

fn strut_ring_reading(
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    center: f32,
    contrast: Option<f32>,
    reading: StrutReading,
) -> (Option<Vec<bool>>, bool) {
    let c = (size / 2) as f64;
    let px_per_mm = 1.0 / settings.pixel;
    let lumen = lumen_level(values, size, settings, center);
    let levels = StrutLevels {
        center,
        lumen,
        runs_into: lumen.max(contrast.unwrap_or(0.0)),
    };
    let hidden = StrutHidden {
        limit: settings.upper_fraction as f32 * center.max(contrast.unwrap_or(center)),
        within: None,
    };
    let mut first = find_ring(values, size, settings, levels, [c, c], hidden, reading, None);
    let mut seen = matches!(first, StrutTold::Seen);
    let saw_nothing = matches!(first, StrutTold::None);
    if (seen || saw_nothing)
        && let Some(con) = contrast
        && lumen > (1.0 + STRUT_BRIGHTENED_CENTERLINE) * con
    {
        let against = StrutLevels {
            center: con,
            lumen: con,
            runs_into: con,
        };
        match find_ring(values, size, settings, against, [c, c], hidden, reading, None) {
            StrutTold::Around(ctr, rad) => first = StrutTold::Around(ctr, rad),
            StrutTold::Seen => seen = true,
            _ => {}
        }
    }
    match first {
        StrutTold::Told(beyond) => (Some(beyond), true),
        StrutTold::Around(circ_center, circ_radius) => {
            let Some(con) = contrast else {
                return (None, true);
            };
            let reach_px = circ_radius - STRUT_AWAY_MM * px_per_mm;
            let mut inside_vals = Vec::new();
            let mut room = 0usize;
            if reach_px > 0.0 {
                let x0 = ((circ_center[0] - reach_px).floor() as isize).max(0) as usize;
                let x1 = ((circ_center[0] + reach_px).ceil() as isize).min(size as isize - 1);
                let y0 = ((circ_center[1] - reach_px).floor() as isize).max(0) as usize;
                let y1 = ((circ_center[1] + reach_px).ceil() as isize).min(size as isize - 1);
                if (x0 as isize) <= x1 && (y0 as isize) <= y1 {
                    for y in y0..=(y1 as usize) {
                        for x in x0..=(x1 as usize) {
                            let dx = x as f64 - circ_center[0];
                            let dy = y as f64 - circ_center[1];
                            if (dx * dx + dy * dy).sqrt() <= reach_px {
                                room += 1;
                                let v = values[y * size + x];
                                if v >= lumen * 0.5 {
                                    inside_vals.push(v);
                                }
                            }
                        }
                    }
                }
            }
            let smallest = (STRUT_SMALLEST_LUMEN_MM2 * px_per_mm * px_per_mm) as usize;
            let mut own = StrutLevels {
                center: center.min(con),
                lumen: lumen.min(con),
                runs_into: levels.runs_into,
            };
            if inside_vals.len() >= smallest
                && let Some(mid) = median_slice(&inside_vals)
            {
                own = StrutLevels {
                    center: center.min(mid).min(con),
                    lumen: lumen.min(mid).min(con),
                    runs_into: lumen.min(mid).max(con),
                };
            } else if room >= smallest {
                own.runs_into = con;
            }
            let again = StrutAgain {
                centerline: levels,
                contrast: con,
            };
            let behind = StrutHidden {
                limit: settings.upper_fraction as f32 * center.max(con),
                within: Some(((circ_radius - 2.0 * STRUT_TOLERANCE_MM * px_per_mm).floor() as isize).max(0) as usize),
            };
            match find_ring(values, size, settings, own, circ_center, behind, reading, Some(again)) {
                StrutTold::Told(beyond) => (Some(beyond), true),
                _ => (None, true),
            }
        }
        StrutTold::Seen | StrutTold::None => (None, seen),
    }
}

#[allow(clippy::too_many_arguments)]
fn find_ring(
    values: &[f32],
    size: usize,
    settings: &StenosisSettings,
    levels: StrutLevels,
    origin: [f64; 2],
    hidden: StrutHidden,
    reading: StrutReading,
    again: Option<StrutAgain>,
) -> StrutTold {
    let dirs = strut_directions();
    let c = (size / 2) as f64;
    let px_per_mm = 1.0 / settings.pixel;
    let centerline = [c - origin[0], c - origin[1]];
    let from_middle = again.is_some();
    let cl_len = (centerline[0] * centerline[0] + centerline[1] * centerline[1]).sqrt();
    let steps_f = (settings.max_radius * px_per_mm - cl_len).floor();
    if steps_f <= 0.0 {
        return StrutTold::None;
    }
    let steps = steps_f as usize;
    let pixels = |mm: f64| -> usize { (mm * px_per_mm).round() as usize };

    let some = (STRUT_PARTIAL_COVERAGE * STRUT_RAYS as f64).ceil() as usize;
    let tissue = levels.lumen * 0.5;
    let mut profiles: Vec<Vec<f32>> = Vec::with_capacity(STRUT_RAYS);
    let mut options: Vec<Vec<usize>> = Vec::with_capacity(STRUT_RAYS);
    let mut missed = 0usize;
    let mut blocked = 0usize;
    let mut is_blocked = [false; STRUT_RAYS];

    for (r, d) in dirs.iter().enumerate() {
        let p: Vec<f32> = (0..=steps)
            .map(|k| interpolated(values, size, [origin[0] + k as f64 * d[0], origin[1] + k as f64 * d[1]]))
            .collect();
        let found = ring_crests(
            &p,
            levels.lumen,
            levels.runs_into,
            pixels(reading.thin),
            pixels(STRUT_RIDGE_MM),
            from_middle,
            reading,
        );
        if found.is_empty() {
            let within = hidden
                .within
                .unwrap_or_else(|| p.iter().position(|&v| v < tissue).unwrap_or(steps));
            if p[0..=within.min(steps)].iter().any(|&v| v > hidden.limit) {
                blocked += 1;
                is_blocked[r] = true;
            } else {
                missed += 1;
                if !from_middle && missed > STRUT_RAYS - some {
                    return StrutTold::None;
                }
            }
        }
        profiles.push(p);
        options.push(found);
    }

    if blocked > STRUT_RAYS / 2 {
        return StrutTold::None;
    }
    let needed = (STRUT_COVERAGE * (STRUT_RAYS - blocked) as f64).ceil() as usize;
    let point = |crest: Option<usize>, r: usize| -> [f64; 2] {
        let k = crest.unwrap_or(0) as f64;
        [dirs[r][0] * k, dirs[r][1] * k]
    };
    let tolerance = STRUT_TOLERANCE_MM * px_per_mm;

    let fit = |count: usize, oval: bool| -> Option<(RingShape, Vec<Option<usize>>, Vec<usize>)> {
        let mut crests: Vec<Option<usize>> = options.iter().map(|o| o.first().copied()).collect();
        let on_ring = |ring: &RingShape, cr: &[Option<usize>]| -> Vec<usize> {
            (0..STRUT_RAYS)
                .filter(|&r| cr[r].is_some_and(|k| ring.distance(point(Some(k), r)) <= tolerance))
                .collect()
        };
        let through = |pts: &[[f64; 2]]| -> Option<RingShape> {
            if !oval {
                fit_circle(pts).map(|(ctr, rad)| RingShape::from_circle(ctr, rad))
            } else {
                fit_ellipse(pts).filter(|e| e.ratio() <= STRUT_OVAL_RATIO)
            }
        };
        let mut told: Vec<usize> = (0..STRUT_RAYS).filter(|&r| crests[r].is_some()).collect();
        if told.len() < count {
            return None;
        }
        let first_pts: Vec<[f64; 2]> = told.iter().map(|&r| point(crests[r], r)).collect();
        let first = fit_circle(&first_pts).map(|(ctr, rad)| RingShape::from_circle(ctr, rad))?;
        told.sort_by(|&a, &b| {
            first
                .distance(point(crests[a], a))
                .total_cmp(&first.distance(point(crests[b], b)))
        });
        let init_pts: Vec<[f64; 2]> = told.iter().take(count).map(|&r| point(crests[r], r)).collect();
        let mut ring = through(&init_pts)?;
        for _ in 0..3 {
            for r in 0..STRUT_RAYS {
                if options[r].len() > 1 {
                    crests[r] = options[r]
                        .iter()
                        .copied()
                        .min_by(|&a, &b| {
                            ring.distance(point(Some(a), r))
                                .total_cmp(&ring.distance(point(Some(b), r)))
                        });
                }
            }
            let on = on_ring(&ring, &crests);
            if on.len() < count {
                return None;
            }
            let pts: Vec<[f64; 2]> = on.iter().map(|&r| point(crests[r], r)).collect();
            ring = through(&pts)?;
        }
        let on = on_ring(&ring, &crests);
        if on.len() < count {
            return None;
        }
        Some((ring, crests, on))
    };

    let around = |ring: Option<RingShape>, off_center: bool| -> StrutTold {
        if from_middle {
            return StrutTold::None;
        }
        let Some(ring) = ring else {
            return StrutTold::None;
        };
        let c_dist = (ring.center[0] * ring.center[0] + ring.center[1] * ring.center[1]).sqrt();
        if ring.shortest() < STRUT_SMALLEST_RADIUS_MM * px_per_mm
            || !ring.holds([0.0, 0.0], STRUT_INSET_MIDDLE_MM * px_per_mm)
            || (off_center && c_dist < STRUT_OFF_CENTER_MM * px_per_mm)
        {
            return StrutTold::Seen;
        }
        StrutTold::Around([origin[0] + ring.center[0], origin[1] + ring.center[1]], ring.radius())
    };

    let enough = missed <= STRUT_RAYS - blocked - needed;
    let mut chosen = if enough { fit(needed, false) } else { None };
    if enough
        && let Some(oval) = fit(needed, true)
        && chosen
            .as_ref()
            .is_none_or(|c| oval.2.len() >= c.2.len() + (STRUT_OVAL_GAIN * STRUT_RAYS as f64) as usize)
    {
        chosen = Some(oval);
    }

    if chosen.is_none()
        && reading.weak
        && let Some(partial) = fit((STRUT_WEAK_COVERAGE * (STRUT_RAYS - blocked) as f64).ceil() as usize, false)
    {
        let mut shown = [false; STRUT_RAYS];
        for &r in &partial.2 {
            shown[r] = true;
        }
        let w = tolerance.round() as usize;
        let before = pixels(STRUT_FURTHER_IN_MM);
        let weak_count = (0..STRUT_RAYS)
            .filter(|&r| {
                if shown[r] || is_blocked[r] {
                    return false;
                }
                let Some(x) = partial.0.crossing(dirs[r]) else {
                    return false;
                };
                let at = x.round() as isize;
                if at < before as isize || at + w as isize > steps as isize {
                    return false;
                }
                let at = at as usize;
                let top = profiles[r][at.saturating_sub(w)..=(at + w)]
                    .iter()
                    .copied()
                    .fold(f32::NEG_INFINITY, f32::max);
                let low = profiles[r][(at - before)..=at]
                    .iter()
                    .copied()
                    .fold(f32::INFINITY, f32::min);
                top - low >= STRUT_WEAK_RISE * levels.lumen
            })
            .count();
        if partial.2.len() + weak_count >= needed {
            chosen = Some(partial);
        }
    }

    let Some((ring, crests, on)) = chosen else {
        return around(fit(some, false).map(|f| f.0), true);
    };
    let mut is_on = [false; STRUT_RAYS];
    for &r in &on {
        is_on[r] = true;
    }

    if from_middle || !ring.is_circle() {
        let mut longest = 0usize;
        let mut run = 0usize;
        for k in 0..(2 * STRUT_RAYS) {
            let r = k % STRUT_RAYS;
            if is_on[r] || is_blocked[r] {
                run = 0;
            } else {
                run += 1;
                longest = longest.max(run.min(STRUT_RAYS));
            }
        }
        if longest as f64 > STRUT_GAP_DEG / 360.0 * STRUT_RAYS as f64 {
            return StrutTold::None;
        }
    }

    let inset_req = if from_middle { STRUT_INSET_MIDDLE_MM } else { STRUT_INSET_MM } * px_per_mm;
    if !ring.holds(centerline, inset_req) || ring.shortest() < STRUT_SMALLEST_RADIUS_MM * px_per_mm {
        return around(Some(ring), true);
    }

    let window = tolerance.round() as usize;
    let further_in = pixels(STRUT_FURTHER_IN_MM);
    let brighter_held_out = |held: &dyn Fn(usize) -> bool| -> Option<f32> {
        let others: Vec<[f64; 2]> = on
            .iter()
            .copied()
            .filter(|&r| !held(r))
            .map(|r| point(crests[r], r))
            .collect();
        let fitted = if ring.is_circle() {
            fit_circle(&others).map(|(ctr, rad)| RingShape::from_circle(ctr, rad))?
        } else {
            fit_ellipse(&others)?
        };
        let mut diffs = Vec::new();
        let mut open = 0usize;
        for r in 0..STRUT_RAYS {
            if !held(r) || is_blocked[r] {
                continue;
            }
            open += 1;
            let Some(x) = fitted.crossing(dirs[r]) else {
                continue;
            };
            let at = x.round() as isize;
            if at < 0 {
                continue;
            }
            let at = at as usize;
            let w = window.min(at / 4).max(1);
            let inside_at = at.saturating_sub(further_in).max(w);
            if at + w > steps || inside_at + w >= at.saturating_sub(w) {
                continue;
            }
            let on_c = profiles[r][(at - w)..=(at + w)]
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            let fur = profiles[r][(inside_at - w)..=(inside_at + w)]
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            diffs.push((on_c - fur) / levels.lumen);
        }
        if diffs.len() < (open / 2).max(STRUT_RAYS / 8) {
            return None;
        }
        diffs.sort_by(|a, b| a.total_cmp(b));
        Some(diffs[diffs.len() / 2])
    };

    if from_middle || !ring.is_circle() || reading.weak {
        let quarters: Vec<f32> = (0..4)
            .filter_map(|q| brighter_held_out(&|r| r * 4 / STRUT_RAYS == q))
            .collect();
        let least = quarters.iter().copied().fold(f32::INFINITY, f32::min);
        if quarters.len() < 2 || least < STRUT_BRIGHTER_FURTHER_IN {
            return if from_middle { StrutTold::None } else { around(Some(ring), false) };
        }
    } else {
        let one = brighter_held_out(&|r| r >= STRUT_RAYS / 2);
        let other = brighter_held_out(&|r| r < STRUT_RAYS / 2);
        match (one, other) {
            (Some(a), Some(b)) if a.min(b) >= STRUT_BRIGHTER_FURTHER_IN => {}
            _ => return around(Some(ring), false),
        }
    }

    let dip_level = STRUT_DIP * levels.lumen;
    let mut run_into: Vec<f32> = on
        .iter()
        .filter_map(|&r| {
            let p = &profiles[r];
            let k = crests[r]?;
            if Some(k) != options[r].first().copied() {
                return None;
            }
            let reached = if from_middle {
                0
            } else {
                p[..=k].iter().position(|&v| v >= dip_level)?
            };
            if p[reached..=k].iter().any(|&v| v < dip_level) {
                return None;
            }
            Some(p[k])
        })
        .collect();
    let mid_px = (origin[1].round().clamp(0.0, (size - 1) as f64) as usize) * size
        + (origin[0].round().clamp(0.0, (size - 1) as f64) as usize);
    let patent = (run_into.len() as f64) > STRUT_RUNNING_INTO * (on.len() as f64)
        && (!from_middle || median_around(values, size, mid_px) >= dip_level);
    if patent {
        run_into.sort_by(|a, b| a.total_cmp(b));
        let req_base = levels
            .runs_into
            .max(again.map(|a| a.centerline.runs_into).unwrap_or(0.0));
        if run_into[run_into.len() / 2] < (1.0 + STRUT_BRIGHTER_RING) * req_base {
            return StrutTold::None;
        }
    }
    if let Some(ag) = again {
        let mut tops: Vec<f32> = on
            .iter()
            .filter_map(|&r| crests[r].map(|k| profiles[r][k]))
            .collect();
        if tops.is_empty() {
            return StrutTold::None;
        }
        tops.sort_by(|a, b| a.total_cmp(b));
        if tops[tops.len() / 2] < (1.0 + STRUT_BRIGHTER_THAN_LUMEN) * levels.lumen.max(ag.contrast) {
            return StrutTold::None;
        }
    }

    let (cut_ring, cut_profiles, cut_crests) = if from_middle {
        let cr = ring.moved([-centerline[0], -centerline[1]]);
        let cut_steps = (settings.max_radius * px_per_mm).floor() as usize;
        let cp: Vec<Vec<f32>> = (0..STRUT_RAYS)
            .map(|r| {
                (0..=cut_steps)
                    .map(|k| interpolated(values, size, [c + k as f64 * dirs[r][0], c + k as f64 * dirs[r][1]]))
                    .collect()
            })
            .collect();
        let cc: Vec<Option<usize>> = (0..STRUT_RAYS)
            .map(|r| {
                ring_crests(
                    &cp[r],
                    levels.lumen,
                    levels.runs_into,
                    pixels(reading.thin),
                    pixels(STRUT_RIDGE_MM),
                    false,
                    reading,
                )
                .into_iter()
                .filter(|&k| cr.distance(point(Some(k), r)) <= tolerance)
                .min_by(|&a, &b| {
                    cr.distance(point(Some(a), r))
                        .total_cmp(&cr.distance(point(Some(b), r)))
                })
            })
            .collect();
        (cr, cp, cc)
    } else {
        let cc: Vec<Option<usize>> = (0..STRUT_RAYS)
            .map(|r| if is_on[r] { crests[r] } else { None })
            .collect();
        (ring, profiles, cc)
    };

    let cut_center = again.map(|a| a.centerline.center).unwrap_or(levels.center);
    match cut_beyond_ring(size, settings, &cut_ring, &cut_crests, &cut_profiles, cut_center, patent) {
        Some(beyond) => StrutTold::Told(beyond),
        None => StrutTold::None,
    }
}

fn cut_beyond_ring(
    size: usize,
    settings: &StenosisSettings,
    ring: &RingShape,
    crests: &[Option<usize>],
    profiles: &[Vec<f32>],
    center: f32,
    patent: bool,
) -> Option<Vec<bool>> {
    let dirs = strut_directions();
    let c = (size / 2) as f64;
    let steps = profiles[0].len() - 1;
    let smooth5 = |arr: &[f64]| -> Vec<f64> {
        (0..STRUT_RAYS)
            .map(|r| {
                let mut w = [0.0; 5];
                for (j, off) in (-2isize..=2).enumerate() {
                    let idx = ((r as isize + off).rem_euclid(STRUT_RAYS as isize)) as usize;
                    w[j] = arr[idx];
                }
                w.sort_by(|a, b| a.total_cmp(b));
                w[2]
            })
            .collect()
    };
    let raw_cut: Vec<f64> = (0..STRUT_RAYS)
        .map(|r| {
            crests[r]
                .map(|k| k as f64)
                .or_else(|| ring.crossing(dirs[r]))
                .unwrap_or(steps as f64)
                + if patent { 0.5 } else { 0.0 }
        })
        .collect();
    let mut cut = smooth5(&raw_cut);

    let dip = STRUT_DIP * center;
    let rise = STRUT_BRIGHTER * center;
    let dip_within = (STRUT_DIP_WITHIN_MM / settings.pixel).round() as usize;
    for r in 0..STRUT_RAYS {
        let p = &profiles[r];
        let from = (cut[r].floor() as isize).clamp(0, steps as isize) as usize;
        if from == 0 {
            continue;
        }
        let lo = from.saturating_sub(dip_within);
        let Some((mut k, &min_v)) = p[lo..from]
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, v)| (lo + i, v))
        else {
            continue;
        };
        if min_v >= dip {
            continue;
        }
        let after = p[k..=from].iter().copied().fold(f32::NEG_INFINITY, f32::max);
        if after - min_v < rise {
            continue;
        }
        let edge = min_v + settings.lower_fraction as f32 * (center - min_v);
        while k > lo && p[k - 1] < edge {
            k -= 1;
        }
        cut[r] = k as f64;
    }
    cut = smooth5(&cut);

    let mut beyond = vec![true; size * size];
    let step = 2.0 * std::f64::consts::PI / STRUT_RAYS as f64;
    let farthest = cut.iter().copied().fold(0.0, f64::max) + 1.0;
    let x0 = ((c - farthest).floor() as isize).max(0) as usize;
    let x1 = ((c + farthest).ceil() as isize).min(size as isize - 1);
    let y0 = ((c - farthest).floor() as isize).max(0) as usize;
    let y1 = ((c + farthest).ceil() as isize).min(size as isize - 1);
    if (x0 as isize) <= x1 && (y0 as isize) <= y1 {
        for y in y0..=(y1 as usize) {
            for x in x0..=(x1 as usize) {
                let dx = x as f64 - c;
                let dy = y as f64 - c;
                let mut angle = dy.atan2(dx);
                if angle < 0.0 {
                    angle += 2.0 * std::f64::consts::PI;
                }
                let f = angle / step;
                let r = (f as usize) % STRUT_RAYS;
                let w = f - f.floor();
                let limit = cut[r] * (1.0 - w) + cut[(r + 1) % STRUT_RAYS] * w;
                beyond[y * size + x] = (dx * dx + dy * dy).sqrt() >= limit;
            }
        }
    }
    if beyond[(size / 2) * size + size / 2] {
        return None;
    }
    Some(beyond)
}

fn ring_crests(
    p: &[f32],
    lumen: f32,
    runs_into: f32,
    thin: usize,
    ridge: usize,
    past_tissue: bool,
    reading: StrutReading,
) -> Vec<usize> {
    let tissue = lumen * 0.5;
    let dip = STRUT_DIP * lumen;
    let rise = STRUT_BRIGHTER * lumen;
    let shallow = reading.dip.max(STRUT_DIP) * lumen;
    let steeper = reading.rise * lumen;
    let mut crests = Vec::new();
    let Some(end) = p.iter().position(|&v| v < tissue) else {
        return crests;
    };
    let mut from = 0usize;
    if let Some(start) = p[..end].iter().position(|&v| v >= (1.0 + STRUT_BRIGHTER) * runs_into) {
        let mut crest = start;
        for k in start..end {
            if p[k] > p[crest] {
                crest = k;
            }
        }
        if end - crest <= thin {
            crests.push(crest);
        }
        from = end;
    }
    while from < p.len() {
        let Some(rel_down) = p[from..].iter().position(|&v| v < shallow) else {
            break;
        };
        let down = from + rel_down;
        let mut lowest = p[down];
        let mut start = None;
        for (k, &val) in p.iter().enumerate().skip(down) {
            if val < lowest {
                lowest = val;
            }
            let deep = lowest < dip;
            let thresh = if deep { dip } else { lumen };
            let req_rise = if deep { rise } else { steeper };
            if val >= thresh && val >= lowest + req_rise {
                start = Some(k);
                break;
            }
        }
        let Some(start) = start else { break };
        let Some(rel_stop) = p[start..].iter().position(|&v| v < tissue) else {
            break;
        };
        let stop = start + rel_stop;
        let mut crest = start;
        for k in start..stop {
            if p[k] > p[crest] {
                crest = k;
            }
        }
        let above_tissue = (down..crest).rev().find(|&i| p[i] < tissue).map(|i| i + 1);
        let mut narrow = above_tissue.is_none_or(|a| stop - a <= ridge);
        if !narrow && reading.weak && down < crest {
            let floor = p[down..crest].iter().copied().fold(f32::INFINITY, f32::min);
            let level = (p[crest] + floor) * 0.5;
            let left = (down..crest)
                .rev()
                .find(|&i| p[i] < level)
                .map(|i| i + 1)
                .unwrap_or(down);
            let right = p[crest..]
                .iter()
                .position(|&v| v < level)
                .map(|o| crest + o)
                .unwrap_or(p.len());
            narrow = level >= tissue
                && (right - left) as f64 <= STRUT_BLURRED_HALF_MM / STRUT_RIDGE_MM * ridge as f64;
        }
        if stop - crest <= thin
            && (narrow || (past_tissue && p[crest] >= (1.0 + STRUT_BRIGHTER) * runs_into))
        {
            crests.push(crest);
        }
        from = stop;
    }
    crests
}

fn fit_circle(points: &[[f64; 2]]) -> Option<([f64; 2], f64)> {
    if points.len() < 3 {
        return None;
    }
    let mut m = [0.0f64; 9];
    let mut rhs = [0.0f64; 3];
    for &[x, y] in points {
        let row = [x, y, 1.0];
        let val = -(x * x + y * y);
        for i in 0..3 {
            rhs[i] += row[i] * val;
            for j in 0..3 {
                m[i * 3 + j] += row[i] * row[j];
            }
        }
    }
    let det = m[0] * (m[4] * m[8] - m[5] * m[7])
        - m[1] * (m[3] * m[8] - m[5] * m[6])
        + m[2] * (m[3] * m[7] - m[4] * m[6]);
    if det.abs() <= 1e-9 {
        return None;
    }
    let s = solve_linear(&m, &rhs, 3)?;
    let center = [-s[0] * 0.5, -s[1] * 0.5];
    let r2 = center[0] * center[0] + center[1] * center[1] - s[2];
    (r2 > 0.0).then(|| (center, r2.sqrt()))
}

fn fit_ellipse(points: &[[f64; 2]]) -> Option<RingShape> {
    if points.len() < 6 {
        return None;
    }
    let n = points.len() as f64;
    let mean = [
        points.iter().map(|p| p[0]).sum::<f64>() / n,
        points.iter().map(|p| p[1]).sum::<f64>() / n,
    ];
    let spread = (points
        .iter()
        .map(|p| {
            let dx = p[0] - mean[0];
            let dy = p[1] - mean[1];
            dx * dx + dy * dy
        })
        .sum::<f64>()
        / n)
        .sqrt();
    if spread <= 1e-9 {
        return None;
    }
    let mut m = [0.0f64; 25];
    let mut rhs = [0.0f64; 5];
    for &p in points {
        let qx = (p[0] - mean[0]) / spread;
        let qy = (p[1] - mean[1]) / spread;
        let row = [qx * qx - qy * qy, qx * qy, qx, qy, 1.0];
        let val = -0.5 * (qx * qx + qy * qy);
        for i in 0..5 {
            rhs[i] += row[i] * val;
            for j in 0..5 {
                m[i * 5 + j] += row[i] * row[j];
            }
        }
    }
    let s = solve_linear(&m, &rhs, 5)?;
    let (a, b, c, d, e, f) = (0.5 + s[0], s[1], 0.5 - s[0], s[2], s[3], s[4]);
    let det = 4.0 * a * c - b * b;
    if det <= 1e-12 {
        return None;
    }
    let x0 = (b * e - 2.0 * c * d) / det;
    let y0 = (b * d - 2.0 * a * e) / det;
    let level = -(f + 0.5 * (d * x0 + e * y0));
    let half = 0.5 * ((a - c) * (a - c) + b * b).sqrt();
    let large = 0.5 * (a + c) + half;
    let small = 0.5 * (a + c) - half;
    if level <= 0.0 || small <= 0.0 {
        return None;
    }
    let angle = 0.5 * b.atan2(a - c);
    let (sin_a, cos_a) = angle.sin_cos();
    Some(RingShape {
        center: [mean[0] + spread * x0, mean[1] + spread * y0],
        axes: [spread * (level / large).sqrt(), spread * (level / small).sqrt()],
        dir: [cos_a, sin_a],
    })
}

fn solve_linear(matrix: &[f64], vector: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut a = matrix.to_vec();
    let mut b = vector.to_vec();
    for k in 0..n {
        let mut pivot = k;
        for i in (k + 1)..n {
            if a[i * n + k].abs() > a[pivot * n + k].abs() {
                pivot = i;
            }
        }
        if a[pivot * n + k].abs() <= 1e-12 {
            return None;
        }
        if pivot != k {
            for j in 0..n {
                a.swap(k * n + j, pivot * n + j);
            }
            b.swap(k, pivot);
        }
        for i in (k + 1)..n {
            let factor = a[i * n + k] / a[k * n + k];
            for j in k..n {
                a[i * n + j] -= factor * a[k * n + j];
            }
            b[i] -= factor * b[k];
        }
    }
    let mut x = vec![0.0; n];
    for k in (0..n).rev() {
        let mut sum = b[k];
        for j in (k + 1)..n {
            sum -= a[k * n + j] * x[j];
        }
        x[k] = sum / a[k * n + k];
    }
    Some(x)
}

fn interpolated(values: &[f32], size: usize, pt: [f64; 2]) -> f32 {
    let fx = pt[0].clamp(0.0, (size - 1) as f64);
    let fy = pt[1].clamp(0.0, (size - 1) as f64);
    let x0 = (fx as usize).min(size - 2);
    let y0 = (fy as usize).min(size - 2);
    let ax = (fx - x0 as f64) as f32;
    let ay = (fy - y0 as f64) as f32;
    let top = values[y0 * size + x0] * (1.0 - ax) + values[y0 * size + x0 + 1] * ax;
    let bottom = values[(y0 + 1) * size + x0] * (1.0 - ax) + values[(y0 + 1) * size + x0 + 1] * ax;
    top * (1.0 - ay) + bottom * ay
}

// ---------------------------------------------------------------------------
// 2D Mask Primitives (StenosisMeasurement.swift MARK: - Masks)
// ---------------------------------------------------------------------------

fn nearest_in_mask(mask: &[bool], size: usize, pixel: usize, within: usize) -> Option<usize> {
    if mask[pixel] {
        return Some(pixel);
    }
    let px = (pixel % size) as isize;
    let py = (pixel / size) as isize;
    let w = within as isize;
    let w2 = w * w;
    let max_i = size as isize - 1;
    let mut best: Option<(usize, isize)> = None;
    for y in (py - w).max(0)..=(py + w).min(max_i) {
        for x in (px - w).max(0)..=(px + w).min(max_i) {
            let idx = y as usize * size + x as usize;
            if mask[idx] {
                let d = (x - px) * (x - px) + (y - py) * (y - py);
                if d <= w2 && best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((idx, d));
                }
            }
        }
    }
    best.map(|(i, _)| i)
}

fn regions(mask: &[bool], size: usize, at_least: usize) -> Vec<bool> {
    let mut result = vec![false; mask.len()];
    let mut seen = vec![false; mask.len()];
    let max_i = size as isize - 1;
    for start in 0..mask.len() {
        if !mask[start] || seen[start] {
            continue;
        }
        let mut stack = vec![start];
        let mut members = vec![start];
        seen[start] = true;
        while let Some(p) = stack.pop() {
            let x = (p % size) as isize;
            let y = (p / size) as isize;
            for ny in (y - 1).max(0)..=(y + 1).min(max_i) {
                for nx in (x - 1).max(0)..=(x + 1).min(max_i) {
                    let n = ny as usize * size + nx as usize;
                    if mask[n] && !seen[n] {
                        seen[n] = true;
                        stack.push(n);
                        members.push(n);
                    }
                }
            }
        }
        if members.len() >= at_least {
            for m in members {
                result[m] = true;
            }
        }
    }
    result
}

fn reach(seeds: &[bool], mask: &[bool], size: usize) -> Vec<bool> {
    let mut result = seeds.to_vec();
    let mut stack: Vec<usize> = seeds
        .iter()
        .enumerate()
        .filter_map(|(i, &s)| s.then_some(i))
        .collect();
    let max_i = size as isize - 1;
    while let Some(p) = stack.pop() {
        let x = (p % size) as isize;
        let y = (p / size) as isize;
        for ny in (y - 1).max(0)..=(y + 1).min(max_i) {
            for nx in (x - 1).max(0)..=(x + 1).min(max_i) {
                let n = ny as usize * size + nx as usize;
                if mask[n] && !result[n] {
                    result[n] = true;
                    stack.push(n);
                }
            }
        }
    }
    result
}

fn touches(mask: &[bool], other: &[bool], size: usize) -> bool {
    let max_i = size as isize - 1;
    for (i, &m) in mask.iter().enumerate() {
        if !m {
            continue;
        }
        let x = (i % size) as isize;
        let y = (i / size) as isize;
        for ny in (y - 1).max(0)..=(y + 1).min(max_i) {
            for nx in (x - 1).max(0)..=(x + 1).min(max_i) {
                if other[ny as usize * size + nx as usize] {
                    return true;
                }
            }
        }
    }
    false
}

pub fn component(mask: &[bool], size: usize, start: usize) -> Vec<bool> {
    let mut result = vec![false; mask.len()];
    if !mask[start] {
        return result;
    }
    let mut stack = vec![start];
    result[start] = true;
    while let Some(p) = stack.pop() {
        let x = p % size;
        let y = p / size;
        if x > 0 {
            let n = p - 1;
            if mask[n] && !result[n] {
                result[n] = true;
                stack.push(n);
            }
        }
        if x + 1 < size {
            let n = p + 1;
            if mask[n] && !result[n] {
                result[n] = true;
                stack.push(n);
            }
        }
        if y > 0 {
            let n = p - size;
            if mask[n] && !result[n] {
                result[n] = true;
                stack.push(n);
            }
        }
        if y + 1 < size {
            let n = p + size;
            if mask[n] && !result[n] {
                result[n] = true;
                stack.push(n);
            }
        }
    }
    result
}

fn fill_holes_excluding_tissue(
    lumen: &mut Vec<bool>,
    size: usize,
    values: &[f32],
    edge: f32,
    tissue_rad: f64,
    seed: usize,
) {
    let mut filled = lumen.clone();
    fill_holes(&mut filled, size);
    let dark: Vec<bool> = (0..filled.len())
        .map(|i| filled[i] && !lumen[i] && values[i] < edge)
        .collect();
    if !dark.iter().any(|&b| b) {
        *lumen = filled;
        return;
    }
    let depth = distance_transform(&dark, size, true);
    let deep: Vec<bool> = depth.iter().map(|&d| d > tissue_rad).collect();
    let tissue = reach(&deep, &dark, size);
    if !tissue.iter().any(|&b| b) {
        *lumen = filled;
        return;
    }
    for i in 0..filled.len() {
        if tissue[i] {
            filled[i] = false;
        }
    }
    *lumen = component(&filled, size, seed);
}

pub fn fill_holes(mask: &mut [bool], size: usize) {
    let out = outside_mask(mask, size);
    for (m, &o) in mask.iter_mut().zip(&out) {
        if !o {
            *m = true;
        }
    }
}

fn outside_mask(mask: &[bool], size: usize) -> Vec<bool> {
    let mut outside = vec![false; mask.len()];
    let mut stack = Vec::new();
    for i in 0..size {
        for p in [i, (size - 1) * size + i, i * size, i * size + size - 1] {
            if !mask[p] && !outside[p] {
                outside[p] = true;
                stack.push(p);
            }
        }
    }
    while let Some(p) = stack.pop() {
        let x = p % size;
        let y = p / size;
        if x > 0 {
            let n = p - 1;
            if !mask[n] && !outside[n] {
                outside[n] = true;
                stack.push(n);
            }
        }
        if x + 1 < size {
            let n = p + 1;
            if !mask[n] && !outside[n] {
                outside[n] = true;
                stack.push(n);
            }
        }
        if y > 0 {
            let n = p - size;
            if !mask[n] && !outside[n] {
                outside[n] = true;
                stack.push(n);
            }
        }
        if y + 1 < size {
            let n = p + size;
            if !mask[n] && !outside[n] {
                outside[n] = true;
                stack.push(n);
            }
        }
    }
    outside
}

/// 3-4 chamfer distance transform (IsiX `Stenosis.distanceTransform`).
pub fn distance_transform(mask: &[bool], size: usize, border_is_outside: bool) -> Vec<f64> {
    let far: i32 = i32::MAX / 4;
    let beyond = if border_is_outside { 0 } else { far };
    let mut d: Vec<i32> = mask.iter().map(|&m| if m { far } else { 0 }).collect();
    let at = |d: &[i32], x: isize, y: isize| -> i32 {
        if x < 0 || y < 0 || x >= size as isize || y >= size as isize {
            beyond
        } else {
            d[y as usize * size + x as usize]
        }
    };
    for y in 0..size {
        for x in 0..size {
            let idx = y * size + x;
            if d[idx] > 0 {
                let xi = x as isize;
                let yi = y as isize;
                let v = d[idx]
                    .min(at(&d, xi - 1, yi) + 3)
                    .min(at(&d, xi, yi - 1) + 3)
                    .min(at(&d, xi - 1, yi - 1) + 4)
                    .min(at(&d, xi + 1, yi - 1) + 4);
                d[idx] = v;
            }
        }
    }
    for y in (0..size).rev() {
        for x in (0..size).rev() {
            let idx = y * size + x;
            if d[idx] > 0 {
                let xi = x as isize;
                let yi = y as isize;
                let v = d[idx]
                    .min(at(&d, xi + 1, yi) + 3)
                    .min(at(&d, xi, yi + 1) + 3)
                    .min(at(&d, xi + 1, yi + 1) + 4)
                    .min(at(&d, xi - 1, yi + 1) + 4);
                d[idx] = v;
            }
        }
    }
    d.into_iter().map(|v| v as f64 / 3.0).collect()
}

/// Convenience helper for projecting a patient-space contour point onto a
/// transverse cross-section pixel `(u_px, v_px)` centered on `frame.point`.
pub fn project_onto_frame(
    pt: [f64; 3],
    frame: &StenosisFrame,
    spacing_mm: f64,
    dim: usize,
) -> [f32; 2] {
    let (x_axis, y_axis) = frame.axes();
    let d = sub3(pt, frame.point);
    let half = (dim / 2) as f64;
    let cx = half + dot3(d, x_axis) / spacing_mm;
    let cy = half + dot3(d, y_axis) / spacing_mm;
    [cx as f32, cy as f32]
}

// Keep unused helper `len3` import clean if not needed directly here.
#[allow(dead_code)]
fn _dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    len3(sub3(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SyntheticSection {
        settings: StenosisSettings,
        size: usize,
        values: Vec<f32>,
    }

    impl SyntheticSection {
        fn new<F: Fn(f64, f64) -> f64>(settings: StenosisSettings, blur: f64, anatomy: F) -> Self {
            let size = grid_size(&settings);
            let c = (size / 2) as isize;
            let mut sharp = vec![0.0f64; size * size];
            for y in 0..size {
                for x in 0..size {
                    sharp[y * size + x] = anatomy(
                        (x as isize - c) as f64 * settings.pixel,
                        (y as isize - c) as f64 * settings.pixel,
                    );
                }
            }
            let reach = (3.0 * blur / settings.pixel).ceil() as isize;
            let kernel: Vec<f64> = (-reach..=reach)
                .map(|k| (-((k as f64 * settings.pixel).powi(2)) / (2.0 * blur * blur)).exp())
                .collect();
            let total: f64 = kernel.iter().sum();
            let pass = |input: &[f64], dx: isize, dy: isize| -> Vec<f64> {
                let mut out = vec![0.0; size * size];
                for y in 0..size {
                    for x in 0..size {
                        let mut sum = 0.0;
                        for (i, &w) in kernel.iter().enumerate() {
                            let off = i as isize - reach;
                            let xx = (x as isize + off * dx).clamp(0, size as isize - 1) as usize;
                            let yy = (y as isize + off * dy).clamp(0, size as isize - 1) as usize;
                            sum += w * input[yy * size + xx];
                        }
                        out[y * size + x] = sum / total;
                    }
                }
                out
            };
            let h = pass(&sharp, 1, 0);
            let v = pass(&h, 0, 1);
            Self {
                settings,
                size,
                values: v.into_iter().map(|x| x as f32).collect(),
            }
        }

        fn area(&self, mask: &[bool]) -> f64 {
            mask.iter().filter(|&&b| b).count() as f64 * self.settings.pixel * self.settings.pixel
        }

        fn sample(&self, p: [f64; 3]) -> f32 {
            let c = (self.size / 2) as f64;
            let x = (p[0] / self.settings.pixel + c).round() as isize;
            let y = (p[1] / self.settings.pixel + c).round() as isize;
            if x < 0 || y < 0 || x >= self.size as isize || y >= self.size as isize {
                0.0
            } else {
                self.values[y as usize * self.size + x as usize]
            }
        }
    }

    #[test]
    fn carotid_stenosis_excludes_dense_calcium_and_measures_nascet() {
        let settings = StenosisSettings::for_vessel(Vessel::Carotid);
        // Healthy distal reference: 2.0 mm radius lumen at 400 HU in 50 HU tissue.
        let healthy = SyntheticSection::new(settings, 0.35, |x, y| {
            if (x * x + y * y).sqrt() <= 2.0 { 400.0 } else { 50.0 }
        });
        // Stenotic section: 1.0 mm radius lumen (50% diameter / 75% area stenosis)
        // bordered by dense 1200 HU calcified plaque on the +x wall.
        let calcified = SyntheticSection::new(settings, 0.35, |x, y| {
            let r = (x * x + y * y).sqrt();
            if r <= 1.0 {
                400.0
            } else if r <= 2.2 && y.atan2(x).abs() <= std::f64::consts::FRAC_PI_2 {
                1200.0
            } else {
                50.0
            }
        });

        let places: Vec<Place> = (0..=40)
            .map(|i| {
                let z = i as f64 * 0.5;
                Place {
                    col: i,
                    position: z,
                    relative_position: z / 20.0,
                    frame: StenosisFrame::new([0.0, 0.0, z], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
                    erasures: Vec::new(),
                }
            })
            .collect();
        let ref_range = default_reference(20.0);
        let sample = |p: [f64; 3]| {
            if (6.0..=10.0).contains(&p[2]) {
                calcified.sample(p)
            } else {
                healthy.sample(p)
            }
        };
        let (sections, contrast) =
            measure_sections(&places, &settings, Some(ref_range), None, None, &sample);
        assert!(contrast.is_some_and(|c| (c - 400.0).abs() < 20.0));
        let res = compute_result(&sections, ref_range).expect("valid NASCET result");

        // Calcium must be excluded, so NASCET detects the severe stenosis (~50% true + ~10%
        // blooming of 1200 HU calcium into the 1.0 mm lumen), instead of letting calcium
        // count as lumen and hide the narrowing.
        assert!(res.calcium_beside_count > 0 && res.minimum_calcium_beside);
        assert!(
            (45.0..=65.0).contains(&res.nascet_by_diameter),
            "expected calcified NASCET diameter stenosis in 45..=65%, got {:.1}%",
            res.nascet_by_diameter
        );
        assert!(
            (65.0..=88.0).contains(&res.nascet_by_area),
            "expected calcified NASCET area stenosis in 65..=88%, got {:.1}%",
            res.nascet_by_area
        );

        // Without calcium, the exact same 1.0 mm vs 2.0 mm narrowing reads right at 50% / 75%.
        let clean_tight = SyntheticSection::new(settings, 0.35, |x, y| {
            if (x * x + y * y).sqrt() <= 1.0 { 400.0 } else { 50.0 }
        });
        let sample_clean = |p: [f64; 3]| {
            if (6.0..=10.0).contains(&p[2]) {
                clean_tight.sample(p)
            } else {
                healthy.sample(p)
            }
        };
        let (clean_secs, _) =
            measure_sections(&places, &settings, Some(ref_range), None, None, &sample_clean);
        let clean_res = compute_result(&clean_secs, ref_range).expect("clean NASCET result");
        assert_eq!(clean_res.calcium_beside_count, 0);
        assert!(
            (clean_res.nascet_by_diameter - 50.0).abs() < 4.0,
            "expected ~50% clean diameter stenosis, got {:.1}%",
            clean_res.nascet_by_diameter
        );
        assert!(
            (clean_res.nascet_by_area - 75.0).abs() < 6.0,
            "expected ~75% clean area stenosis, got {:.1}%",
            clean_res.nascet_by_area
        );
    }

    #[test]
    fn coronary_interpolates_proximal_and_distal_references_and_measures_plaque_bands() {
        let settings = StenosisSettings::for_vessel(Vessel::Coronary);
        let length = 20.0;
        let places: Vec<Place> = (0..=40)
            .map(|i| {
                let z = i as f64 * 0.5;
                Place {
                    col: i,
                    position: z,
                    relative_position: z / length,
                    frame: StenosisFrame::new([0.0, 0.0, z], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
                    erasures: Vec::new(),
                }
            })
            .collect();

        // Tapering coronary artery in epicardial fat (-80 HU):
        // Healthy radius tapers from 1.75 mm proximally to 1.25 mm distally (1.50 mm at midpoint),
        // narrowed to 0.75 mm at midpoint (50% diameter stenosis) surrounded by fibrous plaque (180 HU).
        let sample = |p: [f64; 3]| -> f32 {
            let z = p[2];
            let healthy_r = 1.5 + 0.5 * (0.5 - z / length);
            let r_lumen = if (8.0..=12.0).contains(&z) { 0.75 } else { healthy_r };
            let r_wall = healthy_r + 0.4;
            let rho = (p[0] * p[0] + p[1] * p[1]).sqrt();
            if rho <= r_lumen {
                400.0
            } else if rho <= r_wall {
                if (8.0..=12.0).contains(&z) && p[0] > 0.0 {
                    180.0 // fibrous plaque
                } else {
                    60.0 // fibro-fatty vessel wall
                }
            } else {
                -80.0 // epicardial fat
            }
        };
        let prox = default_proximal_reference(length);
        let dist = default_reference(length);
        let (sections, _) =
            measure_sections(&places, &settings, Some(dist), Some(prox), None, &sample);
        let res = compute_result_two(&sections, prox, dist).expect("valid coronary result");
        assert!(res.proximal_reference.is_some() && res.distal_reference.is_some());
        assert!(
            res.proximal_reference.unwrap().diameter > res.distal_reference.unwrap().diameter,
            "proximal diameter should exceed distal on a tapering vessel"
        );
        assert!(
            (res.nascet_by_diameter - 50.0).abs() < 10.0,
            "expected ~50% coronary diameter stenosis against interpolated reference, got {:.1}%",
            res.nascet_by_diameter
        );

        let plaque = compute_plaque(&sections, settings.step, settings.plaque.unwrap())
            .expect("coronary outer wall plaque should be measured in fat");
        assert!(plaque.plaque_volume > 0.0 && plaque.burden() > 0.0 && plaque.burden() < 100.0);
        // Fibro-fatty wall (band 1) + fibrous plaque (band 2) should both be present.
        assert!(plaque.band_volumes[1] > 0.0 && plaque.band_volumes[2] > 0.0);
    }

    #[test]
    fn calcium_margin_never_enlarges_lumen_and_hand_erasure_removes_pixels() {
        let mut settings = StenosisSettings::for_vessel(Vessel::Carotid);
        let sec = SyntheticSection::new(settings, 0.35, |x, y| {
            let r = (x * x + y * y).sqrt();
            if r <= 2.0 {
                400.0
            } else if r <= 3.0 && y.atan2(x).abs() <= 0.7 {
                1200.0
            } else {
                50.0
            }
        });
        let base = segment(&sec.values, sec.size, &settings, Some(400.0), &[]).unwrap();
        settings.calcium_margin = 0.4;
        let with_margin = segment(&sec.values, sec.size, &settings, Some(400.0), &[]).unwrap();
        assert!(sec.area(&with_margin.mask) <= sec.area(&base.mask));
        assert!(with_margin.calcium_beside);

        // Hand erasure removes part of the lumen and marks `erased_some`.
        let frame = StenosisFrame::new([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
        let erasure = Erasure {
            points: vec![[1.5, 0.0, 0.0]],
            radius: 0.6,
        };
        let emask = erased_mask(&[erasure], &frame, sec.size, settings.pixel);
        let after_erase = segment(&sec.values, sec.size, &settings, Some(400.0), &emask).unwrap();
        assert!(after_erase.erased_some);
        assert!(sec.area(&after_erase.mask) < sec.area(&with_margin.mask));
    }

    #[test]
    fn restenosis_inside_stent_excludes_strut_ring_and_neointima() {
        let settings = StenosisSettings::for_vessel(Vessel::Carotid);
        // 2 mm stent ring at 3000 HU (blurred 0.4 mm so peak < 1.6x contrast), eccentric 1.0 mm lumen
        // against +x wall, neointima at 50 HU in the rest of the stent.
        let inner = 1.0;
        let stent = SyntheticSection::new(settings, 0.4, |x, y| {
            if (x * x + y * y).sqrt() <= inner {
                return 400.0;
            }
            let sx = x + 2.0 - inner;
            if ((sx * sx + y * y).sqrt() - 2.0).abs() <= 0.075 {
                3000.0
            } else {
                50.0
            }
        });
        let seg = segment(&stent.values, stent.size, &settings, Some(400.0), &[])
            .expect("stented lumen segmented");
        let area = stent.area(&seg.mask);
        let true_inner = std::f64::consts::PI * inner * inner;
        let full_stent = std::f64::consts::PI * 2.0 * 2.0;
        assert!(
            area < full_stent * 0.65 && (area - true_inner).abs() < true_inner * 0.5,
            "expected lumen near inner restenosis ({true_inner:.1} mm²), not whole stent ({full_stent:.1} mm²); got {area:.1} mm²"
        );
    }
}
