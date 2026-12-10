//! Vessel lumen & stenosis profile analysis along a Curved MPR centerline.
//!
//! A simplified rebuild, not a port: it plots cross-sectional lumen area (mm²),
//! minimum lumen area (MLA), reference area, and % area / % diameter stenosis along
//! any vessel path, with the lumen taken as everything above one HU threshold.
//! IsiX's real method (`Modules/IsiXImaging/Sources/ViewerReconstruction/
//! StenosisMeasurement.swift`, `StenosisPlaque.swift`, with `StenosisMeasurementTests`)
//! excludes calcium, interpolates a coronary reference and grades NASCET; it is
//! still to be ported (DEVIATIONS.md).

use crate::frame::Pixels;
use crate::imaging::cpr::Straightened;
use crate::volume::Volume3D;

/// One cross-sectional measurement along the vessel centerline.
#[derive(Debug, Clone, Copy)]
pub struct StenosisSection {
    /// Column index into `Straightened::path`.
    pub col: usize,
    /// Distance from start of the centerline in mm.
    pub position_mm: f64,
    /// Cross-sectional lumen area in mm².
    pub area_mm2: f64,
    /// Equivalent lumen diameter `2 * sqrt(area / pi)` in mm.
    pub diameter_mm: f64,
    /// Whether a connected contrast lumen was found at the center.
    pub is_valid: bool,
}

/// Summary of a vessel stenosis measurement along a curved centerline.
#[derive(Debug, Clone)]
pub struct StenosisProfile {
    pub sections: Vec<StenosisSection>,
    pub stretch_length_mm: f64,
    pub min_col: usize,
    pub min_position_mm: f64,
    pub min_area_mm2: f64,
    pub min_diameter_mm: f64,
    pub ref_area_mm2: f64,
    pub ref_diameter_mm: f64,
    pub area_stenosis_pct: f64,
    pub diameter_stenosis_pct: f64,
}

/// Measures vessel lumen cross-sections along `straight` using a contrast HU threshold
/// (e.g. `150.0` HU for CTA) with 4-connected flood-fill from the centerline center.
pub fn analyze_vessel_stenosis(
    vol: &Volume3D,
    straight: &Straightened,
    lumen_threshold_hu: f32,
    transverse_half_mm: f64,
) -> Option<StenosisProfile> {
    let n_cols = straight.path.len();
    if straight.length_mm < 2.0 || n_cols < 2 {
        return None;
    }
    let num_steps = ((straight.length_mm / 1.5).round() as usize)
        .clamp(8, 120)
        .min(n_cols);
    let mut sections = Vec::with_capacity(num_steps);
    let mut min_area = f64::INFINITY;
    let mut min_pos = 0.0;
    let mut min_col = 0usize;

    for i in 0..num_steps {
        let t = if num_steps > 1 {
            i as f64 / (num_steps - 1) as f64
        } else {
            0.5
        };
        let col = ((t * (n_cols - 1) as f64).round() as usize).min(n_cols - 1);
        let pos_mm = t * straight.length_mm;
        let Some(cross) = straight.cross_section_at(vol, col, transverse_half_mm) else {
            continue;
        };
        let Pixels::Gray(ref values) = cross.pixels else {
            continue;
        };
        let (area_mm2, is_valid) = measure_center_lumen_area(
            values,
            cross.width as usize,
            cross.height as usize,
            straight.spacing,
            lumen_threshold_hu,
        );
        let diameter_mm = 2.0 * (area_mm2 / std::f64::consts::PI).sqrt();
        if is_valid && area_mm2 < min_area {
            min_area = area_mm2;
            min_pos = pos_mm;
            min_col = col;
        }
        sections.push(StenosisSection {
            col,
            position_mm: pos_mm,
            area_mm2,
            diameter_mm,
            is_valid,
        });
    }

    let valid_areas: Vec<f64> = sections
        .iter()
        .filter(|s| s.is_valid)
        .map(|s| s.area_mm2)
        .collect();
    if valid_areas.len() < 3 {
        return None;
    }
    // Reference area: mean of proximal + distal 20% healthy segments (like IsiX Stenosis).
    let edge_n = (valid_areas.len() / 5).max(1);
    let prox_sum: f64 = valid_areas.iter().take(edge_n).sum();
    let dist_sum: f64 = valid_areas.iter().rev().take(edge_n).sum();
    let ref_area = ((prox_sum + dist_sum) / (2 * edge_n) as f64).max(1e-3);
    let ref_diam = 2.0 * (ref_area / std::f64::consts::PI).sqrt();
    let min_diam = 2.0 * (min_area / std::f64::consts::PI).sqrt();
    let area_stenosis_pct = ((1.0 - min_area / ref_area) * 100.0).clamp(0.0, 100.0);
    let diameter_stenosis_pct = ((1.0 - min_diam / ref_diam) * 100.0).clamp(0.0, 100.0);

    Some(StenosisProfile {
        sections,
        stretch_length_mm: straight.length_mm,
        min_col,
        min_position_mm: min_pos,
        min_area_mm2: min_area,
        min_diameter_mm: min_diam,
        ref_area_mm2: ref_area,
        ref_diameter_mm: ref_diam,
        area_stenosis_pct,
        diameter_stenosis_pct,
    })
}

