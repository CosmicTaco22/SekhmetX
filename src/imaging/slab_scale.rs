//! The scale of a slab-thickness slider: where the knob stands for a
//! thickness and the thicknesses it stops at.
//!
//! Follows IsiX `Modules/IsiXImaging/Sources/ViewerReconstruction/ThickSlabSliderScale.swift`
//! (IsiX 6.0.4). The tick marks along the track (`tickPositions`) are not
//! ported: the slider here has none.

/// A slider scale between `minimum` and `maximum`, linear or exponential.
///
/// The knob's unit interval is separate from the thickness the renderer uses.
/// The exponential curve needs a positive minimum; incomplete bounds fall back
/// to a finite linear or constant range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlabSliderScale {
    pub minimum: f64,
    pub maximum: f64,
    pub exponential: bool,
}

impl SlabSliderScale {
    pub fn new(minimum: f64, maximum: f64, exponential: bool) -> Self {
        let minimum = if minimum.is_finite() { minimum } else { 0.0 };
        let maximum = if maximum.is_finite() { maximum.max(minimum) } else { minimum };
        Self {
            minimum,
            maximum,
            exponential: exponential && minimum > 0.0 && maximum > minimum,
        }
    }

    /// The thick end of a reconstruction's slab, in millimetres: the whole
    /// volume, as the longest side rounded up to a whole millimetre. A volume
    /// whose sides are not known keeps `fallback`.
    #[allow(dead_code)] // ported with the scale; unused while the thick end is fixed (DEVIATIONS.md)
    pub fn volume_maximum(sides: &[f64], fallback: f64) -> f64 {
        let longest = sides
            .iter()
            .copied()
            .filter(|s| s.is_finite() && *s > 0.0)
            .fold(0.0_f64, f64::max);
        if longest > 0.0 { longest.ceil() } else { fallback }
    }

    /// The thickness for a knob position in 0…1.
    pub fn thickness(&self, position: f64) -> f64 {
        if self.maximum <= self.minimum || position.is_nan() || position <= 0.0 {
            return self.minimum;
        }
        if position >= 1.0 {
            return self.maximum;
        }
        if self.exponential {
            let (lo, hi) = (self.minimum.ln(), self.maximum.ln());
            return (lo + position * (hi - lo)).exp().clamp(self.minimum, self.maximum);
        }
        self.minimum + position * (self.maximum - self.minimum)
    }

    /// The knob position in 0…1 for a thickness.
    pub fn position(&self, thickness: f64) -> f64 {
        if self.maximum <= self.minimum || thickness.is_nan() || thickness <= self.minimum {
            return 0.0;
        }
        if thickness >= self.maximum {
            return 1.0;
        }
        if self.exponential {
            let (lo, hi) = (self.minimum.ln(), self.maximum.ln());
            return (thickness.ln() - lo) / (hi - lo);
        }
        (thickness - self.minimum) / (self.maximum - self.minimum)
    }

    /// The thickness the knob stops at for `position`: a whole unit, with the
    /// scale's own ends kept as they are, so the thin end is still the slice
    /// interval. The curve alone gave 1.03, 1.57 or 2.61 mm.
    pub fn whole_thickness(&self, position: f64) -> f64 {
        let raw = self.thickness(position);
        if raw <= self.minimum || raw >= self.maximum {
            return raw;
        }
        raw.round().clamp(self.minimum, self.maximum)
    }
}

/// Two-stage slab-thickness slider scale with a primary stop at `main_stop`
/// (50 mm by default) and discrete extra thick-slab stops extending up to the
/// full volume thickness.
///
/// - Slider `[0.0, split_pos]` maps exponentially from `minimum` to `main_stop`
///   with 1 mm stops for fine everyday control.
/// - Positions within a narrow magnetic detent around `split_pos` snap cleanly
///   to `main_stop` (50 mm).
/// - Slider `(split_pos, 1.0]` steps across clean clinical extra stops
///   (e.g. `75, 100, 125, 150, 200, 250, 300, 400, 500, Full`).
#[derive(Debug, Clone, PartialEq)]
pub struct TwoStageSlabScale {
    pub minimum: f64,
    pub main_stop: f64,
    pub maximum: f64,
    pub split_pos: f64,
    primary: SlabSliderScale,
    extra_stops: Vec<f64>,
}

