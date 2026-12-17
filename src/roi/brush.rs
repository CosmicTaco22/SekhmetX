//! Painted mask (brush) ROIs, morphology filters, contour conversion, repulsor editing,
//! mask volume & 3D diameters, and label-to-brush extraction (`IsiXROI` + `IsiXSegmentation`).
//!
//! Ported from IsiX 6.1.5 (`ROIBrushMask.swift`, `BrushROIOperations.swift`, `ROIRepulsor.swift`,
//! `ROIMaskVolume.swift`, `ROIFromMask.swift`, `MorphologyKernel.swift`) under LGPL-3.0-or-later.

#![allow(dead_code)]

use crate::frame::{Frame, Pixels};
use crate::roi::geometry::{RoiPlanarGeometry, RoiPoint};
use crate::roi::statistics::RoiPixelStatistics;

// ============================================================================
// MorphologyKernel (`MorphologyKernel.swift`)
// ============================================================================

/// Disc structuring elements for planar binary morphology (erode, dilate, open, close).
pub struct MorphologyKernel;

impl MorphologyKernel {
    /// Side length of the square structuring element for `radius`: `2 * radius + 1`.
    pub fn side(radius: i32) -> i32 {
        radius.wrapping_mul(2).wrapping_add(1)
    }

    /// Erosion structuring element of `side x side`: disc bytes set (`0xFF`), rest `0`.
    pub fn erosion(side: usize) -> Vec<u8> {
        let mut elem = vec![0u8; side.saturating_mul(side)];
        Self::draw_disc(&mut elem, side, 0xFF);
        elem
    }

    /// Dilation structuring element of `side x side` (vImage convention: disc `0`, rest `0xFF`).
    pub fn dilation(side: usize) -> Vec<u8> {
        let mut elem = vec![0xFFu8; side.saturating_mul(side)];
        Self::draw_disc(&mut elem, side, 0);
        elem
    }

    /// Disc offsets `(dx, dy)` relative to the kernel centre for a square of `side x side`.
    /// Matches IsiX `MorphologyKernel::drawDisc` (including the 3×3 cross rule for `side == 3`).
    pub fn disc_offsets(side: usize) -> Vec<(i32, i32)> {
        let elem = Self::erosion(side);
        let centre = (side / 2) as i32;
        let mut offsets = Vec::new();
        for y in 0..side {
            for x in 0..side {
                if elem[y * side + x] != 0 {
                    offsets.push((x as i32 - centre, y as i32 - centre));
                }
            }
        }
        offsets
    }

    /// Writes `value` over the disc of a `side x side` element using IsiX's integer distance rule.
    /// `side == 3` (radius 1) is the 4-connected cross `[1, 3, 4, 5, 7]`.
    pub fn draw_disc(element: &mut [u8], side: usize, value: u8) {
        if side == 0 || element.len() < side.saturating_mul(side) {
            return;
        }
        if side == 3 {
            for idx in [1usize, 3, 4, 5, 7] {
                element[idx] = value;
            }
            return;
        }
        let inner = side - 1;
        let squared_radius = (inner * inner) / 4;
        let centre = side / 2;
        for x in 0..centre {
            let sq_x = x * x;
            for y in 0..centre {
                if sq_x + y * y < squared_radius {
                    element[centre + x + (centre + y) * side] = value;
                    element[centre - x + (centre + y) * side] = value;
                    element[centre + x + (centre - y) * side] = value;
                    element[centre - x + (centre - y) * side] = value;
                }
            }
        }
    }
}

/// Applies planar binary dilation (`0` or `0xFF`) with a disc of `radius` pixels.
pub fn dilate_planar8(src: &[u8], width: usize, height: usize, radius: usize) -> Vec<u8> {
    if width == 0 || height == 0 || src.len() < width * height {
        return Vec::new();
    }
    if radius == 0 {
        return src[..width * height].to_vec();
    }
    let side = 2 * radius + 1;
    let offsets = MorphologyKernel::disc_offsets(side);
    let mut dst = vec![0u8; width * height];
    let w = width as i32;
    let h = height as i32;
    for y in 0..height {
        let row_off = y * width;
        for x in 0..width {
            if src[row_off + x] == 0 {
                continue;
            }
            let xi = x as i32;
            let yi = y as i32;
            for &(dx, dy) in &offsets {
                let nx = xi + dx;
                let ny = yi + dy;
                if nx >= 0 && nx < w && ny >= 0 && ny < h {
                    dst[ny as usize * width + nx as usize] = 0xFF;
                }
            }
        }
    }
    dst
}

/// Applies planar binary erosion (`0` or `0xFF`) with a disc of `radius` pixels.
/// Pixels outside the buffer are treated as `0` (padded background).
pub fn erode_planar8(src: &[u8], width: usize, height: usize, radius: usize) -> Vec<u8> {
    if width == 0 || height == 0 || src.len() < width * height {
        return Vec::new();
    }
    if radius == 0 {
        return src[..width * height].to_vec();
    }
    let side = 2 * radius + 1;
    let offsets = MorphologyKernel::disc_offsets(side);
    let mut dst = vec![0u8; width * height];
    let w = width as i32;
    let h = height as i32;
    for y in 0..height {
        let row_off = y * width;
        for x in 0..width {
            if src[row_off + x] == 0 {
                continue;
            }
            let xi = x as i32;
            let yi = y as i32;
            let mut keep = true;
            for &(dx, dy) in &offsets {
                let nx = xi + dx;
                let ny = yi + dy;
                if nx < 0 || nx >= w || ny < 0 || ny >= h || src[ny as usize * width + nx as usize] == 0
                {
                    keep = false;
                    break;
                }
            }
            if keep {
                dst[row_off + x] = 0xFF;
            }
        }
    }
    dst
}

// ============================================================================
// RoiBrushMask (`ROIBrushMask.swift`)
// ============================================================================

/// Morphology filter applied to a brush mask (`BrushROIOperations.Morphology`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushMorphology {
    Erode,
    Dilate,
    Close,
    Open,
}

impl BrushMorphology {
    /// Menu tag mapping matching IsiX (0 erode, 1 dilate, 2 close, 3 open).
    pub fn from_tag(tag: i32) -> Option<Self> {
        match tag {
            0 => Some(Self::Erode),
            1 => Some(Self::Dilate),
            2 => Some(Self::Close),
            3 => Some(Self::Open),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "erode" => Some(Self::Erode),
            "dilate" => Some(Self::Dilate),
            "close" => Some(Self::Close),
            "open" => Some(Self::Open),
            _ => None,
        }
    }
}

