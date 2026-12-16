// SPDX-License-Identifier: LGPL-3.0-only
//! Whether an ultrasound image shows colour Doppler, and the "CF" mark drawn
//! on its thumbnail.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-core/src/thumbs.rs` (`shows_colour_flow` and its test) and
//! `crates/ruthos-ui/src/widgets.rs` (`doppler_badge`). This file stays under
//! Ruthos's licence.

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Vec2};

/// Whether an RGBA picture shows colour Doppler: enough strongly red or blue
/// pixels. Green is left out (the ECG trace), as are the faint tints some
/// scanners give their greyscale, and a few coloured words.
pub fn shows_colour_flow(rgba: &[u8]) -> bool {
    let mut total = 0usize;
    let mut flow = 0usize;
    for p in rgba.as_chunks::<4>().0 {
        total += 1;
        let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
        let hi = r.max(g).max(b);
        if hi - r.min(g).min(b) < 60 {
            continue;
        }
        if (r == hi && r - b >= 60) || (b == hi && b - r >= 60) {
            flow += 1;
        }
    }
    // One pixel in two hundred.
    total > 0 && flow * 200 >= total
}

/// The colour Doppler mark: a small red-over-blue scale bar and "CF" in the
/// top-right corner of a thumbnail.
pub fn doppler_badge(painter: &egui::Painter, image: Rect) {
    let badge = Rect::from_min_size(Pos2::new(image.right() - 30.0, image.top() + 3.0), Vec2::new(27.0, 15.0));
    painter.rect_filled(badge, 3.0, Color32::from_black_alpha(170));
    let bar = Rect::from_min_size(badge.left_top() + Vec2::new(3.0, 3.0), Vec2::new(4.0, 9.0));
    let (top, bottom) = bar.split_top_bottom_at_fraction(0.5);
    painter.rect_filled(top, 0.0, Color32::from_rgb(230, 60, 40));
    painter.rect_filled(bottom, 0.0, Color32::from_rgb(50, 110, 240));
    painter.text(Pos2::new(bar.right() + 3.0, badge.center().y), Align2::LEFT_CENTER, "CF", FontId::proportional(10.0), Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    // From Ruthos thumbs.rs tests.
    #[test]
    fn colour_flow_is_red_and_blue_not_green_or_a_tint() {
        let picture = |n: usize, px: [u8; 3]| {
            let mut v = vec![60u8; 1000 * 4];
            for i in 0..n {
                v[i * 4..i * 4 + 3].copy_from_slice(&px);
            }
            v
        };
        assert!(shows_colour_flow(&picture(20, [220, 40, 30])), "a red jet");
        assert!(shows_colour_flow(&picture(20, [30, 80, 230])), "a blue jet");
        assert!(!shows_colour_flow(&picture(200, [40, 220, 60])), "an ECG trace");
        assert!(!shows_colour_flow(&picture(1000, [120, 100, 80])), "a sepia tint");
        assert!(!shows_colour_flow(&picture(2, [220, 40, 30])), "a red word");
    }
}