impl TwoStageSlabScale {
    /// Default primary stop in millimetres.
    pub const DEFAULT_MAIN_STOP: f64 = 50.0;
    /// Default slider position of the main stop (`0.75` = 75% of track).
    pub const DEFAULT_SPLIT_POS: f64 = 0.75;
    /// Half-width of the magnetic detent around `split_pos`.
    const DETENT_HALF: f64 = 0.025;

    pub fn new(minimum: f64, main_stop: f64, volume_maximum: f64) -> Self {
        let min = if minimum.is_finite() && minimum > 0.0 { minimum } else { 0.5 };
        let main = if main_stop.is_finite() { main_stop.max(min) } else { Self::DEFAULT_MAIN_STOP.max(min) };
        let max = if volume_maximum.is_finite() {
            volume_maximum.max(main)
        } else {
            main
        };
        let extra_stops = Self::build_extra_stops(main, max);
        let split_pos = if extra_stops.is_empty() { 1.0 } else { Self::DEFAULT_SPLIT_POS };
        Self {
            minimum: min,
            main_stop: main,
            maximum: max,
            split_pos,
            primary: SlabSliderScale::new(min, main, true),
            extra_stops,
        }
    }

    fn build_extra_stops(main_stop: f64, maximum: f64) -> Vec<f64> {
        if maximum <= main_stop + 1.0 {
            return Vec::new();
        }
        const CANDIDATES: &[f64] = &[75.0, 100.0, 125.0, 150.0, 200.0, 250.0, 300.0, 400.0, 500.0, 750.0, 1000.0];
        let mut stops: Vec<f64> = CANDIDATES
            .iter()
            .copied()
            .filter(|&s| s > main_stop + 5.0 && s < maximum - 10.0)
            .collect();
        let top = maximum.ceil();
        if stops.last().is_none_or(|&last| (top - last).abs() > 1.0) {
            stops.push(top);
        }
        stops
    }

    /// Extra discrete stops strictly above `main_stop` (ending at full volume).
    pub fn extra_stops(&self) -> &[f64] {
        &self.extra_stops
    }

    /// Slider position in `0.0..=1.0` for a given thickness in mm.
    pub fn position(&self, thickness: f64) -> f64 {
        if thickness.is_nan() || thickness <= self.minimum {
            return 0.0;
        }
        if thickness >= self.maximum {
            return 1.0;
        }
        if self.extra_stops.is_empty() || thickness <= self.main_stop {
            return self.primary.position(thickness) * self.split_pos;
        }
        // Piecewise-linear across `main_stop` followed by `extra_stops`.
        let n = self.extra_stops.len();
        let tail = 1.0 - self.split_pos;
        let mut prev = self.main_stop;
        for (idx, &stop) in self.extra_stops.iter().enumerate() {
            if thickness <= stop || idx + 1 == n {
                let frac = ((thickness - prev) / (stop - prev).max(1e-6)).clamp(0.0, 1.0);
                let step = (idx as f64 + frac) / n as f64;
                return (self.split_pos + step * tail).clamp(self.split_pos, 1.0);
            }
            prev = stop;
        }
        1.0
    }

