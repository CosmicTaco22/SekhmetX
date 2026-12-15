// SPDX-License-Identifier: LGPL-3.0-only
//! What a measurement's millimetres rest on, shown beside the value.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/scale.rs` (`SpacingBasis`, its labels, markers
//! and resolution order). This file stays under Ruthos's licence.
//!
//! A millimetre at the detector and a millimetre in the patient are different
//! quantities: on a radiograph whose only spacing is the detector's, lengths
//! read larger than the structure by the radiographic magnification.
//!
//! By default SekhmetX keeps Horos's values (Pixel Spacing, else Imager Pixel
//! Spacing, else the ultrasound region) and only names the basis of the
//! spacing it actually used, so the label always matches the number. With
//! the setting "Correct radiograph lengths for magnification" (off by
//! default), Ruthos's rule 5 applies (`magnification_corrected`): on a
//! projection image that states its Estimated Radiographic Magnification
//! Factor, the detector spacing is divided by it (DEVIATIONS.md).

use std::sync::atomic::{AtomicBool, Ordering};

static MAGNIFICATION_CORRECTION: AtomicBool = AtomicBool::new(false);

/// Whether radiograph lengths are corrected for magnification (a setting).
pub fn magnification_correction() -> bool {
    MAGNIFICATION_CORRECTION.load(Ordering::Relaxed)
}

pub fn set_magnification_correction(on: bool) {
    MAGNIFICATION_CORRECTION.store(on, Ordering::Relaxed);
}

/// Ruthos `scale_at` row 5: the detector spacing divided by the estimated
/// magnification factor, on a projection image whose Pixel Spacing is not
/// declared calibrated (rows 3 and 4 come first). Row and column spacing.
pub fn magnification_corrected(
    modality: &str,
    imager_pixel_spacing: Option<(f64, f64)>,
    calibration_type: &str,
    factor: Option<f64>,
) -> Option<(f64, f64)> {
    let modality = modality.trim().to_ascii_uppercase();
    let cal = calibration_type.trim().to_ascii_uppercase();
    if cal == "GEOMETRY" || cal == "FIDUCIAL" || !PROJECTION.contains(&modality.as_str()) {
        return None;
    }
    let (i, f) = (imager_pixel_spacing?, factor?);
    (f > 0.0 && f.is_finite()).then(|| (i.0 / f, i.1 / f))
}

/// Where the spacing behind a measurement came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScaleBasis {
    /// Set by hand from a known length (Calibrate).
    Hand,
    /// The ultrasound region's physical deltas.
    UltrasoundRegion,
    /// Pixel Spacing with Calibration Type GEOMETRY or FIDUCIAL.
    Calibrated,
    /// Imager Pixel Spacing divided by the estimated magnification factor
    /// (only with the magnification setting on).
    MagnificationEstimated,
    /// A cross-sectional image (CT, MR, PET, NM): Pixel Spacing is in the patient.
    #[default]
    PatientPlane,
    /// Pixel Spacing on a projection image or other modality, with no
    /// statement of how it was calibrated.
    CalibratedUnstated,
    /// Imager Pixel Spacing: measured at the detector.
    DetectorPlane,
    /// No spacing at all: pixels.
    Uncalibrated,
}

const CROSS_SECTIONAL: &[&str] = &["CT", "MR", "PT", "NM", "OPT"];
const PROJECTION: &[&str] = &["CR", "DX", "RF", "XA", "MG", "RG", "DF", "PX", "IO", "XC"];

impl ScaleBasis {
    /// The basis of the spacing SekhmetX uses for an image (`crate::frame`:
    /// Pixel Spacing, else Imager Pixel Spacing, else the ultrasound region),
    /// in Ruthos's order.
    pub fn resolve(
        modality: &str,
        pixel_spacing: bool,
        imager_pixel_spacing: Option<(f64, f64)>,
        pixel_spacing_value: Option<(f64, f64)>,
        calibration_type: &str,
        ultrasound_region: bool,
    ) -> Self {
        let modality = modality.trim().to_ascii_uppercase();
        if !pixel_spacing {
            return match imager_pixel_spacing {
                Some(_) if PROJECTION.contains(&modality.as_str()) => ScaleBasis::DetectorPlane,
                Some(_) => ScaleBasis::CalibratedUnstated,
                None if ultrasound_region => ScaleBasis::UltrasoundRegion,
                None => ScaleBasis::Uncalibrated,
            };
        }
        let cal = calibration_type.trim().to_ascii_uppercase();
        if cal == "GEOMETRY" || cal == "FIDUCIAL" {
            return ScaleBasis::Calibrated;
        }
        if CROSS_SECTIONAL.contains(&modality.as_str()) {
            return ScaleBasis::PatientPlane;
        }
        if PROJECTION.contains(&modality.as_str())
            && let (Some(i), Some(p)) = (imager_pixel_spacing, pixel_spacing_value)
            && (p.0 - i.0).abs() <= 1e-6
            && (p.1 - i.1).abs() <= 1e-6
        {
            // Pixel Spacing merely repeats the detector spacing.
            return ScaleBasis::DetectorPlane;
        }
        ScaleBasis::CalibratedUnstated
    }

