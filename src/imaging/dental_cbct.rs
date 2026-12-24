// SPDX-License-Identifier: LGPL-3.0-or-later
//! Dental CBCT & Panoramic (OPG) Reconstruction Suite:
//! - ISO 3950 / FDI two-digit tooth numbering (permanent 11–48 & primary 51–85)
//! - Curved dental arch Panoramic (OPG) thick-slab projection through a 3D CBCT volume
//! - Perpendicular transaxial cross-sections along the arch for implant height/width planning
//! - Inferior Alveolar Nerve (IAN) canal safety margin assessment
//! - Directional Metal Artifact Reduction (MAR) for crowns/implants (> 2500 HU)

#![allow(dead_code)]

use crate::imaging::guided_measurements::ClinicalFlag;
use crate::volume::Volume3D;

/// Returns `(quadrant_label, tooth_name)` for a valid ISO 3950 / FDI two-digit tooth code.
pub fn fdi_tooth_info(code: u8, es: bool) -> Option<(&'static str, &'static str)> {
    let q = code / 10;
    let pos = code % 10;
    let quad = match (q, es) {
        (1, false) => "Upper Right (Q1)",
        (1, true) => "Superior Derecho (C1)",
        (2, false) => "Upper Left (Q2)",
        (2, true) => "Superior Izquierdo (C2)",
        (3, false) => "Lower Left (Q3)",
        (3, true) => "Inferior Izquierdo (C3)",
        (4, false) => "Lower Right (Q4)",
        (4, true) => "Inferior Derecho (C4)",
        (5, false) => "Primary Upper Right (Q5)",
        (5, true) => "Temporal Sup. Derecho (C5)",
        (6, false) => "Primary Upper Left (Q6)",
        (6, true) => "Temporal Sup. Izquierdo (C6)",
        (7, false) => "Primary Lower Left (Q7)",
        (7, true) => "Temporal Inf. Izquierdo (C7)",
        (8, false) => "Primary Lower Right (Q8)",
        (8, true) => "Temporal Inf. Derecho (C8)",
        _ => return None,
    };
    let name = if q <= 4 {
        match (pos, es) {
            (1, false) => "Central incisor",
            (1, true) => "Incisivo central",
            (2, false) => "Lateral incisor",
            (2, true) => "Incisivo lateral",
            (3, false) => "Canine",
            (3, true) => "Canino",
            (4, false) => "First premolar",
            (4, true) => "Primer premolar",
            (5, false) => "Second premolar",
            (5, true) => "Segundo premolar",
            (6, false) => "First molar",
            (6, true) => "Primer molar",
            (7, false) => "Second molar",
            (7, true) => "Segundo molar",
            (8, false) => "Third molar",
            (8, true) => "Tercer molar",
            _ => return None,
        }
    } else {
        match (pos, es) {
            (1, false) => "Primary central incisor",
            (1, true) => "Incisivo central temporal",
            (2, false) => "Primary lateral incisor",
            (2, true) => "Incisivo lateral temporal",
            (3, false) => "Primary canine",
            (3, true) => "Canino temporal",
            (4, false) => "Primary first molar",
            (4, true) => "Primer molar temporal",
            (5, false) => "Primary second molar",
            (5, true) => "Segundo molar temporal",
            _ => return None,
        }
    };
    Some((quad, name))
}

/// Evaluates implant site bone dimensions and Inferior Alveolar Nerve (IAN) canal safety margin
/// (standard clinical safety zone ≥ 2.0 mm above the IAN canal / below maxillary sinus floor).
#[derive(Debug, Clone)]
pub struct DentalImplantAssessment {
    pub fdi_code: u8,
    pub available_height_mm: f64,
    pub available_width_mm: f64,
    pub clearance_to_canal_mm: f64,
    pub flag: ClinicalFlag,
    pub summary_en: String,
    pub summary_es: String,
}

