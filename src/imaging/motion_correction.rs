// SPDX-License-Identifier: LGPL-3.0-or-later
//! Rigid 2D in-plane motion correction for dynamic, cine, and multi-phase stacks (`0.9.50`).
//!
//! Aligns each moving frame to a chosen reference frame by maximizing zero-mean
//! normalized cross-correlation (ZNCC) over rigid `(dx, dy, angle_deg)` via a
//! coarse-to-fine search, then resamples with bilinear interpolation.

/// Estimated 2D rigid alignment mapping a moving frame back onto the reference frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rigid2DTransform {
    /// Horizontal shift in pixels (`+dx` moves content right to match reference).
    pub dx: f32,
    /// Vertical shift in pixels (`+dy` moves content down to match reference).
    pub dy: f32,
    /// In-plane counter-clockwise rotation in degrees around the image centre.
    pub angle_deg: f32,
    /// Zero-mean normalized cross-correlation (`-1.0..=1.0`) achieved at this transform.
    pub ncc: f32,
}

impl Default for Rigid2DTransform {
    fn default() -> Self {
        Self {
            dx: 0.0,
            dy: 0.0,
            angle_deg: 0.0,
            ncc: 1.0,
        }
    }
}

#[inline]
fn sample_bilinear(img: &[f32], w: usize, h: usize, x: f32, y: f32) -> Option<f32> {
    if x < 0.0 || y < 0.0 || x > (w - 1) as f32 || y > (h - 1) as f32 {
        return None;
    }
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let v00 = img[y0 * w + x0];
    let v10 = img[y0 * w + x1];
    let v01 = img[y1 * w + x0];
    let v11 = img[y1 * w + x1];
    let top = v00 + (v10 - v00) * fx;
    let bot = v01 + (v11 - v01) * fx;
    Some(top + (bot - top) * fy)
}

fn zncc_at(
    reference: &[f32],
    moving: &[f32],
    dims: (usize, usize),
    step: usize,
    dx: f32,
    dy: f32,
    angle_deg: f32,
) -> f32 {
    let (w, h) = dims;
    let cx = (w - 1) as f32 * 0.5;
    let cy = (h - 1) as f32 * 0.5;
    let rad = angle_deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let margin_x = (w / 10).max(2);
    let margin_y = (h / 10).max(2);

    let mut n = 0.0f64;
    let mut sum_r = 0.0f64;
    let mut sum_m = 0.0f64;
    let mut sum_rr = 0.0f64;
    let mut sum_mm = 0.0f64;
    let mut sum_rm = 0.0f64;

    let mut y = margin_y;
    while y + margin_y < h {
        let mut x = margin_x;
        while x + margin_x < w {
            let rx = x as f32 - cx - dx;
            let ry = y as f32 - cy - dy;
            let sx = cx + rx * cos_a + ry * sin_a;
            let sy = cy - rx * sin_a + ry * cos_a;
            if let Some(mv) = sample_bilinear(moving, w, h, sx, sy) {
                let rv = reference[y * w + x] as f64;
                let mv = mv as f64;
                sum_r += rv;
                sum_m += mv;
                sum_rr += rv * rv;
                sum_mm += mv * mv;
                sum_rm += rv * mv;
                n += 1.0;
            }
            x += step;
        }
        y += step;
    }
    if n < 16.0 {
        return -1.0;
    }
    let var_r = sum_rr - (sum_r * sum_r) / n;
    let var_m = sum_mm - (sum_m * sum_m) / n;
    let denom = (var_r * var_m).sqrt();
    if denom < 1e-9 {
        return -1.0;
    }
    ((sum_rm - (sum_r * sum_m) / n) / denom) as f32
}

/// Registers `moving` to `reference` (both `width × height` grayscale buffers) over
/// `[-max_shift_px..=max_shift_px]` and `[-max_angle_deg..=max_angle_deg]`.
pub fn register_frame_2d(
    reference: &[f32],
    moving: &[f32],
    width: usize,
    height: usize,
    max_shift_px: i32,
    max_angle_deg: f32,
) -> Rigid2DTransform {
    if width < 8
        || height < 8
        || reference.len() != width * height
        || moving.len() != width * height
    {
        return Rigid2DTransform::default();
    }
    let dims = (width, height);
    let coarse_step = (width.max(height) / 64).max(1);
    let fine_step = (width.max(height) / 128).max(1);
    let max_s = max_shift_px.clamp(1, (width.min(height) / 4) as i32);
    let max_a = max_angle_deg.clamp(0.0, 20.0);

    // Stage 1: coarse grid search (2 px translation, 2 deg rotation).
    let mut best = Rigid2DTransform {
        dx: 0.0,
        dy: 0.0,
        angle_deg: 0.0,
        ncc: zncc_at(reference, moving, dims, coarse_step, 0.0, 0.0, 0.0),
    };
    let a_steps = (max_a / 2.0).round() as i32;
    for ia in -a_steps..=a_steps {
        let ang = ia as f32 * 2.0;
        let mut dy = -max_s;
        while dy <= max_s {
            let mut dx = -max_s;
            while dx <= max_s {
                let score = zncc_at(
                    reference,
                    moving,
                    dims,
                    coarse_step,
                    dx as f32,
                    dy as f32,
                    ang,
                );
                if score > best.ncc {
                    best = Rigid2DTransform {
                        dx: dx as f32,
                        dy: dy as f32,
                        angle_deg: ang,
                        ncc: score,
                    };
                }
                dx += 2;
            }
            dy += 2;
        }
    }

    // Stage 2: 1 px / 0.5 deg refinement around coarse optimum.
    let c_dx = best.dx;
    let c_dy = best.dy;
    let c_ang = best.angle_deg;
    best.ncc = zncc_at(reference, moving, dims, fine_step, c_dx, c_dy, c_ang);
    for ia in -3..=3 {
        let ang = (c_ang + ia as f32 * 0.5).clamp(-max_a, max_a);
        for idy in -2..=2 {
            let dy = (c_dy + idy as f32).clamp(-(max_s as f32), max_s as f32);
            for idx in -2..=2 {
                let dx = (c_dx + idx as f32).clamp(-(max_s as f32), max_s as f32);
                let score = zncc_at(reference, moving, dims, fine_step, dx, dy, ang);
                if score > best.ncc {
                    best = Rigid2DTransform {
                        dx,
                        dy,
                        angle_deg: ang,
                        ncc: score,
                    };
                }
            }
        }
    }

    // Stage 3: 0.5 px subpixel refinement.
    let f_dx = best.dx;
    let f_dy = best.dy;
    let f_ang = best.angle_deg;
    for idy in -1..=1 {
        let dy = f_dy + idy as f32 * 0.5;
        for idx in -1..=1 {
            let dx = f_dx + idx as f32 * 0.5;
            let score = zncc_at(reference, moving, dims, fine_step, dx, dy, f_ang);
            if score > best.ncc {
                best = Rigid2DTransform {
                    dx,
                    dy,
                    angle_deg: f_ang,
                    ncc: score,
                };
            }
        }
    }
    best
}

