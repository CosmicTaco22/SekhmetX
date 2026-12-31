//! Undoable planar CT bone removal (`IsiXSegmentation` — `CTBoneRemoval.swift`, `ViewerBoneRemoval.swift`).
//!
//! Ported from IsiX 6.1.5 under LGPL-3.0-or-later:
//! - Connected threshold window: `250 ..= 2000 HU` (`center = 1125`, `interval = 1750`).
//! - Planar-only margin per occupied slice: disc dilation (`radius = 10`, side 21) followed by
//!   disc erosion (`radius = 6`, side 13) on a padded plane — never leaking across adjacent slices
//!   and never wrapping across rows.
//! - Compact run-length undo slices: stores only the replaced pixel runs and their original HU
//!   values (never a copy of the whole CT), and verifies exact pixel equality before any undo/redo.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::ops::Range;

use rayon::prelude::*;

use crate::roi::brush::{dilate_planar8, erode_planar8};
use crate::volume::Volume3D;

/// Constants and planar margin rules for CT bone removal (`CTBoneRemoval.swift`).
pub struct CtBoneRemoval;

impl CtBoneRemoval {
    pub const CENTER: f32 = 1125.0;
    pub const INTERVAL: f32 = 1750.0;
    pub const LOWER_HU: f32 = Self::CENTER - Self::INTERVAL * 0.5; // 250.0
    pub const UPPER_HU: f32 = Self::CENTER + Self::INTERVAL * 0.5; // 2000.0
    pub const DILATION: usize = 10;
    pub const EROSION: usize = 6;
    pub const AIR: f32 = -1000.0;

    /// True when `hu` lies inside the bone removal threshold (`250 ..= 2000 HU`).
    pub fn in_threshold(hu: f32) -> bool {
        hu.is_finite() && (Self::LOWER_HU..=Self::UPPER_HU).contains(&hu)
    }

    /// Computes a single slice's planar-margin bone removal runs from a connected binary plane
    /// (`0` or `255`). Empty planes return `Ok(None)` so they consume zero undo memory.
    pub fn slice(
        index: usize,
        width: usize,
        height: usize,
        pixels: &[f32],
        connected: &[u8],
    ) -> Result<Option<BoneRemovalSlice>, BoneRemovalError> {
        let count = width.checked_mul(height).ok_or(BoneRemovalError::InvalidPlane)?;
        if width == 0
            || height == 0
            || width > 65535
            || height > 65535
            || pixels.len() != count
            || connected.len() != count
        {
            return Err(BoneRemovalError::InvalidPlane);
        }
        if !connected.contains(&255) {
            return Ok(None);
        }

        // Pad the plane by `DILATION` on every side so edge seeds can dilate outward before
        // erosion without ever wrapping around row ends.
        let pad = Self::DILATION;
        let stride = width + 2 * pad;
        let rows = height + 2 * pad;
        let mut padded = vec![0u8; stride * rows];
        for y in 0..height {
            let dst = (y + pad) * stride + pad;
            let src = y * width;
            padded[dst..dst + width].copy_from_slice(&connected[src..src + width]);
        }
        let dilated = dilate_planar8(&padded, stride, rows, Self::DILATION);
        let closed = erode_planar8(&dilated, stride, rows, Self::EROSION);

        let mut runs = Vec::new();
        let mut original = Vec::new();
        for y in 0..height {
            let row_start = (y + pad) * stride + pad;
            let row = &closed[row_start..row_start + width];
            let mut x = 0usize;
            while x < width {
                if row[x] == 0 {
                    x += 1;
                    continue;
                }
                let left = x;
                while x < width && row[x] != 0 {
                    x += 1;
                }
                let run = (y * width + left)..(y * width + x);
                original.extend_from_slice(&pixels[run.clone()]);
                runs.push(run);
            }
        }
        if runs.is_empty() {
            Ok(None)
        } else {
            Ok(Some(BoneRemovalSlice {
                index,
                count,
                runs,
                original,
                fill_value: Self::AIR,
            }))
        }
    }

