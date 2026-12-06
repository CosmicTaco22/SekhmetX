//! Interactive 3D Seeded Lesion Segmentation & Volumetry ("Grow from Seeds").
//!
//! Inspired by 3D Slicer's *Segment Editor* (BSD-3-Clause, `https://www.slicer.org`):
//! Given a 3D seed voxel (e.g. from a Point/Probe ROI placed inside a tumor,
//! hematoma, cyst, or aneurysm), runs a bounded 3D 6-connected region grow in
//! physical mm space and outputs an `AnatomyOverlay` plus exact volume (`cm³`),
//! HU statistics, and 3D bounding dimensions (`mm × mm × mm`).

use std::collections::VecDeque;

use crate::imaging::totalseg::{palette_color, AnatomyOverlay, AnatomyStructure};
use crate::volume::Volume3D;

#[derive(Debug, Clone)]
pub struct GrowSeedsResult {
    pub overlay: AnatomyOverlay,
    pub volume_cm3: f64,
    pub mean_hu: f64,
    pub min_hu: f32,
    pub max_hu: f32,
    pub bbox_mm: [f64; 3],
}

/// Grows a 3D connected lesion mask from `seed = [x, y, z]` within `±hu_tolerance`
/// of the local 3×3 seed median intensity and within `max_radius_mm` of the seed.
pub fn grow_3d_lesion_from_seed(
    vol: &Volume3D,
    series_key: (usize, usize),
    seed: [usize; 3],
    hu_tolerance: f32,
    max_radius_mm: f64,
    label_name: &str,
) -> Option<GrowSeedsResult> {
    let [sx, sy, sz] = seed;
    if sx >= vol.width || sy >= vol.height || sz >= vol.depth {
        return None;
    }
    let w = vol.width;
    let h = vol.height;
    let d = vol.depth;
    let total = w * h * d;
    if total == 0 {
        return None;
    }

    // Robust local seed HU from 3x3 in-plane neighborhood median so single-voxel noise doesn't skew threshold.
    let mut nbrs = Vec::with_capacity(9);
    for dy in -1isize..=1 {
        let ny = sy as isize + dy;
        if ny < 0 || ny >= h as isize {
            continue;
        }
        for dx in -1isize..=1 {
            let nx = sx as isize + dx;
            if nx < 0 || nx >= w as isize {
                continue;
            }
            nbrs.push(vol.voxel_at((sz * h + ny as usize) * w + nx as usize));
        }
    }
    nbrs.sort_by(|a, b| a.total_cmp(b));
    let seed_hu = nbrs[nbrs.len() / 2];
    let tol = hu_tolerance.max(1.0);
    let lo_hu = seed_hu - tol;
    let hi_hu = seed_hu + tol;
    let max_r2 = max_radius_mm.max(2.0) * max_radius_mm.max(2.0);
    let [sp_x, sp_y, sp_z] = vol.spacing;

    let mut labels = vec![0u16; total];
    let mut queue = VecDeque::new();
    let start_idx = (sz * h + sy) * w + sx;
    labels[start_idx] = 1;
    queue.push_back((sx, sy, sz));

    const MAX_VOXELS: usize = 2_000_000;
    let mut count = 0usize;
    let mut sum_hu = 0.0f64;
    let mut min_hu = f32::INFINITY;
    let mut max_hu = f32::NEG_INFINITY;
    let mut min_xyz = [sx, sy, sz];
    let mut max_xyz = [sx, sy, sz];

    while let Some((x, y, z)) = queue.pop_front() {
        let idx = (z * h + y) * w + x;
        let v = vol.voxel_at(idx);
        count += 1;
        sum_hu += v as f64;
        min_hu = min_hu.min(v);
        max_hu = max_hu.max(v);
        min_xyz[0] = min_xyz[0].min(x);
        min_xyz[1] = min_xyz[1].min(y);
        min_xyz[2] = min_xyz[2].min(z);
        max_xyz[0] = max_xyz[0].max(x);
        max_xyz[1] = max_xyz[1].max(y);
        max_xyz[2] = max_xyz[2].max(z);
        if count >= MAX_VOXELS {
            break;
        }

        let neighbors: [(isize, isize, isize); 6] = [
            (x as isize - 1, y as isize, z as isize),
            (x as isize + 1, y as isize, z as isize),
            (x as isize, y as isize - 1, z as isize),
            (x as isize, y as isize + 1, z as isize),
            (x as isize, y as isize, z as isize - 1),
            (x as isize, y as isize, z as isize + 1),
        ];
        for (nx, ny, nz) in neighbors {
            if nx < 0 || ny < 0 || nz < 0 {
                continue;
            }
            let (ux, uy, uz) = (nx as usize, ny as usize, nz as usize);
            if ux >= w || uy >= h || uz >= d {
                continue;
            }
            let nidx = (uz * h + uy) * w + ux;
            if labels[nidx] != 0 {
                continue;
            }
            let dx_mm = (ux as f64 - sx as f64) * sp_x;
            let dy_mm = (uy as f64 - sy as f64) * sp_y;
            let dz_mm = (uz as f64 - sz as f64) * sp_z;
            if dx_mm * dx_mm + dy_mm * dy_mm + dz_mm * dz_mm > max_r2 {
                continue;
            }
            let nv = vol.voxel_at(nidx);
            if nv >= lo_hu && nv <= hi_hu {
                labels[nidx] = 1;
                queue.push_back((ux, uy, uz));
            }
        }
    }

    if count == 0 {
        return None;
    }
    let voxel_cm3 = (sp_x * sp_y * sp_z) / 1000.0;
    let volume_cm3 = count as f64 * voxel_cm3;
    let bbox_mm = [
        (max_xyz[0] - min_xyz[0] + 1) as f64 * sp_x,
        (max_xyz[1] - min_xyz[1] + 1) as f64 * sp_y,
        (max_xyz[2] - min_xyz[2] + 1) as f64 * sp_z,
    ];
    let name = if label_name.trim().is_empty() {
        "Lesion".to_string()
    } else {
        label_name.trim().to_string()
    };
    let ijk_to_lps = [
        [
            vol.row_dir[0] * sp_x,
            vol.col_dir[0] * sp_y,
            vol.slice_dir[0] * sp_z,
            vol.origin_lps[0],
        ],
        [
            vol.row_dir[1] * sp_x,
            vol.col_dir[1] * sp_y,
            vol.slice_dir[1] * sp_z,
            vol.origin_lps[1],
        ],
        [
            vol.row_dir[2] * sp_x,
            vol.col_dir[2] * sp_y,
            vol.slice_dir[2] * sp_z,
            vol.origin_lps[2],
        ],
    ];
    let overlay = AnatomyOverlay {
        series_key,
        width: w,
        height: h,
        depth: d,
        lps_to_ijk: crate::imaging::totalseg::invert_3x4_affine(ijk_to_lps),
        labels,
        structures: vec![AnatomyStructure {
            id: 1,
            name,
            color: palette_color(1),
            visible: true,
            volume_cm3,
        }],
    };
    Some(GrowSeedsResult {
        overlay,
        volume_cm3,
        mean_hu: sum_hu / count as f64,
        min_hu,
        max_hu,
        bbox_mm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grow_3d_lesion_measures_synthetic_sphere_volume_accurately() {
        let n = 24usize;
        let mut voxels = vec![40i16; n * n * n];
        // Synthetic lesion: sphere radius 5 mm (spacing 1 mm) with HU ~ 180 -> expected vol ~ 523 mm³ = 0.523 cm³
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    let dx = x as f64 - 12.0;
                    let dy = y as f64 - 12.0;
                    let dz = z as f64 - 12.0;
                    if dx * dx + dy * dy + dz * dz <= 25.0 {
                        voxels[(z * n + y) * n + x] = 180;
                    }
                }
            }
        }
        let vol = Volume3D {
            gpu_id: 2,
            width: n,
            height: n,
            depth: n,
            voxels,
            voxel_scale: 1.0,
            voxel_offset: 0.0,
            origin_lps: [0.0, 0.0, 0.0],
            row_dir: [1.0, 0.0, 0.0],
            col_dir: [0.0, 1.0, 0.0],
            slice_dir: [0.0, 0.0, 1.0],
            spacing: [1.0, 1.0, 1.0],
            center_lps: [11.5, 11.5, 11.5],
            foreground_centroid_lps: [11.5, 11.5, 11.5],
            native_orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            stored_window: None,
            full_window: crate::imaging::Window::new(0.0, 500.0),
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
        let res = grow_3d_lesion_from_seed(&vol, (0, 0), [12, 12, 12], 35.0, 30.0, "Tumor").unwrap();
        assert!((res.volume_cm3 - 0.515).abs() < 0.05, "got {:.3} cm³", res.volume_cm3);
        assert!((res.mean_hu - 180.0).abs() < 1.0);
        assert_eq!(res.overlay.structures[0].name, "Tumor");
    }
}