/// Compact painted mask of a Brush ROI: one byte per pixel (`0` or `0xFF`) over its image
/// bounding box `(up_left_x, up_left_y) ..= (down_right_x, down_right_y)`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RoiBrushMask {
    pub up_left_x: i32,
    pub up_left_y: i32,
    pub width: i32,
    pub height: i32,
    /// `width * height` bytes, row-major (`0` empty, `0xFF` painted).
    pub buffer: Vec<u8>,
}

impl RoiBrushMask {
    /// Empty margin cutoff matching IsiX `ROIBrushMask.cutoff`.
    pub const CUTOFF: i32 = 8;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_region(x: i32, y: i32, width: i32, height: i32, buffer: Vec<u8>) -> Self {
        if width <= 0 || height <= 0 || buffer.len() < (width as usize).saturating_mul(height as usize)
        {
            return Self::new();
        }
        Self {
            up_left_x: x,
            up_left_y: y,
            width,
            height,
            buffer: buffer[..(width as usize * height as usize)].to_vec(),
        }
    }

    pub fn down_right_x(&self) -> i32 {
        self.up_left_x + self.width - 1
    }

    pub fn down_right_y(&self) -> i32 {
        self.up_left_y + self.height - 1
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0 || !self.buffer.iter().any(|&b| b != 0)
    }

    pub fn pixel_count(&self) -> usize {
        self.buffer.iter().filter(|&&b| b != 0).count()
    }

    pub fn contains_pixel(&self, x: i32, y: i32) -> bool {
        if x < self.up_left_x
            || y < self.up_left_y
            || x >= self.up_left_x + self.width
            || y >= self.up_left_y + self.height
        {
            return false;
        }
        let lx = (x - self.up_left_x) as usize;
        let ly = (y - self.up_left_y) as usize;
        self.buffer
            .get(ly * self.width as usize + lx)
            .is_some_and(|&v| v != 0)
    }

    /// Translates the mask in image pixel coordinates.
    pub fn translate(&mut self, dx: i32, dy: i32) {
        self.up_left_x += dx;
        self.up_left_y += dy;
    }

    /// Paints (value `0xFF`) or erases (value `0`) a round brush stroke of radius `thickness`
    /// along the Bresenham segment from `previous` to `point`, clamped to `[0..img_w, 0..img_h]`
    /// when positive image bounds are given.
    pub fn paint(
        &mut self,
        previous: [f64; 2],
        point: [f64; 2],
        thickness: f32,
        value: u8,
        img_bounds: Option<(i32, i32)>,
    ) {
        let radius = Self::trunc_i32(thickness.max(1.0) as f64).max(1);
        let t = radius as f64;
        let min_x = previous[0].min(point[0]);
        let max_x = previous[0].max(point[0]);
        let min_y = previous[1].min(point[1]);
        let max_y = previous[1].max(point[1]);

        let mut req_left = Self::trunc_i32(min_x - t - 4.0);
        let mut req_top = Self::trunc_i32(min_y - t - 4.0);
        let mut req_right = Self::trunc_i32(max_x + t + 4.0);
        let mut req_bottom = Self::trunc_i32(max_y + t + 4.0);
        if let Some((iw, ih)) = img_bounds {
            req_left = req_left.clamp(0, (iw - 1).max(0));
            req_top = req_top.clamp(0, (ih - 1).max(0));
            req_right = req_right.clamp(0, (iw - 1).max(0));
            req_bottom = req_bottom.clamp(0, (ih - 1).max(0));
        }

        if self.width <= 0 || self.height <= 0 || self.buffer.is_empty() {
            if value == 0 {
                return;
            }
            let nw = (req_right - req_left + 1).max(1);
            let nh = (req_bottom - req_top + 1).max(1);
            self.up_left_x = req_left;
            self.up_left_y = req_top;
            self.width = nw;
            self.height = nh;
            self.buffer = vec![0u8; (nw as usize) * (nh as usize)];
        } else if value != 0 {
            let new_left = self.up_left_x.min(req_left);
            let new_top = self.up_left_y.min(req_top);
            let new_right = self.down_right_x().max(req_right);
            let new_bottom = self.down_right_y().max(req_bottom);
            if new_left != self.up_left_x
                || new_top != self.up_left_y
                || new_right != self.down_right_x()
                || new_bottom != self.down_right_y()
            {
                let nw = (new_right - new_left + 1).max(self.width) as usize;
                let nh = (new_bottom - new_top + 1).max(self.height) as usize;
                let mut next = vec![0u8; nw * nh];
                let ox = (self.up_left_x - new_left) as usize;
                let oy = (self.up_left_y - new_top) as usize;
                let ow = self.width as usize;
                let oh = self.height as usize;
                for y in 0..oh {
                    let dst_start = (y + oy) * nw + ox;
                    let src_start = y * ow;
                    next[dst_start..dst_start + ow]
                        .copy_from_slice(&self.buffer[src_start..src_start + ow]);
                }
                self.up_left_x = new_left;
                self.up_left_y = new_top;
                self.width = nw as i32;
                self.height = nh as i32;
                self.buffer = next;
            }
        }

        let side = (radius * 2) as usize;
        let mut brush = vec![0u8; side * side];
        if side > 0 {
            Self::fill_circle(&mut brush, side as i32, 0xFF);
        }
        let line = Self::line(
            (Self::trunc_i32(previous[0]), Self::trunc_i32(previous[1])),
            (Self::trunc_i32(point[0]), Self::trunc_i32(point[1])),
        );
        let w = self.width as usize;
        let left = self.up_left_x;
        let top = self.up_left_y;
        let right = self.up_left_x + self.width;
        let bottom = self.up_left_y + self.height;
        let r = radius;
        for (xx, yy) in line {
            for j in -r..r {
                let py = yy + j;
                if py < top || py >= bottom {
                    continue;
                }
                if let Some((_, ih)) = img_bounds
                    && (py < 0 || py >= ih)
                {
                    continue;
                }
                let by = (j + r) as usize;
                let row_dst = (py - top) as usize * w;
                for i in -r..r {
                    let px = xx + i;
                    if px < left || px >= right {
                        continue;
                    }
                    if let Some((iw, _)) = img_bounds
                        && (px < 0 || px >= iw)
                    {
                        continue;
                    }
                    let bx = (i + r) as usize;
                    if brush[by * side + bx] != 0 {
                        self.buffer[row_dst + (px - left) as usize] = value;
                    }
                }
            }
        }
    }