    /// Runs 6-connected 3D threshold growth (`250..=2000 HU`) on `volume` starting from `seed`
    /// `[x, y, z]`, then builds the planar-margin `BoneRemovalSlice`s in parallel across slices.
    pub fn grow_volume(
        volume: &Volume3D,
        seed: [usize; 3],
    ) -> Result<Vec<BoneRemovalSlice>, BoneRemovalError> {
        let (w, h, d) = (volume.width, volume.height, volume.depth);
        if w == 0 || h == 0 || d == 0 || seed[0] >= w || seed[1] >= h || seed[2] >= d {
            return Err(BoneRemovalError::InvalidPlane);
        }
        let plane = w * h;
        let seed_idx = seed[2] * plane + seed[1] * w + seed[0];
        let seed_hu = volume.voxel_at(seed_idx);
        if !Self::in_threshold(seed_hu) {
            return Err(BoneRemovalError::SeedNotBone);
        }

        let mut connected = vec![0u8; plane * d];
        let mut queue = VecDeque::new();
        connected[seed_idx] = 255;
        queue.push_back((seed[0], seed[1], seed[2]));

        while let Some((x, y, z)) = queue.pop_front() {
            let neighbors = [
                (x.wrapping_sub(1), y, z, x > 0),
                (x + 1, y, z, x + 1 < w),
                (x, y.wrapping_sub(1), z, y > 0),
                (x, y + 1, z, y + 1 < h),
                (x, y, z.wrapping_sub(1), z > 0),
                (x, y, z + 1, z + 1 < d),
            ];
            for (nx, ny, nz, ok) in neighbors {
                if !ok {
                    continue;
                }
                let nidx = nz * plane + ny * w + nx;
                if connected[nidx] != 0 {
                    continue;
                }
                if Self::in_threshold(volume.voxel_at(nidx)) {
                    connected[nidx] = 255;
                    queue.push_back((nx, ny, nz));
                }
            }
        }

        let results: Result<Vec<Option<BoneRemovalSlice>>, BoneRemovalError> = (0..d)
            .into_par_iter()
            .map(|z| {
                let c_slice = &connected[z * plane..(z + 1) * plane];
                if !c_slice.contains(&255) {
                    return Ok(None);
                }
                let mut f_slice = Vec::with_capacity(plane);
                let base = z * plane;
                for i in 0..plane {
                    f_slice.push(volume.voxel_at(base + i));
                }
                Self::slice(z, w, h, &f_slice, c_slice)
            })
            .collect();

        Ok(results?.into_iter().flatten().collect())
    }

    /// Single-slice 4-connected 2D bone removal fallback (when a CT series has not built a 3D volume).
    pub fn grow_single_slice(
        slice_index: usize,
        width: usize,
        height: usize,
        pixels: &[f32],
        seed: [usize; 2],
    ) -> Result<Option<BoneRemovalSlice>, BoneRemovalError> {
        let count = width.checked_mul(height).ok_or(BoneRemovalError::InvalidPlane)?;
        if width == 0
            || height == 0
            || pixels.len() != count
            || seed[0] >= width
            || seed[1] >= height
        {
            return Err(BoneRemovalError::InvalidPlane);
        }
        let seed_idx = seed[1] * width + seed[0];
        if !Self::in_threshold(pixels[seed_idx]) {
            return Err(BoneRemovalError::SeedNotBone);
        }
        let mut connected = vec![0u8; count];
        let mut queue = VecDeque::new();
        connected[seed_idx] = 255;
        queue.push_back((seed[0], seed[1]));
        while let Some((x, y)) = queue.pop_front() {
            let neighbors = [
                (x.wrapping_sub(1), y, x > 0),
                (x + 1, y, x + 1 < width),
                (x, y.wrapping_sub(1), y > 0),
                (x, y + 1, y + 1 < height),
            ];
            for (nx, ny, ok) in neighbors {
                if !ok {
                    continue;
                }
                let nidx = ny * width + nx;
                if connected[nidx] != 0 {
                    continue;
                }
                if Self::in_threshold(pixels[nidx]) {
                    connected[nidx] = 255;
                    queue.push_back((nx, ny));
                }
            }
        }
        Self::slice(slice_index, width, height, pixels, &connected)
    }
}

/// Failure modes for planar CT bone removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoneRemovalError {
    InvalidPlane,
    SeedNotBone,
}

