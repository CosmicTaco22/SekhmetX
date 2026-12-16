// Ported from IsiX:
// - Modules/IsiXImaging/Sources/RadiographSpacing.swift
// - Modules/IsiXImaging/Sources/ImageAttributeReader.swift (radiograph magnification rule)

/// Rules for identifying projection radiograph modalities whose stored
/// `PixelSpacing` may repeat `ImagerPixelSpacing` (detector spacing) rather
/// than stating a patient-plane calibration.
pub struct RadiographSpacing;

impl RadiographSpacing {
    /// Whether IsiX's radiograph calibration/export rule applies to `modality`
    /// (`DX`, `MG`, `IO`).
    pub fn applies(modality: Option<&str>) -> bool {
        matches!(modality.map(str::trim), Some("DX" | "MG" | "IO"))
    }

    /// Whether `pixel` spacing is just the `detector` (`ImagerPixelSpacing`)
    /// rather than an independently calibrated patient-plane spacing.
    ///
    /// Matches `RadiographSpacing.isDetectorSpacing(pixel:detector:calibration:)`:
    /// - If `pixel` is absent, returns `detector.is_some()`.
    /// - If `detector` is absent, or `calibration` (`PixelSpacingCalibrationType`)
    ///   is non-empty after trimming whitespace, returns `false`.
    /// - Otherwise compares both axes allowing `1e-6 * detector[axis]` for
    ///   decimal-string rounding.
    pub fn is_detector_spacing(
        pixel: Option<[f64; 2]>,
        detector: Option<[f64; 2]>,
        calibration: Option<&str>,
    ) -> bool {
        let Some(pixel) = pixel else {
            return detector.is_some();
        };
        let Some(detector) = detector else {
            return false;
        };
        if calibration.is_some_and(|c| !c.trim().is_empty()) {
            return false;
        }
        (0..2).all(|axis| {
            detector[axis] > 0.0
                && (pixel[axis] - detector[axis]).abs() <= detector[axis] * 1e-6
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_only_to_projection_radiograph_modalities() {
        for m in ["DX", "MG", "IO", " DX ", " MG"] {
            assert!(RadiographSpacing::applies(Some(m)), "{m}");
        }
        for m in ["CT", "MR", "CR", "XA", "US", "SC", ""] {
            assert!(!RadiographSpacing::applies(Some(m)), "{m}");
        }
        assert!(!RadiographSpacing::applies(None));
    }

    #[test]
    fn detector_spacing_detection_matches_isix() {
        let det = Some([0.25, 0.25]);
        // No PixelSpacing: falls back to detector presence.
        assert!(RadiographSpacing::is_detector_spacing(None, det, None));
        assert!(!RadiographSpacing::is_detector_spacing(None, None, None));
        // Equal PixelSpacing with empty/missing calibration is detector spacing.
        assert!(RadiographSpacing::is_detector_spacing(det, det, None));
        assert!(RadiographSpacing::is_detector_spacing(det, det, Some("  ")));
        // Decimal rounding within 1e-6 relative tolerance still counts as detector spacing.
        assert!(RadiographSpacing::is_detector_spacing(
            Some([0.25 + 1e-7, 0.25 - 1e-7]),
            det,
            None
        ));
        // Independently calibrated PixelSpacing is not detector spacing.
        assert!(!RadiographSpacing::is_detector_spacing(
            Some([0.20, 0.20]),
            det,
            None
        ));
        // Declared calibration type means it is calibrated even if numerically equal.
        assert!(!RadiographSpacing::is_detector_spacing(
            det,
            det,
            Some("GEOMETRY")
        ));
        assert!(!RadiographSpacing::is_detector_spacing(
            det,
            det,
            Some("FIDUCIAL")
        ));
        // Non-positive detector spacing is rejected.
        assert!(!RadiographSpacing::is_detector_spacing(
            Some([0.0, 0.25]),
            Some([0.0, 0.25]),
            None
        ));
    }
}