    /// Bresenham integer line from `a` to `b` (both endpoints included), matching IsiX.
    pub fn line(a: (i32, i32), b: (i32, i32)) -> Vec<(i32, i32)> {
        let (mut ax, mut ay) = a;
        let (bx, by) = b;
        let mut dx = (bx - ax).abs();
        let mut dy = (by - ay).abs();
        let x_inc = if ax > bx { -1 } else { 1 };
        let y_inc = if ay > by { -1 } else { 1 };
        let mut pts = Vec::with_capacity((dx.max(dy) + 1) as usize);
        if dx >= dy {
            let right = dy << 1;
            let up = right - (dx << 1);
            let mut decision = right - dx;
            while dx >= 0 {
                pts.push((ax, ay));
                if decision > 0 {
                    ax += x_inc;
                    ay += y_inc;
                    decision += up;
                } else {
                    ax += x_inc;
                    decision += right;
                }
                dx -= 1;
            }
        } else {
            let right = dx << 1;
            let up = right - (dy << 1);
            let mut decision = right - dy;
            while dy >= 0 {
                pts.push((ax, ay));
                if decision > 0 {
                    ax += x_inc;
                    ay += y_inc;
                    decision += up;
                } else {
                    ay += y_inc;
                    decision += right;
                }
                dy -= 1;
            }
        }
        pts
    }

    /// Sets to `value` the disc of diameter `width` centred in the square `buffer` (`ROIBrushMask.fillCircle`).
    pub fn fill_circle(buffer: &mut [u8], width: i32, value: u8) {
        if width <= 0 {
            return;
        }
        let w = width as usize;
        if buffer.len() < w * w {
            return;
        }
        let radius_sq = (w * w) / 4;
        let radius = w / 2;
        if radius == 0 {
            buffer[0] = value;
            return;
        }
        for x in 0..radius {
            let x_sq = x * x;
            for y in 0..radius {
                if x_sq + y * y >= radius_sq {
                    break;
                }
                buffer[radius + x + (radius + y) * w] = value;
                buffer[radius - x + (radius + y) * w] = value;
                buffer[radius + x + (radius - y) * w] = value;
                buffer[radius - x + (radius - y) * w] = value;
            }
        }
    }