/// Compact run-length pixel patch for one slice (`CTBoneRemoval.Slice` and Angio Mode).
#[derive(Clone, Debug)]
pub struct BoneRemovalSlice {
    pub index: usize,
    count: usize,
    runs: Vec<Range<usize>>,
    original: Vec<f32>,
    fill_value: f32,
}

impl BoneRemovalSlice {
    /// Packs a binary slice mask (`mask[i] != 0` = remove) into a compact run-length undoable slice
    /// replacing masked pixels with `fill_value` (e.g. `-1000.0` HU on CT or `0.0` on MR).
    pub fn from_mask(
        index: usize,
        width: usize,
        height: usize,
        pixels: &[f32],
        mask: &[u8],
        fill_value: f32,
    ) -> Option<Self> {
        let count = width.checked_mul(height)?;
        if count == 0 || pixels.len() != count || mask.len() != count {
            return None;
        }
        let mut runs = Vec::new();
        let mut original = Vec::new();
        for y in 0..height {
            let row_off = y * width;
            let row = &mask[row_off..row_off + width];
            let mut x = 0usize;
            while x < width {
                if row[x] == 0 {
                    x += 1;
                    continue;
                }
                let left = x;
                while x < width && row[x] != 0 {
                    x += 1;
                }
                let run = (row_off + left)..(row_off + x);
                original.extend_from_slice(&pixels[run.clone()]);
                runs.push(run);
            }
        }
        if runs.is_empty() {
            None
        } else {
            Some(Self {
                index,
                count,
                runs,
                original,
                fill_value,
            })
        }
    }

    /// Total number of voxels replaced on this slice.
    pub fn pixel_count(&self) -> usize {
        self.original.len()
    }

    /// Validates that `pixels` currently match the expected state (`removed == true`: every
    /// replaced pixel is `fill_value`; `removed == false`: bit-exact match with `original`).
    pub fn matches(&self, pixels: &[f32], removed: bool) -> bool {
        if pixels.len() != self.count {
            return false;
        }
        let mut offset = 0usize;
        for run in &self.runs {
            let len = run.len();
            if removed {
                if !pixels[run.clone()].iter().all(|&v| v == self.fill_value) {
                    return false;
                }
            } else {
                let a = &pixels[run.clone()];
                let b = &self.original[offset..offset + len];
                if !a
                    .iter()
                    .zip(b.iter())
                    .all(|(x, y)| x.to_bits() == y.to_bits())
                {
                    return false;
                }
            }
            offset += len;
        }
        true
    }

    /// Applies (`removing == true`) or restores (`removing == false`) this slice's runs in-place.
    pub fn write(&self, pixels: &mut [f32], removing: bool) {
        if pixels.len() != self.count {
            return;
        }
        let mut offset = 0usize;
        for run in &self.runs {
            let len = run.len();
            if removing {
                pixels[run.clone()].fill(self.fill_value);
            } else {
                pixels[run.clone()].copy_from_slice(&self.original[offset..offset + len]);
            }
            offset += len;
        }
    }

    /// Applies (`removing == true`) or restores (`removing == false`) this slice inside a `Volume3D`.
    pub fn write_to_volume(&self, volume: &mut Volume3D, removing: bool) {
        if self.index >= volume.depth || volume.width * volume.height != self.count {
            return;
        }
        let base = self.index * self.count;
        let inv_scale = if volume.voxel_scale.abs() > 1e-12 {
            1.0 / volume.voxel_scale
        } else {
            1.0
        };
        let quantize = |hu: f32| -> i16 {
            ((hu - volume.voxel_offset) * inv_scale)
                .round()
                .clamp(i16::MIN as f32, i16::MAX as f32) as i16
        };
        let fill_q = quantize(self.fill_value);
        let mut offset = 0usize;
        for run in &self.runs {
            let len = run.len();
            if removing {
                volume.voxels[base + run.start..base + run.end].fill(fill_q);
            } else {
                for (i, &hu) in self.original[offset..offset + len].iter().enumerate() {
                    volume.voxels[base + run.start + i] = quantize(hu);
                }
            }
            offset += len;
        }
    }
}