fn measure_center_lumen_area(
    values: &[f32],
    w: usize,
    h: usize,
    pixel_mm: f64,
    threshold: f32,
) -> (f64, bool) {
    if w == 0 || h == 0 || values.len() < w * h {
        return (0.0, false);
    }
    let cx = w / 2;
    let cy = h / 2;
    // Allow small 2-pixel search around center in case centerline is slightly off-center.
    let mut seed = None;
    'search: for dy in -2_isize..=2 {
        for dx in -2_isize..=2 {
            let x = (cx as isize + dx).clamp(0, w as isize - 1) as usize;
            let y = (cy as isize + dy).clamp(0, h as isize - 1) as usize;
            if values[y * w + x] >= threshold {
                seed = Some((x, y));
                break 'search;
            }
        }
    }
    let Some((sx, sy)) = seed else {
        return (0.0, false);
    };
    let mut visited = vec![false; w * h];
    let mut q = std::collections::VecDeque::new();
    visited[sy * w + sx] = true;
    q.push_back((sx, sy));
    let mut count = 0usize;
    while let Some((x, y)) = q.pop_front() {
        count += 1;
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx < w && ny < h {
                let idx = ny * w + nx;
                if !visited[idx] && values[idx] >= threshold {
                    visited[idx] = true;
                    q.push_back((nx, ny));
                }
            }
        }
    }
    (count as f64 * pixel_mm * pixel_mm, count >= 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_lumen_area_detects_stenosis_percentage() {
        // 20x20 grid, 1 mm pixel, circular lumen radius 5 mm -> area ~78 mm² vs radius 2.5 mm -> ~20 mm²
        let make_disk = |r: f64| -> Vec<f32> {
            let mut v = vec![0.0f32; 20 * 20];
            for y in 0..20 {
                for x in 0..20 {
                    let dx = x as f64 - 10.0;
                    let dy = y as f64 - 10.0;
                    if dx * dx + dy * dy <= r * r {
                        v[y * 20 + x] = 300.0;
                    }
                }
            }
            v
        };
        let (a_ref, ok1) = measure_center_lumen_area(&make_disk(5.0), 20, 20, 1.0, 150.0);
        let (a_min, ok2) = measure_center_lumen_area(&make_disk(2.5), 20, 20, 1.0, 150.0);
        assert!(ok1 && ok2);
        let pct = (1.0 - a_min / a_ref) * 100.0;
        assert!(pct > 65.0 && pct < 85.0, "expected ~75% area stenosis, got {pct:.1}%");
    }
}