    /// Trims empty borders when more than `CUTOFF` pixels are empty on any side, keeping a 2-pixel
    /// margin around painted pixels. Returns `(empty, replaced)`.
    pub fn reduce_if_possible(&mut self) -> (bool, bool) {
        if self.width <= 0 || self.height <= 0 || self.buffer.is_empty() {
            return (true, false);
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let mut min_x = self.width;
        let mut max_x = 0i32;
        let mut min_y = self.height;
        let mut max_y = 0i32;
        for y in 0..h {
            let row = &self.buffer[y * w..(y + 1) * w];
            for (x, &v) in row.iter().enumerate() {
                if v != 0 {
                    let xi = x as i32;
                    let yi = y as i32;
                    min_x = min_x.min(xi);
                    max_x = max_x.max(xi);
                    min_y = min_y.min(yi);
                    max_y = max_y.max(yi);
                }
            }
        }
        if min_x > max_x || min_y > max_y {
            self.width = 0;
            self.height = 0;
            self.buffer.clear();
            return (true, false);
        }
        if min_x <= Self::CUTOFF
            && max_x >= self.width - Self::CUTOFF
            && min_y <= Self::CUTOFF
            && max_y >= self.height - Self::CUTOFF
        {
            return (false, false);
        }
        let lx = (min_x - 2).max(0);
        let ty = (min_y - 2).max(0);
        let rx = (max_x + 2).min(self.width - 1);
        let by = (max_y + 2).min(self.height - 1);
        let nw = (rx - lx + 1) as usize;
        let nh = (by - ty + 1) as usize;
        let mut reduced = vec![0u8; nw * nh];
        for y in 0..nh {
            let src_start = (y + ty as usize) * w + lx as usize;
            reduced[y * nw..(y + 1) * nw].copy_from_slice(&self.buffer[src_start..src_start + nw]);
        }
        self.up_left_x += lx;
        self.up_left_y += ty;
        self.width = nw as i32;
        self.height = nh as i32;
        self.buffer = reduced;
        (false, true)
    }

    /// Expands the bounding box with `margin` empty pixels on every side.
    pub fn add_margin(&mut self, margin: i32) {
        if margin <= 0 || self.width <= 0 || self.height <= 0 {
            return;
        }
        let m = margin as usize;
        let ow = self.width as usize;
        let oh = self.height as usize;
        let nw = ow + 2 * m;
        let nh = oh + 2 * m;
        let mut next = vec![0u8; nw * nh];
        for y in 0..oh {
            let dst = (y + m) * nw + m;
            next[dst..dst + ow].copy_from_slice(&self.buffer[y * ow..(y + 1) * ow]);
        }
        self.up_left_x -= margin;
        self.up_left_y -= margin;
        self.width = nw as i32;
        self.height = nh as i32;
        self.buffer = next;
    }

    /// Union of `self` and `other`, then trims unused margins via `reduce_if_possible`.
    pub fn merge_with(&mut self, other: &Self) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = other.clone();
            return;
        }
        let left = self.up_left_x.min(other.up_left_x);
        let top = self.up_left_y.min(other.up_left_y);
        let right = self.down_right_x().max(other.down_right_x());
        let bottom = self.down_right_y().max(other.down_right_y());
        let nw = (right - left + 1) as usize;
        let nh = (bottom - top + 1) as usize;
        let mut merged = vec![0u8; nw * nh];
        for mask in [self as &Self, other] {
            let ox = (mask.up_left_x - left) as usize;
            let oy = (mask.up_left_y - top) as usize;
            let mw = mask.width as usize;
            let mh = mask.height as usize;
            for y in 0..mh {
                for x in 0..mw {
                    let v = mask.buffer[y * mw + x];
                    if v != 0 {
                        merged[(y + oy) * nw + (x + ox)] = v;
                    }
                }
            }
        }
        self.up_left_x = left;
        self.up_left_y = top;
        self.width = nw as i32;
        self.height = nh as i32;
        self.buffer = merged;
        self.reduce_if_possible();
    }

    /// Applies planar disc morphology (`Erode`, `Dilate`, `Close`, `Open`) of `radius` pixels.
    pub fn apply_morphology(&mut self, op: BrushMorphology, radius: usize) {
        if self.is_empty() || radius == 0 {
            return;
        }
        // Pad before dilation/closing so outward growth is never clipped at the mask box edge.
        if matches!(op, BrushMorphology::Dilate | BrushMorphology::Close) {
            self.add_margin(radius as i32 + 1);
        }
        let w = self.width as usize;
        let h = self.height as usize;
        self.buffer = match op {
            BrushMorphology::Erode => erode_planar8(&self.buffer, w, h, radius),
            BrushMorphology::Dilate => dilate_planar8(&self.buffer, w, h, radius),
            BrushMorphology::Close => {
                let d = dilate_planar8(&self.buffer, w, h, radius);
                erode_planar8(&d, w, h, radius)
            }
            BrushMorphology::Open => {
                let e = erode_planar8(&self.buffer, w, h, radius);
                dilate_planar8(&e, w, h, radius)
            }
        };
        self.reduce_if_possible();
    }

    /// Computes horizontal painted runs `(y_image, x_start_image, x_end_exclusive_image)` for fast
    /// rendering and serialization.
    pub fn horizontal_runs(&self) -> Vec<(i32, i32, i32)> {
        let mut runs = Vec::new();
        if self.width <= 0 || self.height <= 0 {
            return runs;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        for y in 0..h {
            let row = &self.buffer[y * w..(y + 1) * w];
            let mut x = 0usize;
            while x < w {
                if row[x] == 0 {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < w && row[x] != 0 {
                    x += 1;
                }
                runs.push((
                    self.up_left_y + y as i32,
                    self.up_left_x + start as i32,
                    self.up_left_x + x as i32,
                ));
            }
        }
        runs
    }

    /// Reconstructs a `RoiBrushMask` from compact horizontal runs `(y, x_start, x_end_exclusive)`.
    pub fn from_horizontal_runs(runs: &[(i32, i32, i32)]) -> Self {
        let mut min_x = i32::MAX;
        let mut max_x = i32::MIN;
        let mut min_y = i32::MAX;
        let mut max_y = i32::MIN;
        for &(y, x0, x1) in runs {
            if x1 <= x0 {
                continue;
            }
            min_x = min_x.min(x0);
            max_x = max_x.max(x1 - 1);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        if min_x > max_x || min_y > max_y {
            return Self::new();
        }
        let w = (max_x - min_x + 1) as usize;
        let h = (max_y - min_y + 1) as usize;
        let mut buf = vec![0u8; w * h];
        for &(y, x0, x1) in runs {
            if x1 <= x0 {
                continue;
            }
            let row = (y - min_y) as usize * w;
            let s = (x0 - min_x) as usize;
            let e = (x1 - min_x) as usize;
            buf[row + s..row + e].fill(0xFF);
        }
        Self {
            up_left_x: min_x,
            up_left_y: min_y,
            width: w as i32,
            height: h as i32,
            buffer: buf,
        }
    }

    /// Centroid in image pixel coordinates `(cx, cy)`, or `None` if empty.
    pub fn centroid(&self) -> Option<[f32; 2]> {
        if self.width <= 0 || self.height <= 0 {
            return None;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let mut sx = 0.0f64;
        let mut sy = 0.0f64;
        let mut n = 0u64;
        for y in 0..h {
            let row = &self.buffer[y * w..(y + 1) * w];
            for (x, &v) in row.iter().enumerate() {
                if v != 0 {
                    sx += (self.up_left_x + x as i32) as f64 + 0.5;
                    sy += (self.up_left_y + y as i32) as f64 + 0.5;
                    n += 1;
                }
            }
        }
        if n == 0 {
            None
        } else {
            Some([(sx / n as f64) as f32, (sy / n as f64) as f32])
        }
    }

    /// Evaluates unfiltered pixel statistics and calibrated area (`mm²`) on `frame`.
    pub fn evaluate_on_frame(&self, frame: &Frame) -> (usize, Option<f64>, Option<RoiPixelStatistics>) {
        if self.is_empty() {
            return (0, None, None);
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let fw = frame.width as i32;
        let fh = frame.height as i32;
        let mut count = 0usize;
        let mut values = Vec::new();
        for y in 0..h {
            let py = self.up_left_y + y as i32;
            if py < 0 || py >= fh {
                continue;
            }
            let row = &self.buffer[y * w..(y + 1) * w];
            for (x, &v) in row.iter().enumerate() {
                if v == 0 {
                    continue;
                }
                let px = self.up_left_x + x as i32;
                if px < 0 || px >= fw {
                    continue;
                }
                count += 1;
                if let Pixels::Gray(ref pix) = frame.pixels {
                    let idx = py as usize * frame.width as usize + px as usize;
                    if let Some(&val) = pix.get(idx) {
                        values.push(val);
                    }
                }
            }
        }
        let area_mm2 = frame.spacing.and_then(|(sy, sx)| {
            if sx.is_finite() && sy.is_finite() && sx > 0.0 && sy > 0.0 {
                Some(count as f64 * sx * sy)
            } else {
                None
            }
        });
        let stats = if values.is_empty() {
            None
        } else {
            Some(RoiPixelStatistics::compute(&values, true, false))
        };
        (count, area_mm2, stats)
    }

    /// Traces the outer boundary contour of the largest painted component in local mask coordinates
    /// (Moore-neighbor boundary tracing), suitable for `BrushRoiOperations::polygon_points`.
    pub fn trace_outer_contour(&self) -> Vec<RoiPoint> {
        if self.is_empty() {
            return Vec::new();
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let get = |x: i32, y: i32| -> bool {
            x >= 0
                && y >= 0
                && (x as usize) < w
                && (y as usize) < h
                && self.buffer[y as usize * w + x as usize] != 0
        };
        // Find top-most, left-most painted pixel.
        let mut start = None;
        'outer: for y in 0..h {
            for x in 0..w {
                if self.buffer[y * w + x] != 0 {
                    start = Some((x as i32, y as i32));
                    break 'outer;
                }
            }
        }
        let Some((sx, sy)) = start else {
            return Vec::new();
        };
        // 8-connected clockwise offsets starting from West (-1, 0).
        const DIRS: [(i32, i32); 8] = [
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
        ];
        let mut contour = vec![RoiPoint::new(sx as f64 + 0.5, sy as f64 + 0.5)];
        let mut cx = sx;
        let mut cy = sy;
        let mut back_dir = 0usize; // West is guaranteed empty since (sx, sy) is leftmost on row sy.
        let max_steps = (w * h * 4).max(16);
        for _ in 0..max_steps {
            let mut found = None;
            for step in 0..8 {
                let d = (back_dir + 1 + step) % 8;
                let nx = cx + DIRS[d].0;
                let ny = cy + DIRS[d].1;
                if get(nx, ny) {
                    found = Some((nx, ny, d));
                    break;
                }
            }
            let Some((nx, ny, dir_taken)) = found else {
                break;
            };
            if nx == sx && ny == sy && contour.len() > 2 {
                break;
            }
            contour.push(RoiPoint::new(nx as f64 + 0.5, ny as f64 + 0.5));
            // Enter next pixel from opposite of dir_taken.
            back_dir = (dir_taken + 4) % 8;
            cx = nx;
            cy = ny;
        }
        contour
    }

    fn trunc_i32(value: f64) -> i32 {
        if value.is_nan() {
            0
        } else if value >= i32::MAX as f64 {
            i32::MAX
        } else if value <= i32::MIN as f64 {
            i32::MIN
        } else {
            value.trunc() as i32
        }
    }
}

// ============================================================================
// BrushRoiOperations (`BrushROIOperations.swift`)
// ============================================================================

/// High-level brush ROI helpers: merge planning and contour-to-polygon conversion.
pub struct BrushRoiOperations;

impl BrushRoiOperations {
    /// Merge plan matching IsiX: the last brush receives all earlier brushes, which are removed;
    /// returns `None` when there is no brush.
    pub fn merge_plan(is_brush: &[bool]) -> Option<(usize, Vec<usize>)> {
        let brushes: Vec<usize> = is_brush
            .iter()
            .enumerate()
            .filter_map(|(i, &b)| b.then_some(i))
            .collect();
        let &target = brushes.last()?;
        let merged = brushes[..brushes.len() - 1].to_vec();
        Some((target, merged))
    }

    /// Evenly resamples `contour` (in local mask coordinates) into `num_points` closed polygon
    /// vertices translated by `mask_corner`, matching IsiX `BrushROIOperations.polygonPoints`.
    pub fn polygon_points(
        contour: &[RoiPoint],
        mask_corner: (i32, i32),
        num_points: usize,
    ) -> Vec<RoiPoint> {
        if contour.is_empty() || num_points == 0 {
            return Vec::new();
        }
        let dx = mask_corner.0 as f64;
        let dy = mask_corner.1 as f64;
        let moved: Vec<RoiPoint> = contour
            .iter()
            .map(|p| RoiPoint::new(p.x + dx, p.y + dy))
            .collect();
        let n = moved.len();
        let mut out = Vec::with_capacity(num_points);
        for i in 0..num_points {
            let pos = (i as f64) * (n as f64) / (num_points as f64);
            let from = (pos.floor() as usize) % n;
            let to = (from + 1) % n;
            let ratio = (pos - pos.floor()) as f32;
            out.push(RoiPlanarGeometry::point_between(moved[from], moved[to], ratio));
        }
        out
    }
}

// ============================================================================
// RoiRepulsor (`ROIRepulsor.swift`)
// ============================================================================

/// Circular repulsor tool that pushes contour vertices to its circumference while automatically
/// removing crowded neighbours and inserting midpoint vertices across stretched spans.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoiRepulsor {
    pub center: [f32; 2],
    pub radius: i32,
    pub pixel_ratio: f32,
    pub scale: f32,
}

impl RoiRepulsor {
    pub fn new(center: [f32; 2], radius: i32, pixel_ratio: f32, scale: f32) -> Self {
        Self {
            center,
            radius: radius.max(1),
            pixel_ratio: if pixel_ratio.is_finite() && pixel_ratio > 0.0 {
                pixel_ratio
            } else {
                1.0
            },
            scale: if scale.is_finite() && scale > 0.05 {
                scale
            } else {
                1.0
            },
        }
    }

    /// Pushes vertices of `points` out of the repulsor circle, resampling neighbours to maintain
    /// smooth contour spacing (ported from `ROIRepulsor.swift`). Returns `true` if modified.
    pub fn apply_to_points(&self, points: &mut Vec<[f32; 2]>, wraps: bool) -> bool {
        if points.is_empty() {
            return false;
        }
        let min_d = (10.0 / self.scale as f64) as f32;
        let max_d = (50.0 / self.scale as f64) as f32;
        let max_n = (10.0 * self.scale as f64) as f32;
        let radius = self.radius as f32;
        let min_x = self.center[0] - radius;
        let max_x = self.center[0] + radius;
        let min_y = self.center[1] - radius;
        let max_y = self.center[1] + radius;
        let ratio = self.pixel_ratio;

        let mut modified = false;
        let mut inserted = 0i32;
        let mut j = 0isize;
        while (j as usize) < points.len() {
            let mut pt = points[j as usize];
            if pt[0] >= min_x && pt[0] <= max_x && pt[1] >= min_y && pt[1] <= max_y {
                let dx = pt[0] - self.center[0];
                let dy = (pt[1] - self.center[1]) * ratio;
                let d = ((dx as f64) * (dx as f64) + (dy as f64) * (dy as f64)).sqrt() as f32;
                if d < radius {
                    let (move_x, move_y) = if d > 1e-5 {
                        (dx / d * radius - dx, (dy / d * radius - dy) / ratio)
                    } else {
                        (radius, 0.0)
                    };
                    pt[0] += move_x;
                    pt[1] += move_y;
                    points[j as usize] = pt;
                    modified = true;

                    for delta in [-1isize, 1isize] {
                        let mut k = j + delta;
                        if wraps && points.len() > 2 {
                            if k == -1 {
                                k = points.len() as isize - 1;
                            } else if k as usize == points.len() {
                                k = 0;
                            }
                        }
                        if k != j && k >= 0 && (k as usize) < points.len() {
                            let pt2 = points[k as usize];
                            let ndx = pt2[0] - pt[0];
                            let ndy = (pt2[1] - pt[1]) * ratio;
                            let nd =
                                ((ndx as f64) * (ndx as f64) + (ndy as f64) * (ndy as f64)).sqrt()
                                    as f32;
                            if nd <= min_d && nd < radius && points.len() > if wraps { 3 } else { 2 }
                            {
                                points.remove(k as usize);
                                if delta == -1 && k < j {
                                    j -= 1;
                                }
                            } else if (nd >= max_d || nd >= radius) && (inserted as f32) < max_n {
                                let mid = [(pt2[0] + pt[0]) * 0.5, (pt2[1] + pt[1]) * 0.5];
                                let insert_at = if delta == -1 { j } else { j + 1 };
                                if delta == -1 {
                                    j += 1;
                                }
                                points.insert(insert_at as usize, mid);
                                inserted += 1;
                            }
                        }
                    }
                }
            }
            j += 1;
        }
        modified
    }
}

// ============================================================================
// RoiMaskVolume & RoiMaskVolumeAgreement (`ROIMaskVolume.swift`)
// ============================================================================

/// Volume of a binary mask: voxel count × voxel volume (`ROIMaskVolume.swift`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoiMaskVolume {
    pub voxel_count: usize,
    pub voxel_volume_mm3: f64,
}

impl RoiMaskVolume {
    pub fn new(
        voxel_count: usize,
        pixel_spacing_x: f64,
        pixel_spacing_y: f64,
        slice_interval: f64,
    ) -> Option<Self> {
        let dims = [
            pixel_spacing_x.abs(),
            pixel_spacing_y.abs(),
            slice_interval.abs(),
        ];
        if !dims.iter().all(|d| d.is_finite() && *d > 0.0) {
            return None;
        }
        Some(Self {
            voxel_count,
            voxel_volume_mm3: dims[0] * dims[1] * dims[2],
        })
    }

    pub fn volume_mm3(&self) -> f64 {
        self.voxel_count as f64 * self.voxel_volume_mm3
    }

    pub fn volume_cm3(&self) -> f64 {
        self.volume_mm3() / 1000.0
    }

    /// Counts voxels strictly greater than `0.0` (NaN is outside).
    pub fn voxel_count_f32(pixels: &[f32]) -> usize {
        pixels.iter().filter(|&&v| v > 0.0).count()
    }

    /// Mean distance between consecutive slice positions, falling back to `max(|thickness|, |spacing|)`.
    pub fn slice_interval(
        positions: &[f64],
        slice_thickness: f64,
        spacing_between_slices: f64,
    ) -> Option<f64> {
        if positions.len() > 1
            && let (Some(&first), Some(&last)) = (positions.first(), positions.last())
        {
            let mean = (last - first).abs() / (positions.len() - 1) as f64;
            if mean.is_finite() && mean > 0.0 {
                return Some(mean);
            }
        }
        let fallback = [slice_thickness.abs(), spacing_between_slices.abs()]
            .into_iter()
            .filter(|v| v.is_finite())
            .fold(0.0f64, f64::max);
        (fallback > 0.0).then_some(fallback)
    }
}

/// Whole-structure 3D summary for a multi-slice painted mask (volume + 3D orthogonal diameters).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskStructureSummary {
    pub slice_count: usize,
    pub voxel_count: usize,
    pub volume_cm3: f64,
    /// Orthogonal extents `(dx_mm, dy_mm, dz_mm)` across the occupied slices.
    pub diameters_mm: [f64; 3],
}

/// Computes whole-structure volume (`cm³`) and 3D orthogonal bounding-box diameters (`mm`)
/// for a collection of `(slice_index, &RoiBrushMask)` sharing a structure name.
pub fn summarize_mask_structure(
    slices: &[(usize, &RoiBrushMask)],
    pixel_spacing_x: f64,
    pixel_spacing_y: f64,
    slice_interval: f64,
) -> Option<MaskStructureSummary> {
    if slices.is_empty()
        || !pixel_spacing_x.is_finite()
        || !pixel_spacing_y.is_finite()
        || !slice_interval.is_finite()
        || pixel_spacing_x <= 0.0
        || pixel_spacing_y <= 0.0
        || slice_interval <= 0.0
    {
        return None;
    }
    let mut voxel_count = 0usize;
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    let mut min_z = usize::MAX;
    let mut max_z = 0usize;
    let mut occupied_slices = std::collections::BTreeSet::new();

    for &(z, mask) in slices {
        if mask.is_empty() {
            continue;
        }
        let w = mask.width as usize;
        let h = mask.height as usize;
        let mut any_here = false;
        for y in 0..h {
            let row = &mask.buffer[y * w..(y + 1) * w];
            for (x, &v) in row.iter().enumerate() {
                if v != 0 {
                    voxel_count += 1;
                    any_here = true;
                    let ix = mask.up_left_x + x as i32;
                    let iy = mask.up_left_y + y as i32;
                    min_x = min_x.min(ix);
                    max_x = max_x.max(ix);
                    min_y = min_y.min(iy);
                    max_y = max_y.max(iy);
                }
            }
        }
        if any_here {
            occupied_slices.insert(z);
            min_z = min_z.min(z);
            max_z = max_z.max(z);
        }
    }
    if voxel_count == 0 {
        return None;
    }
    let vol = RoiMaskVolume::new(voxel_count, pixel_spacing_x, pixel_spacing_y, slice_interval)?;
    let dx_mm = (max_x - min_x + 1) as f64 * pixel_spacing_x.abs();
    let dy_mm = (max_y - min_y + 1) as f64 * pixel_spacing_y.abs();
    let dz_mm = (max_z - min_z + 1) as f64 * slice_interval.abs();
    Some(MaskStructureSummary {
        slice_count: occupied_slices.len(),
        voxel_count,
        volume_cm3: vol.volume_cm3(),
        diameters_mm: [dx_mm, dy_mm, dz_mm],
    })
}

/// Plane record for comparing mask-voxel volume against Compute Volume's trapezoid rule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskVolumePlane {
    pub image: usize,
    pub area_mm2: f64,
    pub perimeter_mm: f64,
}