    /// Snapped thickness for a slider knob `position` in `0.0..=1.0`.
    /// Snaps magnetically to `main_stop` near `split_pos` and to `extra_stops`
    /// beyond `split_pos`.
    pub fn thickness_at(&self, position: f64) -> f64 {
        if position.is_nan() || position <= 0.0 {
            return self.minimum;
        }
        if position >= 1.0 {
            return self.maximum;
        }
        if self.extra_stops.is_empty() {
            return self.primary.whole_thickness(position);
        }
        if (position - self.split_pos).abs() <= Self::DETENT_HALF {
            return self.main_stop;
        }
        if position < self.split_pos {
            let norm = (position / (self.split_pos - Self::DETENT_HALF).max(1e-6)).clamp(0.0, 1.0);
            return self.primary.whole_thickness(norm).min(self.main_stop);
        }
        // Extra stops above main_stop.
        let start = self.split_pos + Self::DETENT_HALF;
        let span = (1.0 - start).max(1e-6);
        let t = ((position - start) / span).clamp(0.0, 1.0);
        let idx = ((t * self.extra_stops.len() as f64).floor() as usize)
            .min(self.extra_stops.len() - 1);
        self.extra_stops[idx]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // IsiX: theThickEndIsTheWholeVolume
    #[test]
    fn the_thick_end_is_the_whole_volume() {
        // 512 x 512 pixels of 0.7 mm and 695 slices every 0.5 mm.
        assert_eq!(SlabSliderScale::volume_maximum(&[358.4, 358.4, 347.5], 100.0), 359.0);
        // A long scan is longest along its slices.
        assert_eq!(SlabSliderScale::volume_maximum(&[350.0, 350.0, 1820.25], 100.0), 1821.0);
        // A small volume has a short ruler; one of unknown size keeps the ruler it had.
        assert_eq!(SlabSliderScale::volume_maximum(&[60.2, 60.2, 12.0], 100.0), 61.0);
        assert_eq!(SlabSliderScale::volume_maximum(&[f64::NAN, 0.0, -3.0, f64::INFINITY], 100.0), 100.0);
        assert_eq!(SlabSliderScale::volume_maximum(&[], 100.0), 100.0);
    }

    // IsiX: aScaleWithoutARangeHasNoRuler
    #[test]
    fn a_scale_without_a_range_is_constant() {
        for (minimum, maximum) in [(0.0, 0.0), (3.0, 2.0), (f64::NAN, f64::INFINITY)] {
            let scale = SlabSliderScale::new(minimum, maximum, true);
            assert!(scale.thickness(0.5).is_finite());
            assert_eq!(scale.position(1.0), 0.0);
        }
    }

    // IsiX: theKnobStopsAtWholeUnitsBetweenItsEnds
    #[test]
    fn the_knob_stops_at_whole_units_between_its_ends() {
        for exponential in [false, true] {
            let scale = SlabSliderScale::new(0.6, 347.3, exponential);
            assert_eq!(scale.whole_thickness(0.0), 0.6);
            assert_eq!(scale.whole_thickness(1.0), 347.3);
            let mut last = 0.6;
            for step in 1..1000 {
                let position = step as f64 / 1000.0;
                let stop = scale.whole_thickness(position);
                assert!(stop == 0.6 || stop == 347.3 || stop == stop.round());
                assert!(stop >= last && (stop - scale.thickness(position)).abs() <= 0.5 + 1e-9);
                last = stop;
            }
        }
        assert_eq!(SlabSliderScale::new(0.3, 100.0, true).whole_thickness(0.01), 0.3);
    }

    // IsiX: anExponentialRulerMarksTheStopsNearestToEqualSharesOfTheTrack (the stops themselves)
    #[test]
    fn an_exponential_scale_stops_at_equal_ratios() {
        let scale = SlabSliderScale::new(1.0, 350.0, true);
        let stops: Vec<f64> = (0..=10).map(|i| scale.whole_thickness(i as f64 / 10.0)).collect();
        assert_eq!(stops, [1.0, 2.0, 3.0, 6.0, 10.0, 19.0, 34.0, 60.0, 108.0, 195.0, 350.0]);
    }

    #[test]
    fn position_and_thickness_are_inverse() {
        for exponential in [false, true] {
            let scale = SlabSliderScale::new(0.7, 50.0, exponential);
            for t in [0.7, 1.0, 2.5, 10.0, 33.0, 50.0] {
                assert!((scale.thickness(scale.position(t)) - t).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn two_stage_scale_has_50mm_main_stop_and_extra_stops() {
        let scale = TwoStageSlabScale::new(0.7, 50.0, 360.0);
        assert_eq!(scale.main_stop, 50.0);
        assert_eq!(scale.split_pos, 0.75);
        assert_eq!(scale.extra_stops(), &[75.0, 100.0, 125.0, 150.0, 200.0, 250.0, 300.0, 360.0]);
        // Magnetic detent at 50 mm
        assert_eq!(scale.thickness_at(0.73), 50.0);
        assert_eq!(scale.thickness_at(0.75), 50.0);
        assert_eq!(scale.thickness_at(0.77), 50.0);
        assert!((scale.position(50.0) - 0.75).abs() < 1e-9);
        // Past 50 mm visits extra stops monotonically up to full volume
        assert_eq!(scale.thickness_at(0.78), 75.0);
        assert_eq!(scale.thickness_at(1.0), 360.0);
        let mut last = scale.minimum;
        for step in 0..=200 {
            let t = scale.thickness_at(step as f64 / 200.0);
            assert!(t >= last, "monotonicity violated: {t} < {last} at step {step}");
            last = t;
        }
    }
}
