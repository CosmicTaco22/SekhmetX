//! ROI copy/paste and cross-series spacing preservation (`IsiXROI` / `ROIAssociation.swift`).
//!
//! When ROIs are copied from one image and pasted onto another with different pixel spacing:
//! - If both images have valid 3D patient-space geometry, the ROI keeps its physical size and
//!   position in millimetres (respecting corner-of-first-pixel coordinates).
//! - If either image has no patient-space position (for example, projection radiographs), the ROI
//!   stays on its drawn pixel coordinates.
//! - Whenever the source and target pixel spacings differ by more than `SPACING_TOLERANCE` (0.1%),
//!   a clear spacing note reports both spacings and how the ROI was placed.
//!
//! Ported from IsiX (`ROIAssociation.swift`, `ROIEditingSession.swift`) under LGPL-3.0-or-later.

use crate::frame::Frame;
use crate::roi::patient_space::{RevisionPlane, RoiImagePlane, RoiPatientPositionRevision};

/// Tolerance in mm for matching patient positions.
pub const POSITION_TOLERANCE_MM: f64 = 0.05;
/// Relative pixel spacing difference threshold (0.1%) above which spacings are considered different.
pub const SPACING_TOLERANCE: f64 = 0.001;
/// Through-plane tolerance in mm when projecting a planar ROI onto another slice.
pub const PLANE_TOLERANCE_MM: f64 = 0.5;
/// Minimum absolute dot product between slice normals for compatible orientations.
pub const ORIENTATION_DOT_TOLERANCE: f64 = 0.9;

/// Captured geometric context of the source image when ROIs are copied.
#[derive(Clone, Debug, PartialEq)]
pub struct RoiCopyFrame {
    pub origin: Option<[f64; 3]>,
    pub orientation: [f64; 9],
    /// `(row_spacing_y, col_spacing_x)` in mm, matching `Frame.spacing`.
    pub spacing: Option<(f64, f64)>,
    pub width: u32,
    pub height: u32,
    pub is_3d_plane: bool,
    pub series_uid: String,
    pub frame_of_reference_uid: Option<String>,
}

impl RoiCopyFrame {
    pub fn from_frame(frame: &Frame, series_uid: String) -> Self {
        Self {
            origin: frame.origin,
            orientation: frame.orientation,
            spacing: frame.spacing,
            width: frame.width,
            height: frame.height,
            is_3d_plane: frame.is_3d_plane,
            series_uid,
            frame_of_reference_uid: frame.frame_of_reference_uid.clone(),
        }
    }

    /// `(spacing_x, spacing_y)` in mm when both are positive and finite.
    pub fn spacing_xy(&self) -> Option<(f64, f64)> {
        let (sy, sx) = self.spacing?;
        (sx > 0.0 && sy > 0.0 && sx.is_finite() && sy.is_finite()).then_some((sx, sy))
    }

    /// Corner-of-first-pixel `RoiImagePlane` when this frame has valid 3D patient-space geometry.
    pub fn image_plane(&self) -> Option<RoiImagePlane> {
        if !self.is_3d_plane {
            return None;
        }
        let centre = self.origin?;
        let (sx, sy) = self.spacing_xy()?;
        let rev = RevisionPlane::new(&self.orientation, sx, sy)?;
        let corner = RoiPatientPositionRevision::corner_of_first_pixel_centre(centre, &rev);
        let plane = RoiImagePlane::new(corner, self.orientation, sx, sy, true);
        plane.is_valid().then_some(plane)
    }
}

/// Record of a ROI placed on an image whose pixel spacing differs from the source image
/// (`ROISpacingChange` in `ROIAssociation.swift`).
#[derive(Clone, Debug, PartialEq)]
pub struct RoiSpacingChange {
    /// Source file name for archive imports, or empty string for copy/paste.
    pub file_name: String,
    pub saved_pixel_spacing_x: f64,
    pub saved_pixel_spacing_y: f64,
    pub open_pixel_spacing_x: f64,
    pub open_pixel_spacing_y: f64,
    /// True when the ROI stayed on drawn pixel coordinates (no patient-space position);
    /// false when it kept its physical size and position in millimetres.
    pub kept_pixels: bool,
}

/// Relative difference between two spacing values (`|a - b| / max(|a|, |b|)`).
fn relative_difference(a: f64, b: f64) -> f64 {
    let scale = a.abs().max(b.abs());
    if scale == 0.0 {
        0.0
    } else {
        (a - b).abs() / scale
    }
}

/// Whether two pixel spacings differ by more than `SPACING_TOLERANCE` on either axis.
/// A zero/unknown spacing differs from none.
pub fn spacing_differs(saved_x: f64, saved_y: f64, open_x: f64, open_y: f64) -> bool {
    if !(saved_x > 0.0 && saved_y > 0.0 && open_x > 0.0 && open_y > 0.0) {
        return false;
    }
    relative_difference(saved_x, open_x) > SPACING_TOLERANCE
        || relative_difference(saved_y, open_y) > SPACING_TOLERANCE
}