/// Agreement rules between voxel-counted mask volume and trapezoid ROI volume (`ROIMaskVolumeAgreement`).
pub struct RoiMaskVolumeAgreement;

impl RoiMaskVolumeAgreement {
    pub fn merged(planes: &[MaskVolumePlane]) -> Vec<MaskVolumePlane> {
        let mut map = std::collections::BTreeMap::<usize, MaskVolumePlane>::new();
        for &p in planes {
            map.entry(p.image)
                .and_modify(|e| {
                    e.area_mm2 += p.area_mm2;
                    e.perimeter_mm += p.perimeter_mm;
                })
                .or_insert(p);
        }
        map.into_values().collect()
    }

    pub fn ends_mm3(planes: &[MaskVolumePlane], slice_interval: f64) -> f64 {
        let merged = Self::merged(planes);
        let mut total = 0.0;
        let mut run_start = 0usize;
        for i in 0..merged.len() {
            let ends_run = i + 1 == merged.len() || merged[i + 1].image != merged[i].image + 1;
            if ends_run {
                total += slice_interval.abs() * (merged[run_start].area_mm2 + merged[i].area_mm2) / 2.0;
                run_start = i + 1;
            }
        }
        total
    }

    pub fn tolerance_mm3(
        planes: &[MaskVolumePlane],
        slice_interval: f64,
        pixel_spacing_x: f64,
        pixel_spacing_y: f64,
    ) -> f64 {
        let half_diag = (pixel_spacing_x * pixel_spacing_x + pixel_spacing_y * pixel_spacing_y).sqrt() / 2.0;
        Self::merged(planes)
            .into_iter()
            .map(|p| p.perimeter_mm * half_diag * slice_interval.abs())
            .sum()
    }