/// Resamples a grayscale `width × height` image by `transform` using bilinear interpolation.
pub fn resample_gray_rigid_2d(
    src: &[f32],
    width: usize,
    height: usize,
    transform: Rigid2DTransform,
) -> Vec<f32> {
    if src.len() != width * height || width == 0 || height == 0 {
        return src.to_vec();
    }
    let cx = (width - 1) as f32 * 0.5;
    let cy = (height - 1) as f32 * 0.5;
    let rad = transform.angle_deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let fill = src.first().copied().unwrap_or(0.0);
    let mut out = vec![fill; width * height];
    for y in 0..height {
        let ry = y as f32 - cy - transform.dy;
        for x in 0..width {
            let rx = x as f32 - cx - transform.dx;
            let sx = cx + rx * cos_a + ry * sin_a;
            let sy = cy - rx * sin_a + ry * cos_a;
            if let Some(v) = sample_bilinear(src, width, height, sx, sy) {
                out[y * width + x] = v;
            }
        }
    }
    out
}

/// Resamples an RGBA8 `width × height` image by `transform` using bilinear interpolation.
pub fn resample_rgba_rigid_2d(
    src: &[u8],
    width: usize,
    height: usize,
    transform: Rigid2DTransform,
) -> Vec<u8> {
    if src.len() != width * height * 4 || width == 0 || height == 0 {
        return src.to_vec();
    }
    let mut channels: [Vec<f32>; 4] = std::array::from_fn(|c| {
        src.as_chunks::<4>()
            .0
            .iter()
            .map(|px| px[c] as f32)
            .collect()
    });
    for ch in &mut channels {
        *ch = resample_gray_rigid_2d(ch, width, height, transform);
    }
    let mut out = Vec::with_capacity(src.len());
    for i in 0..(width * height) {
        for ch in &channels {
            out.push(ch[i].round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_phantom(w: usize, h: usize) -> Vec<f32> {
        let mut img = vec![-1000.0f32; w * h];
        let cx = w as f32 * 0.5;
        let cy = h as f32 * 0.5;
        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                // Outer torso ellipse
                if (dx / 30.0).powi(2) + (dy / 24.0).powi(2) <= 1.0 {
                    img[y * w + x] = 40.0;
                }
                // Spine landmark
                if (dx - 0.0).powi(2) + (dy - 12.0).powi(2) <= 25.0 {
                    img[y * w + x] = 450.0;
                }
                // Asymmetric bright vessel / nodule
                if (dx + 12.0).powi(2) + (dy + 5.0).powi(2) <= 36.0 {
                    img[y * w + x] = 280.0;
                }
                // Dark air-filled stomach bubble
                if (dx - 11.0).powi(2) + (dy + 6.0).powi(2) <= 30.0 {
                    img[y * w + x] = -600.0;
                }
            }
        }
        img
    }

    #[test]
    fn rigid_2d_motion_correction_recovers_shift_and_rotation() {
        let (w, h) = (96, 96);
        let reference = synthetic_phantom(w, h);
        // Simulate patient motion: moving image shifted by (-6, +4) and rotated -4 deg.
        let moving = resample_gray_rigid_2d(
            &reference,
            w,
            h,
            Rigid2DTransform {
                dx: -6.0,
                dy: 4.0,
                angle_deg: -4.0,
                ncc: 1.0,
            },
        );
        let est = register_frame_2d(&reference, &moving, w, h, 10, 6.0);
        assert!((est.dx - 6.0).abs() <= 1.0, "dx={}", est.dx);
        assert!((est.dy - (-4.0)).abs() <= 1.0, "dy={}", est.dy);
        assert!((est.angle_deg - 4.0).abs() <= 1.0, "ang={}", est.angle_deg);
        assert!(est.ncc > 0.96, "ncc={}", est.ncc);

        let aligned = resample_gray_rigid_2d(&moving, w, h, est);
        let post_ncc = zncc_at(&reference, &aligned, (w, h), 1, 0.0, 0.0, 0.0);
        assert!(post_ncc > 0.96, "post_ncc={post_ncc}");
    }
}