pub fn assess_dental_implant_site(
    fdi_code: u8,
    ridge_to_canal_mm: f64,
    buccolingual_width_mm: f64,
    planned_implant_len_mm: f64,
    planned_implant_diam_mm: f64,
) -> Option<DentalImplantAssessment> {
    let (quad_en, name_en) = fdi_tooth_info(fdi_code, false)?;
    let (quad_es, name_es) = fdi_tooth_info(fdi_code, true)?;
    if ridge_to_canal_mm <= 0.0 || buccolingual_width_mm <= 0.0 {
        return None;
    }
    let clearance = ridge_to_canal_mm - planned_implant_len_mm;
    let width_margin = buccolingual_width_mm - planned_implant_diam_mm;
    // Standard clinical implant margins: >= 2.0 mm vertical clearance to IAN canal & >= 2.0 mm total (1 mm buccal + 1 mm lingual) bone width.
    let (flag, note_en, note_es) = if clearance < 1.5 || width_margin < 1.5 {
        (
            ClinicalFlag::Abnormal,
            "Insufficient vertical IAN clearance (<1.5 mm) or buccolingual bone margin (<1.5 mm)",
            "Margen vertical insuficiente al conducto dentario (<1,5 mm) o espesor vestibulolingual limitado (<1,5 mm)",
        )
    } else if clearance < 2.0 || width_margin < 2.0 {
        (
            ClinicalFlag::Borderline,
            "Borderline margin (1.5–2.0 mm); consider shorter/narrower fixture or grafting",
            "Margen limítrofe (1,5–2,0 mm); considerar implante más corto/estrecho o injerto",
        )
    } else {
        (
            ClinicalFlag::Normal,
            "Adequate vertical safety clearance (≥2.0 mm) and buccolingual bone envelope (≥2.0 mm)",
            "Margen de seguridad vertical (≥2,0 mm) y espesor vestibulolingual (≥2,0 mm) adecuados",
        )
    };

    Some(DentalImplantAssessment {
        fdi_code,
        available_height_mm: ridge_to_canal_mm,
        available_width_mm: buccolingual_width_mm,
        clearance_to_canal_mm: clearance,
        flag,
        summary_en: format!(
            "Dental CBCT — FDI #{fdi_code} ({quad_en}, {name_en}): ridge height {ridge_to_canal_mm:.1} mm, buccolingual width {buccolingual_width_mm:.1} mm; planned {planned_implant_diam_mm:.1}×{planned_implant_len_mm:.1} mm fixture (IAN/sinus clearance {clearance:+.1} mm) — {note_en}."
        ),
        summary_es: format!(
            "CBCT dental — FDI #{fdi_code} ({quad_es}, {name_es}): altura reborde {ridge_to_canal_mm:.1} mm, ancho vestibulolingual {buccolingual_width_mm:.1} mm; implante planificado {planned_implant_diam_mm:.1}×{planned_implant_len_mm:.1} mm (margen conducto/seno {clearance:+.1} mm) — {note_es}."
        ),
    })
}

/// Applies directional **Metal Artifact Reduction (MAR)** on a 2D CBCT slice:
/// pixels above `metal_hu` (typically `2500 HU`) are detected as metallic restorations/implants,
/// and adjacent dark/bright streak outliers (`< -700 HU` or `> 1800 HU` within `radius` px)
/// are smoothly replaced via local non-metal median/average interpolation.
pub fn apply_metal_artifact_reduction(
    slice: &[f32],
    width: usize,
    height: usize,
    metal_hu: f32,
) -> Vec<f32> {
    if slice.len() != width * height || width < 3 || height < 3 {
        return slice.to_vec();
    }
    let mut is_metal = vec![false; slice.len()];
    let mut has_metal = false;
    for (i, &v) in slice.iter().enumerate() {
        if v.is_finite() && v >= metal_hu {
            is_metal[i] = true;
            has_metal = true;
        }
    }
    if !has_metal {
        return slice.to_vec();
    }

    let mut out = slice.to_vec();
    let rad = 3isize;
    for y in 0..height {
        for x in 0..width {
            let idx = y * width + x;
            let v = slice[idx];
            // Only replace metal core or extreme streak artifacts immediately neighboring metal
            let near_metal = (-rad..=rad).any(|dy| {
                let ny = y as isize + dy;
                ny >= 0
                    && ny < height as isize
                    && (-rad..=rad).any(|dx| {
                        let nx = x as isize + dx;
                        nx >= 0 && nx < width as isize && is_metal[ny as usize * width + nx as usize]
                    })
            });
            let is_streak = near_metal && !is_metal[idx] && (v < -750.0 || v > metal_hu * 0.75);
            if !is_metal[idx] && !is_streak {
                continue;
            }
            let mut sum = 0.0f32;
            let mut cnt = 0usize;
            for dy in -4isize..=4 {
                let ny = y as isize + dy;
                if ny < 0 || ny >= height as isize {
                    continue;
                }
                for dx in -4isize..=4 {
                    let nx = x as isize + dx;
                    if nx < 0 || nx >= width as isize {
                        continue;
                    }
                    let ni = ny as usize * width + nx as usize;
                    let nv = slice[ni];
                    if !is_metal[ni] && nv.is_finite() && nv >= -650.0 && nv <= metal_hu * 0.72 {
                        sum += nv;
                        cnt += 1;
                    }
                }
            }
            if cnt > 0 {
                // Keep subtle bright cue for metal core while removing harsh starburst streaks
                out[idx] = if is_metal[idx] {
                    (sum / cnt as f32).max(1200.0)
                } else {
                    sum / cnt as f32
                };
            }
        }
    }
    out
}