    pub fn agrees(
        mask_cm3: f64,
        compute_volume_cm3: f64,
        planes: &[MaskVolumePlane],
        slice_interval: f64,
        pixel_spacing_x: f64,
        pixel_spacing_y: f64,
    ) -> bool {
        let expected = compute_volume_cm3 + Self::ends_mm3(planes, slice_interval) / 1000.0;
        let tol =
            Self::tolerance_mm3(planes, slice_interval, pixel_spacing_x, pixel_spacing_y) / 1000.0;
        (mask_cm3 - expected).abs() <= tol + 1e-9 * expected.abs().max(1.0)
    }

    pub fn perimeter_mm(points: &[(f64, f64)], pixel_spacing_x: f64, pixel_spacing_y: f64) -> f64 {
        if points.len() <= 1 {
            return 0.0;
        }
        let mut total = 0.0;
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            let dx = (b.0 - a.0) * pixel_spacing_x;
            let dy = (b.1 - a.1) * pixel_spacing_y;
            total += (dx * dx + dy * dy).sqrt();
        }
        total
    }
}

// ============================================================================
// RoiFromMask (`ROIFromMask.swift`)
// ============================================================================

/// Extracts per-label brush regions and colours from a segmentation label plane (`ROIFromMask.swift`).
pub struct RoiFromMask;