    /// A short mark beside values that need a second look (Ruthos's marks).
    pub fn marker(self) -> &'static str {
        match self {
            ScaleBasis::DetectorPlane => " \u{2020}",
            ScaleBasis::MagnificationEstimated => " \u{2248}",
            ScaleBasis::CalibratedUnstated => " ?",
            _ => "",
        }
    }

    /// The line in the bottom-left corner, or none where the basis is the
    /// expected one (cross-sectional images, or no scale at all).
    pub fn corner_text(self) -> Option<String> {
        let l = crate::i18n::l;
        Some(match self {
            ScaleBasis::PatientPlane | ScaleBasis::Uncalibrated => return None,
            ScaleBasis::Hand => l("Scale: hand calibration", "Escala: calibración manual").to_string(),
            ScaleBasis::UltrasoundRegion => l("Scale: ultrasound region", "Escala: región de ecografía").to_string(),
            ScaleBasis::Calibrated => {
                l("Scale: calibrated (geometry or fiducial)", "Escala: calibrada (geometría o fiducial)").to_string()
            }
            ScaleBasis::MagnificationEstimated => format!(
                "{}{}",
                l(
                    "Scale: corrected for magnification (estimated)",
                    "Escala: corregida por magnificación (estimada)"
                ),
                self.marker()
            ),
            ScaleBasis::CalibratedUnstated => format!(
                "{}{}",
                l("Scale: calibration not stated", "Escala: calibración no indicada"),
                self.marker()
            ),
            ScaleBasis::DetectorPlane => format!(
                "{}{}",
                l(
                    "Scale: at the detector (lengths read ~5–15% large)",
                    "Escala: en el detector (longitudes ~5–15% mayores)"
                ),
                self.marker()
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_sectional_images_are_in_the_patient_plane() {
        let b = ScaleBasis::resolve("CT", true, None, Some((0.7, 0.7)), "", false);
        assert_eq!(b, ScaleBasis::PatientPlane);
        assert_eq!(b.marker(), "");
        assert!(b.corner_text().is_none());
    }

    #[test]
    fn a_radiograph_with_only_detector_spacing_is_flagged() {
        let ips = Some((0.15, 0.15));
        assert_eq!(ScaleBasis::resolve("DX", false, ips, None, "", false), ScaleBasis::DetectorPlane);
        // Pixel Spacing that just repeats the detector spacing is still the detector.
        assert_eq!(ScaleBasis::resolve("CR", true, ips, ips, "", false), ScaleBasis::DetectorPlane);
        assert_eq!(ScaleBasis::DetectorPlane.marker(), " \u{2020}");
        // A different Pixel Spacing: corrected by the modality, method unstated.
        assert_eq!(
            ScaleBasis::resolve("DX", true, ips, Some((0.136, 0.136)), "", false),
            ScaleBasis::CalibratedUnstated
        );
        // Declared calibration wins.
        assert_eq!(
            ScaleBasis::resolve("DX", true, ips, Some((0.136, 0.136)), "GEOMETRY", false),
            ScaleBasis::Calibrated
        );
    }

    /// Ruthos `row_5_magnification_estimate`: 100 pixels of 0.1 mm with a
    /// factor of 1.1 read 9.09 mm; not on CT, nor over declared calibration.
    #[test]
    fn row_5_magnification_estimate() {
        let ips = Some((0.1, 0.1));
        let s = magnification_corrected("DX", ips, "", Some(1.1)).unwrap();
        assert!((100.0 * s.1 - 9.0909).abs() < 1e-3, "{s:?}");
        assert_eq!(magnification_corrected("CT", ips, "", Some(1.1)), None);
        assert_eq!(magnification_corrected("DX", ips, "GEOMETRY", Some(1.1)), None);
        assert_eq!(magnification_corrected("DX", ips, "", None), None);
        assert_eq!(magnification_corrected("DX", None, "", Some(1.1)), None);
        assert_eq!(magnification_corrected("CR", ips, "", Some(0.0)), None);
        assert_eq!(ScaleBasis::MagnificationEstimated.marker(), " \u{2248}");
    }

    #[test]
    fn ultrasound_and_nothing() {
        assert_eq!(ScaleBasis::resolve("US", false, None, None, "", true), ScaleBasis::UltrasoundRegion);
        assert_eq!(ScaleBasis::resolve("OT", false, None, None, "", false), ScaleBasis::Uncalibrated);
        assert_eq!(ScaleBasis::resolve("US", true, None, Some((0.2, 0.2)), "", true), ScaleBasis::CalibratedUnstated);
    }
}