/// Complete undoable bone removal edit across one series.
#[derive(Clone, Debug)]
pub struct BoneRemovalEdit {
    pub study_uid: String,
    pub series_uid: String,
    pub slices: Vec<BoneRemovalSlice>,
}

impl BoneRemovalEdit {
    pub fn total_voxels(&self) -> usize {
        self.slices.iter().map(BoneRemovalSlice::pixel_count).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 53;
    const H: usize = 37;

    #[test]
    fn margin_is_local_and_undo_is_exact() {
        let center = (H / 2) * W + W / 2;
        let mut original: Vec<f32> = (0..(H * W)).map(|i| (i % 80) as f32 + 0.125).collect();
        original[center] = 1100.0;
        original[center + 15] = 1100.0;
        let mut mask = vec![0u8; original.len()];
        mask[center] = 255;

        let plane = CtBoneRemoval::slice(4, W, H, &original, &mask)
            .unwrap()
            .expect("non-empty plane");
        assert_eq!(plane.index, 4);

        let mut pixels = original.clone();
        assert!(plane.matches(&pixels, false));
        plane.write(&mut pixels, true);
        assert_eq!(pixels[center], -1000.0);
        assert_eq!(pixels[center + 3], -1000.0);
        assert_eq!(pixels[center + 5], original[center + 5]);
        assert_eq!(pixels[center + 15], original[center + 15]);
        assert!(plane.matches(&pixels, true));

        // Stale-edit guard rejects mismatched buffers.
        pixels[center] = 300.0;
        assert!(!plane.matches(&pixels, true));
        pixels[center] = -1000.0;

        // Undo restores exact bit-identical original Hounsfield values.
        plane.write(&mut pixels, false);
        assert_eq!(pixels, original);
        pixels[center] = 900.0;
        assert!(!plane.matches(&pixels, false));
    }

    #[test]
    fn seed_at_edge_never_wraps_around_rows() {
        let mut pixels = vec![15.0f32; W * H];
        let mut mask = vec![0u8; pixels.len()];
        mask[0] = 255;
        let last = mask.len() - 1;
        mask[last] = 255;
        let plane = CtBoneRemoval::slice(0, W, H, &pixels, &mask)
            .unwrap()
            .expect("non-empty plane");
        plane.write(&mut pixels, true);
        assert_eq!(pixels[0], -1000.0);
        assert_eq!(pixels[last], -1000.0);
        assert_eq!(pixels[W - 1], 15.0);
        assert_eq!(pixels[W * (H - 1)], 15.0);
    }

    #[test]
    fn no_edit_on_empty_or_invalid_plane() {
        let pixels = vec![300.0f32; W * H];
        assert!(
            CtBoneRemoval::slice(0, W, H, &pixels, &vec![0u8; pixels.len()])
                .unwrap()
                .is_none()
        );
        assert_eq!(
            CtBoneRemoval::slice(0, W, H, &pixels, &[255]).unwrap_err(),
            BoneRemovalError::InvalidPlane
        );
        assert_eq!(CtBoneRemoval::LOWER_HU, 250.0);
        assert_eq!(CtBoneRemoval::UPPER_HU, 2000.0);
    }

    #[test]
    fn single_slice_connected_threshold_grows_bone_island_only() {
        let mut pixels = vec![40.0f32; W * H];
        // Island 1 around (10, 10)
        pixels[10 * W + 10] = 800.0;
        pixels[10 * W + 11] = 600.0;
        // Disconnected island 2 at (40, 30)
        pixels[30 * W + 40] = 900.0;

        let slice = CtBoneRemoval::grow_single_slice(2, W, H, &pixels, [10, 10])
            .unwrap()
            .expect("bone found");
        let mut edited = pixels.clone();
        slice.write(&mut edited, true);
        assert_eq!(edited[10 * W + 10], -1000.0);
        assert_eq!(edited[10 * W + 11], -1000.0);
        assert_eq!(edited[30 * W + 40], 900.0);

        // Clicking soft tissue returns SeedNotBone.
        assert_eq!(
            CtBoneRemoval::grow_single_slice(2, W, H, &pixels, [0, 0]).unwrap_err(),
            BoneRemovalError::SeedNotBone
        );
    }
}