/// Extracted bounding box and binary texture (`0xFF` where present) for one label on one slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaskRegion {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub texture: Vec<u8>,
}

impl RoiFromMask {
    /// IsiX's 6 rotating region colours (yellow, magenta, red, blue, green, turquoise) as 8-bit RGB.
    pub const PALETTE_RGB8: [[u8; 3]; 6] = [
        [239, 239, 0],
        [239, 10, 239],
        [255, 0, 0],
        [0, 0, 255],
        [0, 255, 0],
        [0, 241, 220],
    ];

    pub fn colour_rgb8(region_index: usize) -> [u8; 3] {
        Self::PALETTE_RGB8[region_index % Self::PALETTE_RGB8.len()]
    }

    /// Nonzero labels present in `mask`, each once, in order of first appearance.
    pub fn labels(mask: &[u8]) -> Vec<u8> {
        let mut seen = [false; 256];
        let mut out = Vec::new();
        for &v in mask {
            if v != 0 && !seen[v as usize] {
                seen[v as usize] = true;
                out.push(v);
            }
        }
        out
    }

    /// Default label name matching IsiX: empty string becomes `"area <label>"`.
    pub fn name(name: Option<&str>, label: u8) -> Option<String> {
        match name {
            Some("") => Some(format!("area {label}")),
            Some(s) => Some(s.to_string()),
            None => None,
        }
    }