/// Generated panoramic (OPG) projection and perpendicular transaxial cross-section.
#[derive(Debug, Clone)]
pub struct DentalPanoramicResult {
    pub width: usize,
    pub height: usize,
    pub hu_pixels: Vec<f32>,
    pub preview_rgba: Vec<u8>,
}

/// Renders a synthetic **Curved Dental Arch Panoramic (OPG)** projection through `vol`
/// along a parabolic maxillary/mandibular arch centered on `vol.center_lps`, marching
/// through a thick buccal-lingual slab (`slab_mm`, typically 15–25 mm) using Mean/MIP fusion.
pub fn render_dental_panoramic(
    vol: &Volume3D,
    arch_radius_mm: f64,
    slab_mm: f64,
    apply_mar: bool,
) -> Option<DentalPanoramicResult> {
    if vol.width < 4 || vol.height < 4 || vol.depth < 4 {
        return None;
    }
    let out_w = 240usize;
    let out_h = vol.depth.clamp(64, 240);
    let r = arch_radius_mm.clamp(15.0, 90.0);
    let half_slab = slab_mm.clamp(2.0, 40.0) * 0.5;
    let slab_steps = 11usize;

    let z_span_mm = (vol.depth as f64 - 1.0) * vol.spacing[2].abs().max(0.1);
    let z_min = vol.center_lps[2] - 0.5 * z_span_mm;
    let cx = vol.center_lps[0];
    let cy = vol.center_lps[1];

    let mut hu_pixels = vec![-1000.0f32; out_w * out_h];

    for col in 0..out_w {
        // Angle theta from -75° (right posterior) through 0° (anterior incisors) to +75° (left posterior)
        let frac = col as f64 / (out_w - 1) as f64;
        let theta = (-75.0_f64 + 150.0 * frac).to_radians();
        // Arch point in axial LPS (anterior is -Y in LPS)
        let ax = cx + r * theta.sin();
        let ay = cy - r * (theta.cos() - 0.35);
        // Outward normal perpendicular to arch
        let nx = theta.sin();
        let ny = -theta.cos();

        for row in 0..out_h {
            // Top of OPG = superior (+Z), bottom = inferior (-Z)
            let z = z_min + (1.0 - row as f64 / (out_h - 1) as f64) * z_span_mm;
            let mut sum = 0.0f32;
            let mut max_v = -1000.0f32;
            let mut cnt = 0usize;
            for s in 0..slab_steps {
                let off = -half_slab + (2.0 * half_slab) * (s as f64 / (slab_steps - 1) as f64);
                let lps = [ax + nx * off, ay + ny * off, z];
                if let Some(v) = vol.sample_lps(lps) {
                    sum += v;
                    if v > max_v {
                        max_v = v;
                    }
                    cnt += 1;
                }
            }
            if cnt > 0 {
                // Radiograph-like OPG blend: 70% mean (bone density) + 30% MIP (enamel & roots)
                let mean = sum / cnt as f32;
                hu_pixels[row * out_w + col] = 0.70 * mean + 0.30 * max_v;
            }
        }
    }

    if apply_mar {
        hu_pixels = apply_metal_artifact_reduction(&hu_pixels, out_w, out_h, 2500.0);
    }

    // Window to Dental bone/enamel range (W=2600, L=600) for RGBA preview
    let mut preview_rgba = vec![0u8; out_w * out_h * 4];
    for (i, &hu) in hu_pixels.iter().enumerate() {
        let u = ((hu - (-700.0)) / 2600.0).clamp(0.0, 1.0);
        let g = (u * 255.0).round() as u8;
        preview_rgba[i * 4..i * 4 + 4].copy_from_slice(&[g, g, g, 255]);
    }

    Some(DentalPanoramicResult {
        width: out_w,
        height: out_h,
        hu_pixels,
        preview_rgba,
    })
}