/// Maps a corner-origin pixel point `[x, y]` from `src` onto `dst`.
///
/// Returns `(mapped_pixel_xy, kept_pixels)`:
/// - When both frames have valid 3D patient-space planes (and share a Frame of Reference when both
///   specify one, or have compatible parallel planes), maps through exact patient space so the
///   ROI keeps its physical size and position in mm.
/// - When both frames have valid 3D planes with different Frames of Reference or non-parallel
///   orientations, scales around the image origin by pixel spacing ratio so physical size in mm is
///   still preserved.
/// - When either frame has no 3D patient position (e.g., projection radiographs), returns the
///   original pixel coordinates with `kept_pixels = true`.
pub fn remap_pixel_point(
    pt: [f64; 2],
    src: &RoiCopyFrame,
    dst: &RoiCopyFrame,
) -> ([f64; 2], bool) {
    let (Some(src_plane), Some(dst_plane)) = (src.image_plane(), dst.image_plane()) else {
        return (pt, true);
    };

    let same_for = match (&src.frame_of_reference_uid, &dst.frame_of_reference_uid) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => a == b,
        _ => true,
    };

    if same_for && let Some(patient) = src_plane.patient_point(pt) {
        let (projected, _) = dst_plane.project(patient);
        if projected[0].is_finite() && projected[1].is_finite() {
            return (projected, false);
        }
    }

    // Fallback when both frames are calibrated 3D planes in different frames of reference:
    // keep physical size in mm relative to the image corner.
    let (Some((sx, sy)), Some((dx, dy))) = (src.spacing_xy(), dst.spacing_xy()) else {
        return (pt, true);
    };
    ([pt[0] * (sx / dx), pt[1] * (sy / dy)], false)
}

/// Returns a `RoiSpacingChange` notice if `src` and `dst` have spacings differing beyond
/// `SPACING_TOLERANCE`.
pub fn detect_paste_spacing_change(
    src: &RoiCopyFrame,
    dst: &RoiCopyFrame,
    kept_pixels: bool,
) -> Option<RoiSpacingChange> {
    let (sx, sy) = src.spacing_xy()?;
    let (dx, dy) = dst.spacing_xy()?;
    spacing_differs(sx, sy, dx, dy).then_some(RoiSpacingChange {
        file_name: String::new(),
        saved_pixel_spacing_x: sx,
        saved_pixel_spacing_y: sy,
        open_pixel_spacing_x: dx,
        open_pixel_spacing_y: dy,
        kept_pixels,
    })
}

/// Deduplicated user-facing spacing notes in encounter order (`ROIAssociation.spacingNotes`).
pub fn spacing_notes(changes: &[RoiSpacingChange]) -> Vec<String> {
    let mut distinct: Vec<&RoiSpacingChange> = Vec::new();
    for change in changes {
        if !distinct.contains(&change) {
            distinct.push(change);
        }
    }
    distinct
        .into_iter()
        .map(|change| {
            let saved = format!(
                "{:.4} x {:.4}",
                change.saved_pixel_spacing_x, change.saved_pixel_spacing_y
            );
            let open = format!(
                "{:.4} x {:.4}",
                change.open_pixel_spacing_x, change.open_pixel_spacing_y
            );
            if change.file_name.is_empty() {
                if change.kept_pixels {
                    crate::i18n::lf(
                        "Copied at {saved} mm, pasted on an image of {open} mm. The ROIs stay on the same pixels, as the image has no position in the patient.",
                        "Copiado a {saved} mm, pegado en una imagen de {open} mm. Los ROI permanecen en los mismos píxeles, ya que la imagen no tiene posición en el paciente.",
                        &[("saved", &saved), ("open", &open)],
                    )
                } else {
                    crate::i18n::lf(
                        "Copied at {saved} mm, pasted on an image of {open} mm. The ROIs keep their size and position in millimetres.",
                        "Copiado a {saved} mm, pegado en una imagen de {open} mm. Los ROI conservan su tamaño y posición en milímetros.",
                        &[("saved", &saved), ("open", &open)],
                    )
                }
            } else if change.kept_pixels {
                crate::i18n::lf(
                    "{file}: {saved} mm in the file, {open} mm in the open image. The ROIs stay on the same pixels, as the image has no position in the patient.",
                    "{file}: {saved} mm en el archivo, {open} mm en la imagen abierta. Los ROI permanecen en los mismos píxeles, ya que la imagen no tiene posición en el paciente.",
                    &[("file", &change.file_name), ("saved", &saved), ("open", &open)],
                )
            } else {
                crate::i18n::lf(
                    "{file}: {saved} mm in the file, {open} mm in the open image. The ROIs keep their size and position in millimetres.",
                    "{file}: {saved} mm en el archivo, {open} mm en la imagen abierta. Los ROI conservan su tamaño y posición en milímetros.",
                    &[("file", &change.file_name), ("saved", &saved), ("open", &open)],
                )
            }
        })
        .collect()
}