    /// Extracts the tight bounding box and binary brush mask of `label` in a `width x height` slice.
    pub fn region(label: u8, slice: &[u8], width: usize, height: usize) -> Option<MaskRegion> {
        if width == 0 || height == 0 || slice.len() < width * height {
            return None;
        }
        let mut left = width;
        let mut top = height;
        let mut right = 0usize;
        let mut bottom = 0usize;
        let mut found = false;
        for y in 0..height {
            let row = &slice[y * width..(y + 1) * width];
            for (x, &v) in row.iter().enumerate() {
                if v == label {
                    found = true;
                    left = left.min(x);
                    top = top.min(y);
                    right = right.max(x);
                    bottom = bottom.max(y);
                }
            }
        }
        if !found {
            return None;
        }
        let bw = right - left + 1;
        let bh = bottom - top + 1;
        let mut tex = vec![0u8; bw * bh];
        for y in top..=bottom {
            for x in left..=right {
                if slice[y * width + x] == label {
                    tex[(y - top) * bw + (x - left)] = 0xFF;
                }
            }
        }
        Some(MaskRegion {
            x: left as i32,
            y: top as i32,
            width: bw as i32,
            height: bh as i32,
            texture: tex,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brush_operations_menu_tags_merge_plan_and_polygon_points() {
        assert_eq!(BrushMorphology::from_tag(0), Some(BrushMorphology::Erode));
        assert_eq!(BrushMorphology::from_tag(1), Some(BrushMorphology::Dilate));
        assert_eq!(BrushMorphology::from_tag(2), Some(BrushMorphology::Close));
        assert_eq!(BrushMorphology::from_tag(3), Some(BrushMorphology::Open));
        assert_eq!(BrushMorphology::from_tag(4), None);
        assert_eq!(BrushMorphology::from_name("dilate"), Some(BrushMorphology::Dilate));

        assert_eq!(
            BrushRoiOperations::merge_plan(&[true, false, true, true]),
            Some((3, vec![0, 2]))
        );
        assert_eq!(BrushRoiOperations::merge_plan(&[true]), Some((0, vec![])));
        assert_eq!(BrushRoiOperations::merge_plan(&[false, false]), None);
        assert_eq!(BrushRoiOperations::merge_plan(&[]), None);

        let square = [
            RoiPoint::new(0.0, 0.0),
            RoiPoint::new(2.0, 0.0),
            RoiPoint::new(2.0, 2.0),
            RoiPoint::new(0.0, 2.0),
        ];
        let pts = BrushRoiOperations::polygon_points(&square, (10, 20), 8);
        assert_eq!(pts.len(), 8);
        assert_eq!(pts[0], RoiPoint::new(10.0, 20.0));
        assert_eq!(pts[1], RoiPoint::new(11.0, 20.0));
        assert_eq!(pts[2], RoiPoint::new(12.0, 20.0));
        assert_eq!(pts[7], RoiPoint::new(10.0, 21.0));
        assert!(BrushRoiOperations::polygon_points(&[], (0, 0), 8).is_empty());
    }

    #[test]
    fn brush_mask_paint_erase_runs_merge_and_morphology() {
        let mut a = RoiBrushMask::new();
        a.paint([20.0, 20.0], [30.0, 20.0], 4.0, 0xFF, Some((64, 64)));
        assert!(!a.is_empty());
        assert!(a.contains_pixel(25, 20));

        // Round-trip through horizontal runs preserves painted pixels exactly.
        let runs = a.horizontal_runs();
        let rebuilt = RoiBrushMask::from_horizontal_runs(&runs);
        assert_eq!(rebuilt.pixel_count(), a.pixel_count());
        assert!(rebuilt.contains_pixel(25, 20));

        // Morphology dilate grows pixel count; erode shrinks it.
        let before = a.pixel_count();
        let mut dilated = a.clone();
        dilated.apply_morphology(BrushMorphology::Dilate, 2);
        assert!(dilated.pixel_count() > before);
        let mut eroded = a.clone();
        eroded.apply_morphology(BrushMorphology::Erode, 1);
        assert!(eroded.pixel_count() < before);

        // Merge combines disjoint regions.
        let mut b = RoiBrushMask::new();
        b.paint([50.0, 50.0], [50.0, 50.0], 3.0, 0xFF, Some((64, 64)));
        let b_cnt = b.pixel_count();
        a.merge_with(&b);
        assert_eq!(a.pixel_count(), before + b_cnt);

        // Erasing wipes pixels cleanly.
        a.paint([50.0, 50.0], [50.0, 50.0], 5.0, 0, Some((64, 64)));
        assert!(!a.contains_pixel(50, 50));
    }

    #[test]
    fn repulsor_pushes_vertices_to_edge_and_resamples() {
        let mut poly = vec![[10.0, 10.0], [20.0, 10.0], [20.0, 20.0], [10.0, 20.0]];
        let rep = RoiRepulsor::new([12.0, 12.0], 10, 1.0, 1.0);
        assert!(rep.apply_to_points(&mut poly, true));
        // Vertex 0 (originally at [10, 10], distance ~2.83 < 10) must be pushed onto the circle edge.
        let d0 = ((poly[0][0] - 12.0).powi(2) + (poly[0][1] - 12.0).powi(2)).sqrt();
        assert!((d0 - 10.0).abs() < 0.05, "expected radius 10, got {d0}");
    }

    #[test]
    fn roi_from_mask_extracts_labels_regions_and_names() {
        let mask: [u8; 12] = [0, 3, 3, 0, 7, 0, 3, 1, 0, 7, 0, 0];
        assert_eq!(RoiFromMask::labels(&mask), vec![3, 7, 1]);
        assert!(RoiFromMask::labels(&[0; 6]).is_empty());

        let grid: [u8; 20] = [
            0, 0, 0, 0, 0, //
            0, 5, 0, 2, 0, //
            0, 5, 5, 0, 0, //
            0, 0, 5, 0, 0, //
        ];
        let reg = RoiFromMask::region(5, &grid, 5, 4).expect("label 5 present");
        assert_eq!((reg.x, reg.y, reg.width, reg.height), (1, 1, 2, 3));
        assert_eq!(reg.texture, vec![0xFF, 0, 0xFF, 0xFF, 0, 0xFF]);
        assert!(RoiFromMask::region(9, &grid, 5, 4).is_none());

        assert_eq!(RoiFromMask::name(Some(""), 12).as_deref(), Some("area 12"));
        assert_eq!(RoiFromMask::name(Some("Liver"), 12).as_deref(), Some("Liver"));
        assert_eq!(RoiFromMask::name(None, 12), None);
        assert_eq!(RoiFromMask::colour_rgb8(8), RoiFromMask::colour_rgb8(2));
    }

    #[test]
    fn mask_volume_and_agreement_match_isix_tests() {
        assert_eq!(
            RoiMaskVolume::voxel_count_f32(&[0.0, 1.0, 1.0, -1.0, f32::NAN, 0.25, 0.0]),
            3
        );
        let vol = RoiMaskVolume::new(1000, 0.5, 0.5, 2.0).unwrap();
        assert_eq!(vol.voxel_volume_mm3, 0.5);
        assert_eq!(vol.volume_mm3(), 500.0);
        assert_eq!(vol.volume_cm3(), 0.5);
        assert_eq!(
            RoiMaskVolume::new(1000, 0.5, 0.5, -2.0).unwrap().volume_cm3(),
            0.5
        );
        assert!(RoiMaskVolume::new(1, 0.0, 1.0, 1.0).is_none());
        assert!(RoiMaskVolume::new(1, 1.0, f64::NAN, 1.0).is_none());

        assert_eq!(
            RoiMaskVolume::slice_interval(&[10.0, 12.5, 15.0, 17.5], 1.0, 0.0),
            Some(2.5)
        );
        assert_eq!(
            RoiMaskVolume::slice_interval(&[17.5, 15.0, 12.5, 10.0], 1.0, 0.0),
            Some(2.5)
        );
        assert_eq!(RoiMaskVolume::slice_interval(&[4.0], -3.0, 2.0), Some(3.0));
        assert_eq!(
            RoiMaskVolume::slice_interval(&[4.0, 4.0], f64::NAN, 2.0),
            Some(2.0)
        );
        assert_eq!(RoiMaskVolume::slice_interval(&[], 0.0, 0.0), None);

        let planes = [
            MaskVolumePlane { image: 4, area_mm2: 120.0, perimeter_mm: 0.0 },
            MaskVolumePlane { image: 3, area_mm2: 100.0, perimeter_mm: 0.0 },
            MaskVolumePlane { image: 4, area_mm2: 80.0, perimeter_mm: 0.0 },
            MaskVolumePlane { image: 5, area_mm2: 300.0, perimeter_mm: 0.0 },
            MaskVolumePlane { image: 8, area_mm2: 50.0, perimeter_mm: 0.0 },
        ];
        assert_eq!(
            RoiMaskVolumeAgreement::ends_mm3(&planes, 2.0),
            2.0 * (100.0 + 300.0) / 2.0 + 2.0 * 50.0
        );
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        assert_eq!(RoiMaskVolumeAgreement::perimeter_mm(&square, 0.5, 2.0), 50.0);
        let p2 = [
            MaskVolumePlane { image: 0, area_mm2: 1.0, perimeter_mm: 50.0 },
            MaskVolumePlane { image: 1, area_mm2: 1.0, perimeter_mm: 30.0 },
        ];
        assert_eq!(
            RoiMaskVolumeAgreement::tolerance_mm3(&p2, 2.0, 3.0, 4.0),
            80.0 * 2.5 * 2.0
        );

        // Multi-slice mask structure summary (volume + 3D orthogonal diameters).
        let m1 = RoiBrushMask::from_horizontal_runs(&[(10, 10, 20), (11, 10, 20)]);
        let m2 = RoiBrushMask::from_horizontal_runs(&[(10, 10, 20), (11, 10, 20)]);
        let sum = summarize_mask_structure(&[(0, &m1), (1, &m2)], 0.5, 0.5, 2.0).unwrap();
        assert_eq!(sum.slice_count, 2);
        assert_eq!(sum.voxel_count, 40);
        assert!((sum.volume_cm3 - 0.02).abs() < 1e-9);
        assert_eq!(sum.diameters_mm, [5.0, 1.0, 4.0]);
    }
}
