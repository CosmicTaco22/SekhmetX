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
//! Difference from Ruthos (DEVIATIONS.md): Ruthos also changes the value,
//! dividing the detector spacing by the Estimated Radiographic Magnification
//! Factor. SekhmetX keeps Horos's values (Pixel Spacing, else Imager Pixel
//! Spacing, else the ultrasound region) and only names the basis of the
//! spacing it actually used, so the label always matches the number.

/// Where the spacing behind a measurement came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScaleBasis {
    /// Set by hand from a known length (Calibrate).
    Hand,
    /// The ultrasound region's physical deltas.
    UltrasoundRegion,
    /// Pixel Spacing with Calibration Type GEOMETRY or FIDUCIAL.
    Calibrated,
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

    #[test]
    fn ultrasound_and_nothing() {
        assert_eq!(ScaleBasis::resolve("US", false, None, None, "", true), ScaleBasis::UltrasoundRegion);
        assert_eq!(ScaleBasis::resolve("OT", false, None, None, "", false), ScaleBasis::Uncalibrated);
        assert_eq!(ScaleBasis::resolve("US", true, None, Some((0.2, 0.2)), "", true), ScaleBasis::CalibratedUnstated);
    }
}