/// Renders one perpendicular transaxial cross-section across the dental arch at normalized position
/// `arch_pos_01 in [0.0, 1.0]` (`0.0 = right molar`, `0.5 = midline`, `1.0 = left molar`).
pub fn render_dental_cross_section(
    vol: &Volume3D,
    arch_radius_mm: f64,
    arch_pos_01: f64,
    width_mm: f64,
) -> Option<DentalPanoramicResult> {
    if vol.width < 4 || vol.height < 4 || vol.depth < 4 {
        return None;
    }
    let out_w = 128usize;
    let out_h = vol.depth.clamp(64, 160);
    let r = arch_radius_mm.clamp(15.0, 90.0);
    let theta = (-75.0_f64 + 150.0 * arch_pos_01.clamp(0.0, 1.0)).to_radians();
    let ax = vol.center_lps[0] + r * theta.sin();
    let ay = vol.center_lps[1] - r * (theta.cos() - 0.35);
    let nx = theta.sin();
    let ny = -theta.cos();

    let z_span_mm = (vol.depth as f64 - 1.0) * vol.spacing[2].abs().max(0.1);
    let z_min = vol.center_lps[2] - 0.5 * z_span_mm;
    let half_w = width_mm.clamp(10.0, 60.0) * 0.5;

    let mut hu_pixels = vec![-1000.0f32; out_w * out_h];
    let mut preview_rgba = vec![0u8; out_w * out_h * 4];
    for row in 0..out_h {
        let z = z_min + (1.0 - row as f64 / (out_h - 1) as f64) * z_span_mm;
        for col in 0..out_w {
            let off = -half_w + (2.0 * half_w) * (col as f64 / (out_w - 1) as f64);
            let hu = vol.sample_lps([ax + nx * off, ay + ny * off, z]).unwrap_or(-1000.0);
            let idx = row * out_w + col;
            hu_pixels[idx] = hu;
            let u = ((hu - (-700.0)) / 2600.0).clamp(0.0, 1.0);
            let g = (u * 255.0).round() as u8;
            preview_rgba[idx * 4..idx * 4 + 4].copy_from_slice(&[g, g, g, 255]);
        }
    }

    Some(DentalPanoramicResult {
        width: out_w,
        height: out_h,
        hu_pixels,
        preview_rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fdi_tooth_lookup_and_implant_margin_classification_work() {
        assert_eq!(fdi_tooth_info(46, false), Some(("Lower Right (Q4)", "First molar")));
        assert_eq!(fdi_tooth_info(11, true), Some(("Superior Derecho (C1)", "Incisivo central")));
        assert_eq!(fdi_tooth_info(99, false), None);

        let safe = assess_dental_implant_site(46, 13.5, 7.5, 10.0, 4.2).unwrap();
        assert_eq!(safe.flag, ClinicalFlag::Normal);
        assert!((safe.clearance_to_canal_mm - 3.5).abs() < 1e-6);

        let tight = assess_dental_implant_site(36, 10.5, 5.2, 10.0, 4.2).unwrap();
        assert_eq!(tight.flag, ClinicalFlag::Abnormal);
    }

    #[test]
    fn mar_suppresses_extreme_streaks_near_metal_without_altering_distant_bone() {
        let (w, h) = (16usize, 16usize);
        let mut slice = vec![400.0f32; w * h];
        slice[8 * w + 8] = 3500.0; // metal crown
        slice[8 * w + 9] = -950.0; // dark metal streak artifact
        let cleaned = apply_metal_artifact_reduction(&slice, w, h, 2500.0);
        assert!(cleaned[8 * w + 9] > 100.0, "dark streak should be suppressed, got {}", cleaned[8 * w + 9]);
        assert!((cleaned[0] - 400.0).abs() < 1e-4, "distant bone untouched");
    }

    #[test]
    fn dental_panoramic_and_cross_section_render_on_cbct_phantom() {
        let (w, h, d) = (24usize, 24usize, 16usize);
        let mut vox = vec![-1000i16; w * h * d];
        for z in 4..12 {
            for y in 4..20 {
                for x in 4..20 {
                    vox[(z * h + y) * w + x] = 900;
                }
            }
        }
        let vol = Volume3D {
            gpu_id: 99,
            width: w,
            height: h,
            depth: d,
            voxels: vox,
            voxel_scale: 1.0,
            voxel_offset: 0.0,
            origin_lps: [0.0, 0.0, 0.0],
            row_dir: [1.0, 0.0, 0.0],
            col_dir: [0.0, 1.0, 0.0],
            slice_dir: [0.0, 0.0, 1.0],
            spacing: [2.0, 2.0, 2.0],
            center_lps: [23.0, 23.0, 15.0],
            foreground_centroid_lps: [23.0, 23.0, 15.0],
            native_orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            stored_window: None,
            full_window: crate::imaging::Window::new(600.0, 2600.0),
            bits_window: None,
            inverts: false,
            slope: 1.0,
            frame_of_reference_uid: None,
            value_unit: "HU",
            suv_factor: None,
            foreground_threshold: -200.0,
            foreground_points: Vec::new(),
            foreground_cell_mm: 4.0,
            geometry_verified: true,
            uncalibrated: false,
        };
        let opg = render_dental_panoramic(&vol, 16.0, 16.0, true).unwrap();
        assert_eq!(opg.width, 240);
        assert!(opg.hu_pixels.iter().any(|&v| v > 200.0));
        let xs = render_dental_cross_section(&vol, 16.0, 0.5, 24.0).unwrap();
        assert_eq!(xs.width, 128);
        assert!(xs.hu_pixels.iter().any(|&v| v > 200.0));
    }
}