/// Whether a pasted cross-slice patient-space measurement fits the target image:
/// requires matching non-empty `series_uid` and `frame_of_reference_uid`
/// (`ROIEditingSession.pastedLengthFits`).
pub fn pasted_volume_measure_fits(
    series_uid: Option<&str>,
    frame_of_reference_uid: Option<&str>,
    target_series_uid: Option<&str>,
    target_frame_of_reference_uid: Option<&str>,
) -> bool {
    matches!(
        (
            series_uid,
            frame_of_reference_uid,
            target_series_uid,
            target_frame_of_reference_uid,
        ),
        (Some(s), Some(f), Some(ts), Some(tf))
            if !s.is_empty() && !f.is_empty() && s == ts && f == tf
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axial_copy_frame(origin: [f64; 3], spacing_x: f64, spacing_y: f64) -> RoiCopyFrame {
        RoiCopyFrame {
            origin: Some(origin),
            orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            spacing: Some((spacing_y, spacing_x)),
            width: 512,
            height: 512,
            is_3d_plane: true,
            series_uid: "1.2.3".to_string(),
            frame_of_reference_uid: Some("1.2.3.4".to_string()),
        }
    }

    #[test]
    fn spacing_differs_uses_relative_tolerance_and_ignores_unknown() {
        assert!(!spacing_differs(0.5, 0.5, 0.5, 0.5));
        assert!(!spacing_differs(0.5, 0.5, 0.5004, 0.5));
        assert!(spacing_differs(0.5, 0.5, 0.501, 0.5));
        assert!(spacing_differs(0.5, 0.5, 0.5, 1.0));
        assert!(!spacing_differs(0.0, 0.5, 1.0, 1.0));
        assert!(!spacing_differs(0.5, 0.5, 0.0, 1.0));
    }

    #[test]
    fn pasting_between_different_spacings_keeps_physical_size_and_position_in_mm() {
        // Source: 1.0 mm spacing, first-pixel centre at (0, 0, 0) -> corner at (-0.5, -0.5, 0).
        // Target: 0.5 mm spacing, first-pixel centre at (0, 0, 0) -> corner at (-0.25, -0.25, 0).
        let src = axial_copy_frame([0.0, 0.0, 0.0], 1.0, 1.0);
        let dst = axial_copy_frame([0.0, 0.0, 0.0], 0.5, 0.5);

        // Segment of 10 mm on source: pixel (10.5, 20.5) to (20.5, 20.5) -> patient (10, 20) to (20, 20).
        let (a, kept_a) = remap_pixel_point([10.5, 20.5], &src, &dst);
        let (b, kept_b) = remap_pixel_point([20.5, 20.5], &src, &dst);
        assert!(!kept_a && !kept_b);

        // On target (0.5 mm spacing, corner at -0.25): patient (10, 20) is pixel (20.5, 40.5);
        // patient (20, 20) is pixel (40.5, 40.5). Physical length = (40.5 - 20.5) * 0.5 = 10.0 mm!
        assert!((a[0] - 20.5).abs() < 1e-12 && (a[1] - 40.5).abs() < 1e-12);
        assert!((b[0] - 40.5).abs() < 1e-12 && (b[1] - 40.5).abs() < 1e-12);

        let change = detect_paste_spacing_change(&src, &dst, kept_a).unwrap();
        assert!(!change.kept_pixels);
        let notes = spacing_notes(&[change.clone(), change]);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("1.0000 x 1.0000"));
        assert!(notes[0].contains("0.5000 x 0.5000"));
    }

    #[test]
    fn unpositioned_radiographs_keep_drawn_pixel_coordinates() {
        let mut src = axial_copy_frame([0.0, 0.0, 0.0], 0.2, 0.2);
        src.origin = None;
        src.is_3d_plane = false;
        let mut dst = axial_copy_frame([0.0, 0.0, 0.0], 0.4, 0.4);
        dst.origin = None;
        dst.is_3d_plane = false;

        let (mapped, kept) = remap_pixel_point([50.0, 60.0], &src, &dst);
        assert!(kept);
        assert_eq!(mapped, [50.0, 60.0]);

        let change = detect_paste_spacing_change(&src, &dst, kept).unwrap();
        assert!(change.kept_pixels);
    }

    #[test]
    fn pasted_volume_measure_requires_matching_series_and_frame_of_reference() {
        assert!(pasted_volume_measure_fits(
            Some("S1"),
            Some("F1"),
            Some("S1"),
            Some("F1")
        ));
        assert!(!pasted_volume_measure_fits(
            Some("S1"),
            Some("F1"),
            Some("S2"),
            Some("F1")
        ));
        assert!(!pasted_volume_measure_fits(
            Some("S1"),
            None,
            Some("S1"),
            None
        ));
    }
}
