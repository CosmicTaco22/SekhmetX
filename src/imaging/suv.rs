//! PET Standardized Uptake Value (SUV) parameters, decay correction, conversion,
//! and PET windowing rules.
//!
//! Ported from IsiX (`ThalesMMS/IsiX-DICOM-Viewer-macOS`):
//! - `Modules/IsiXImaging/Sources/SUVParameters.swift`
//! - `Modules/IsiXImaging/Sources/BufferOperations/SUVComputation.swift`
//! - `Modules/IsiXImaging/Sources/BufferOperations/PETSUVConversion.swift`
//! - `Modules/IsiXImaging/Sources/ViewerWindowLevel/PETWindowing.swift`
//! - `Modules/IsiXImaging/Sources/SUVWindowScaling.swift`
//! - `Modules/IsiXImaging/Sources/ViewGeometry/ViewTransform.swift` (SUV & PET window helpers)

/// What a PET object says that an SUV is computed from: the patient's weight,
/// the unit of the pixels, how they were decay corrected, the dose and when it
/// was injected, and when the image was acquired.
#[derive(Debug, Clone, PartialEq)]
pub struct SuvParameters {
    pub patients_weight: f32,
    pub units: Option<String>,
    pub decay_correction: Option<String>,
    pub decay_factor: f32,
    pub radionuclide_total_dose: f32,
    pub halflife: f32,
    /// Injection as DICOM date-time (`YYYYMMDDHHMMSS.FFFFFF[±HHMM]`).
    pub radiopharmaceutical_start_datetime: Option<String>,
    /// Acquisition/scan reference as DICOM date-time (`YYYYMMDDHHMMSS.FFFFFF[±HHMM]`).
    pub acquisition_datetime: Option<String>,
    /// Optional dataset-level `TimezoneOffsetFromUTC (0008,0201)` (e.g. `"+0200"`, `"-0500"`).
    pub timezone_offset_from_utc: Option<String>,
    /// Actual frame duration in seconds (`ActualFrameDuration (0018,1242)` ÷ 1000), used when
    /// `DecayCorrection == "NONE"` so undecayed pixel values are matched to mean frame decay.
    pub frame_duration_secs: f64,
    /// Philips' own SUV scale factor `(7053,1000)`.
    pub philips_factor: f32,
}

impl Default for SuvParameters {
    fn default() -> Self {
        Self {
            patients_weight: 0.0,
            units: None,
            decay_correction: None,
            decay_factor: 1.0,
            radionuclide_total_dose: 0.0,
            halflife: 0.0,
            radiopharmaceutical_start_datetime: None,
            acquisition_datetime: None,
            timezone_offset_from_utc: None,
            frame_duration_secs: 0.0,
            philips_factor: 0.0,
        }
    }
}

impl SuvParameters {
    /// The date and time attributes, in pairs, that the decay is counted to,
    /// by preference: series, acquisition, content or study first.
    #[allow(dead_code)]
    pub fn acquisition_time_priority(field: i32) -> &'static [&'static str] {
        match field {
            0 => &[
                "SeriesDate",
                "SeriesTime",
                "AcquisitionDate",
                "AcquisitionTime",
                "ContentDate",
                "ContentTime",
                "StudyDate",
                "StudyTime",
            ],
            1 => &[
                "AcquisitionDate",
                "AcquisitionTime",
                "SeriesDate",
                "SeriesTime",
                "ContentDate",
                "ContentTime",
                "StudyDate",
                "StudyTime",
            ],
            2 => &[
                "ContentDate",
                "ContentTime",
                "SeriesDate",
                "SeriesTime",
                "AcquisitionDate",
                "AcquisitionTime",
                "StudyDate",
                "StudyTime",
            ],
            3 => &[
                "StudyDate",
                "StudyTime",
                "SeriesDate",
                "SeriesTime",
                "AcquisitionDate",
                "AcquisitionTime",
                "ContentDate",
                "ContentTime",
            ],
            _ => &[],
        }
    }

    /// Computes the PET-to-SUV multiplication factor if all required metadata is valid.
    pub fn compute_factor(&self, is_rgb: bool) -> Option<f64> {
        let dataset_tz = self
            .timezone_offset_from_utc
            .as_deref()
            .and_then(parse_utc_offset_secs);
        let (inj_sec, acq_sec) = match (
            self.radiopharmaceutical_start_datetime.as_deref(),
            self.acquisition_datetime.as_deref(),
        ) {
            (Some(inj), Some(acq)) => match parse_dicom_dt_pair(inj, acq, dataset_tz) {
                Some((i, a)) => (Some(i), Some(a)),
                None => (None, None),
            },
            _ => (None, None),
        };
        let has_times = inj_sec.is_some() && acq_sec.is_some();

        let avail = SuvComputation::availability(
            self.units.as_deref(),
            self.decay_correction.as_deref(),
            self.philips_factor,
            self.decay_factor,
            self.halflife,
            has_times,
            self.radionuclide_total_dose,
            is_rgb,
        );
        if !avail.has_suv {
            return None;
        }

        let (corrected_dose, df_override) = SuvComputation::corrected_dose_with_duration(
            self.decay_correction.as_deref(),
            self.radionuclide_total_dose,
            self.halflife,
            inj_sec,
            acq_sec,
            self.frame_duration_secs,
        );
        let decay_factor = df_override.unwrap_or(self.decay_factor);

        if !PetSuvConversion::can_convert(
            is_rgb,
            self.units.as_deref(),
            self.philips_factor,
            corrected_dose,
            self.patients_weight,
            avail.has_suv,
        ) {
            return None;
        }

        let factor = PetSuvConversion::factor(
            self.units.as_deref(),
            self.philips_factor,
            self.patients_weight,
            corrected_dose,
            decay_factor,
        );
        if factor.is_finite() && factor > 0.0 {
            Some(factor)
        } else {
            None
        }
    }
}

/// Parses a DICOM UTC offset (`+HHMM`, `-HHMM`, or `Z`) into signed seconds east of UTC.
pub fn parse_utc_offset_secs(raw: &str) -> Option<i32> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("Z") {
        return Some(0);
    }
    if s.len() != 5 {
        return None;
    }
    let sign = match s.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hh: i32 = s.get(1..3)?.parse().ok()?;
    let mm: i32 = s.get(3..5)?.parse().ok()?;
    if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
        return None;
    }
    Some(sign * (hh * 3600 + mm * 60))
}

/// Parses a DICOM DT (`YYYYMMDDHHMMSS[.FFFFFF][±HHMM]`) into `(seconds, optional_utc_offset_secs)`.
/// When a UTC offset is present, `seconds` is already converted to UTC (`local - offset`).
pub fn parse_dicom_dt(dt: &str) -> Option<(f64, Option<i32>)> {
    let s = dt.trim();
    if s.len() < 14 {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: i64 = s.get(4..6)?.parse().ok()?;
    let day: i64 = s.get(6..8)?.parse().ok()?;
    let hour: i64 = s.get(8..10)?.parse().ok()?;
    let min: i64 = s.get(10..12)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
    {
        return None;
    }
    let tail = s.get(12..)?;
    let (sec_str, tz_opt) = match tail.find(['+', '-', 'Z', 'z']) {
        Some(idx) => {
            let off = parse_utc_offset_secs(&tail[idx..])?;
            (&tail[..idx], Some(off))
        }
        None => (tail, None),
    };
    let sec: f64 = sec_str.parse().ok()?;
    if !sec.is_finite() || !(0.0..=60.999_999).contains(&sec) {
        return None;
    }

    // Civil days since 1970-01-01 (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = month;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;

    let mut secs = (days * 86_400 + hour * 3_600 + min * 60) as f64 + sec;
    if let Some(off) = tz_opt {
        secs -= off as f64;
    }
    Some((secs, tz_opt))
}

/// Parses a DICOM DT (`YYYYMMDDHHMMSS[.FFFFFF][±HHMM]`) into seconds since Unix epoch,
/// applying any explicit UTC offset.
pub fn parse_dicom_dt_seconds(dt: &str) -> Option<f64> {
    parse_dicom_dt(dt).map(|(secs, _)| secs)
}

/// Parses an injection/acquisition timestamp pair on a consistent clock.
///
/// - If both carry UTC offsets, both are already normalized to UTC.
/// - If neither carries a UTC offset, both share the scanner's local clock.
/// - If only one carries a UTC offset, `dataset_tz_offset_secs` (`TimezoneOffsetFromUTC (0008,0201)`)
///   is applied to the offset-less timestamp; if that tag is absent, returns `None` rather than
///   computing an ambiguous multi-hour offset error.
pub fn parse_dicom_dt_pair(
    inj_dt: &str,
    acq_dt: &str,
    dataset_tz_offset_secs: Option<i32>,
) -> Option<(f64, f64)> {
    let (mut inj, inj_tz) = parse_dicom_dt(inj_dt)?;
    let (mut acq, acq_tz) = parse_dicom_dt(acq_dt)?;
    match (inj_tz, acq_tz) {
        (Some(_), Some(_)) | (None, None) => Some((inj, acq)),
        (Some(_), None) => {
            let off = dataset_tz_offset_secs?;
            acq -= off as f64;
            Some((inj, acq))
        }
        (None, Some(_)) => {
            let off = dataset_tz_offset_secs?;
            inj -= off as f64;
            Some((inj, acq))
        }
    }
}

/// What deciding whether an image has SUV found: whether it has, and whether
/// pixel values are already decay-corrected back to administration (`ADMIN`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuvAvailability {
    pub has_suv: bool,
    pub corrects_dose: bool,
}

/// Whether a PET image's values can be read as SUV, and the injected dose
/// decay-corrected to the acquisition (PS 3.3 C.8.9.1, C.8.9.2).
pub struct SuvComputation;

impl SuvComputation {
    /// Exact mean fraction of initial activity observed during an undecayed frame
    /// of duration `frame_duration_secs`:
    /// `(1 - exp(-lambda * T)) / (lambda * T)`, where `lambda = ln(2) / halflife`.
    /// Returns `1.0` when `frame_duration_secs <= 0` or `halflife_secs <= 0`.
    pub fn frame_mean_decay_fraction(halflife_secs: f64, frame_duration_secs: f64) -> f64 {
        if !halflife_secs.is_finite()
            || !frame_duration_secs.is_finite()
            || halflife_secs <= 0.0
            || frame_duration_secs <= 0.0
        {
            return 1.0;
        }
        let x = std::f64::consts::LN_2 * frame_duration_secs / halflife_secs;
        if x < 1e-9 {
            1.0 - 0.5 * x
        } else {
            -(-x).exp_m1() / x
        }
    }

    /// Backwards-compatible wrapper for zero frame duration.
    #[allow(dead_code)]
    pub fn corrected_dose(
        decay_correction: Option<&str>,
        dose: f32,
        halflife: f32,
        injection_secs: Option<f64>,
        acquisition_secs: Option<f64>,
    ) -> (f32, Option<f32>) {
        Self::corrected_dose_with_duration(
            decay_correction,
            dose,
            halflife,
            injection_secs,
            acquisition_secs,
            0.0,
        )
    }

    /// The dose and optional decay-factor override after decay correction.
    ///
    /// - `ADMIN`: pixel values were already decay-corrected back to injection time,
    ///   so the full injected dose applies with factor `1.0`.
    /// - `NONE`: pixel values were NOT decay-corrected, so each frame measures the
    ///   mean activity over `[t_acq, t_acq + frame_duration]`. The dose therefore
    ///   decays from injection to `t_acq` and is multiplied by
    ///   [`Self::frame_mean_decay_fraction`], with decay-factor override `1.0`.
    /// - `START`: pixel values were decay-corrected to scan start, so the dose decays
    ///   from injection to scan start (`decay_factor` left as provided).
    pub fn corrected_dose_with_duration(
        decay_correction: Option<&str>,
        dose: f32,
        halflife: f32,
        injection_secs: Option<f64>,
        acquisition_secs: Option<f64>,
        frame_duration_secs: f64,
    ) -> (f32, Option<f32>) {
        if let Some("ADMIN") = decay_correction {
            return (dose, Some(1.0));
        }
        let elapsed = -Self::interval(injection_secs, acquisition_secs);
        if decay_correction == Some("NONE") {
            if halflife > 0.0 && elapsed.is_finite() && elapsed >= 0.0 {
                let lambda = std::f64::consts::LN_2 / (halflife as f64);
                let mean_frac =
                    Self::frame_mean_decay_fraction(halflife as f64, frame_duration_secs);
                let eff_dose = (dose as f64) * (-lambda * elapsed).exp() * mean_frac;
                return (eff_dose as f32, Some(1.0));
            }
            return (0.0, Some(1.0));
        }
        let elapsed_f32 = elapsed as f32;
        if halflife > 0.0 && elapsed_f32 > 0.0 {
            let exp_arg = (-elapsed_f32 * 2.0_f32.ln() / halflife) as f64;
            return (((dose as f64) * exp_arg.exp()) as f32, None);
        }
        (0.0, None)
    }

    /// An image has SUV when its values are activity concentrations (`BQML`, or
    /// Philips `CNTS` with a scale factor), its decay correction is one SUV can
    /// handle (`START`, `ADMIN`, or `NONE`), it has a valid dose/times, and it is not colour.
    #[allow(clippy::too_many_arguments)]
    pub fn availability(
        units: Option<&str>,
        decay_correction: Option<&str>,
        philips_factor: f32,
        decay_factor: f32,
        halflife: f32,
        has_injection_and_acquisition: bool,
        dose: f32,
        is_rgb: bool,
    ) -> SuvAvailability {
        let none = SuvAvailability {
            has_suv: false,
            corrects_dose: false,
        };
        if !matches!(units, Some("BQML") | Some("CNTS")) {
            return none;
        }
        if units == Some("CNTS") {
            if philips_factor <= 0.0 || !philips_factor.is_finite() {
                return none;
            }
            // Philips' private SUV scale factor (7053,1000) directly maps CNTS -> SUV.
            return SuvAvailability {
                has_suv: !is_rgb,
                corrects_dose: false,
            };
        }
        let Some(dc) = decay_correction else {
            return none;
        };
        if !matches!(dc, "START" | "NONE" | "ADMIN") {
            return none;
        }
        let is_admin = dc == "ADMIN";
        if !is_admin && (halflife <= 0.0 || !has_injection_and_acquisition) {
            return none;
        }
        if dc == "START" && decay_factor == 0.0 {
            return none;
        }
        SuvAvailability {
            has_suv: dose > 0.0 && !is_rgb,
            corrects_dose: is_admin,
        }
    }

    /// The factor that converts the image's values to SUV, once they have been
    /// converted; one before.
    #[allow(dead_code)]
    pub fn applied_factor(converted: bool, factor: f32) -> f32 {
        if converted { factor } else { 1.0 }
    }

    /// `-[date timeIntervalSinceDate: other]` as Objective-C answered it: zero
    /// when `date` is `None`, and measured from 0 when `other` is `None`.
    pub fn interval(date: Option<f64>, since_other: Option<f64>) -> f64 {
        let Some(d) = date else {
            return 0.0;
        };
        d - since_other.unwrap_or(0.0)
    }
}

/// The conversion of PET values to SUV (standardized uptake values) of the 2D viewer.
pub struct PetSuvConversion;

impl PetSuvConversion {
    /// Whether the values of the current slice allow a conversion: grey pixels,
    /// Philips counts with their factor or a positive corrected dose and weight,
    /// and SUV values at all.
    pub fn can_convert(
        is_rgb: bool,
        units: Option<&str>,
        philips_factor: f32,
        radionuclide_total_dose_corrected: f32,
        patients_weight: f32,
        has_suv: bool,
    ) -> bool {
        if is_rgb {
            return false;
        }
        if !(units == Some("CNTS") && philips_factor != 0.0) {
            if radionuclide_total_dose_corrected <= 0.0 {
                return false;
            }
            if patients_weight <= 0.0 {
                return false;
            }
        }
        has_suv
    }

    /// The factor that turns the values of a slice into SUV: the Philips factor
    /// of counts (`"CNTS"`), otherwise `weight (kg) * 1000 / (corrected_dose * decay_factor)`,
    /// the dose times the decay in float.
    pub fn factor(
        units: Option<&str>,
        philips_factor: f32,
        patients_weight: f32,
        radionuclide_total_dose_corrected: f32,
        decay_factor: f32,
    ) -> f64 {
        if units == Some("CNTS") {
            return philips_factor as f64;
        }
        (patients_weight as f64) * 1000.0
            / ((radionuclide_total_dose_corrected * decay_factor) as f64)
    }

    /// Multiplies the `count` floats in `pixels` by `factor`.
    #[allow(dead_code)]
    pub fn scale(pixels: &mut [f32], count: isize, factor: f32) {
        if count <= 0 {
            return;
        }
        let n = (count as usize).min(pixels.len());
        for p in &mut pixels[..n] {
            *p *= factor;
        }
    }
}

/// `ViewTransform.window(from:to:)` in IsiX.
#[allow(dead_code)]
pub fn window_from_range(from: f32, to: f32) -> (f32, f32) {
    let width = to - from;
    let level = ((from as f64) + (width as f64) / 2.0) as f32;
    (width, level)
}

/// `ViewTransform.percentOfMaximum(_:_:)` in IsiX.
#[allow(dead_code)]
pub fn percent_of_maximum(maximum: f32, percent: f32) -> f32 {
    (((maximum * percent) as f64) / 100.0) as f32
}

/// `ViewTransform.suv(_:weight:dose:decay:)` in IsiX.
#[allow(dead_code)]
pub fn suv_value(value: f32, weight: f32, dose: f32, decay: f32) -> f32 {
    value * weight * 1000.0 / (dose * decay)
}

/// The window a PET-like image (`PT`, or `NM` when preferred) opens with.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PetWindowing {
    Stored,
    PercentOfMaximum { from: f32, to: f32 },
    Suv { from: f32, to: f32 },
    Unchanged,
}

#[allow(dead_code)]
impl PetWindowing {
    pub fn from_mode(mode: i32, percent_from: f32, percent_to: f32, suv_from: f32, suv_to: f32) -> Self {
        match mode {
            0 => Self::Stored,
            1 => Self::PercentOfMaximum {
                from: percent_from,
                to: percent_to,
            },
            2 => Self::Suv {
                from: suv_from,
                to: suv_to,
            },
            _ => Self::Unchanged,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn restored<F: FnOnce() -> Option<f32>>(
        self,
        stored: (f32, f32),
        current: (f32, f32),
        pet_like: bool,
        suv_converted: bool,
        series_maximum: f32,
        image_only: bool,
        suv_factor: F,
    ) -> Option<(f32, f32)> {
        let (wl, ww) = stored;
        if ww != 0.0 || wl != 0.0 {
            if ww == 0.0 {
                return None;
            }
            if !pet_like {
                return Some((wl, ww));
            }
            return match self {
                Self::Stored => {
                    if !suv_converted {
                        Some((wl, ww))
                    } else if let Some(factor) = suv_factor() {
                        Some((wl * factor, ww * factor))
                    } else {
                        Some(current)
                    }
                }
                Self::PercentOfMaximum { from, to } => {
                    let lo = percent_of_maximum(series_maximum, from);
                    let hi = percent_of_maximum(series_maximum, to);
                    if hi - lo == 0.0 {
                        Some(current)
                    } else {
                        let (w, l) = window_from_range(lo, hi);
                        Some((l, w))
                    }
                }
                Self::Suv { from, to } => {
                    if !suv_converted {
                        Some((wl, ww))
                    } else if to - from == 0.0 {
                        Some(current)
                    } else {
                        let (w, l) = window_from_range(from, to);
                        Some((l, w))
                    }
                }
                Self::Unchanged => Some(current),
            };
        }
        if image_only || !pet_like {
            return None;
        }
        match self {
            Self::PercentOfMaximum { from, to } => {
                let (w, l) = window_from_range(
                    percent_of_maximum(series_maximum, from),
                    percent_of_maximum(series_maximum, to),
                );
                Some((l, w))
            }
            Self::Suv { from, to } if suv_converted => {
                let (w, l) = window_from_range(from, to);
                Some((l, w))
            }
            Self::Stored | Self::Suv { .. } | Self::Unchanged => Some((wl, ww)),
        }
    }
}

/// Patient biological sex for lean body mass (LBM / SUL) equations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PatientSexForLbm {
    #[default]
    Male,
    Female,
}

/// SUV normalization convention (PERCIST 1.0 / EANM guidelines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SuvNormalization {
    /// Standard body-weight SUV (`SUVbw`).
    #[default]
    BodyWeight,
    /// Lean body mass SUV (`SUL`, Janmahasatian et al. *Clin Pharmacokinet* 2005; PERCIST 1.0 preferred).
    LeanBodyMassJanmahasatian,
    /// Lean body mass SUV (`SUL`, James 1976 classic formula).
    LeanBodyMassJames,
    /// Blood-glucose-normalized SUV (`SUVglc = SUVbw × (glucose_mg_dl / 100.0)`).
    GlucoseCorrected,
}

impl SuvNormalization {
    pub const ALL: [Self; 4] = [
        Self::BodyWeight,
        Self::LeanBodyMassJanmahasatian,
        Self::LeanBodyMassJames,
        Self::GlucoseCorrected,
    ];

    pub fn short_label(self) -> &'static str {
        match self {
            Self::BodyWeight => "SUVbw",
            Self::LeanBodyMassJanmahasatian => "SUL (Janmahasatian)",
            Self::LeanBodyMassJames => "SUL (James)",
            Self::GlucoseCorrected => "SUVglc",
        }
    }

    pub fn unit_code(self) -> &'static str {
        match self {
            Self::BodyWeight => "SUVbw",
            Self::LeanBodyMassJanmahasatian | Self::LeanBodyMassJames => "SUL",
            Self::GlucoseCorrected => "SUVglc",
        }
    }
}

/// Estimates Lean Body Mass (kg) from body weight (kg), height (cm), and sex.
///
/// - Janmahasatian et al. (*Clin Pharmacokinet* 2005; 44:1051–1065; recommended by PERCIST / QIBA):
///   - Male: `LBM = 9270 * W / (6680 + 216 * BMI)`
///   - Female: `LBM = 9270 * W / (8780 + 244 * BMI)`
/// - James (1976):
///   - Male: `LBM = 1.10 * W - 120 * (W / H_cm)^2`
///   - Female: `LBM = 1.07 * W - 148 * (W / H_cm)^2`
pub fn lean_body_mass_kg(
    weight_kg: f64,
    height_cm: f64,
    sex: PatientSexForLbm,
    janmahasatian: bool,
) -> Option<f64> {
    if !weight_kg.is_finite() || !height_cm.is_finite() || weight_kg <= 0.0 || height_cm < 50.0 {
        return None;
    }
    let h_m = height_cm / 100.0;
    let bmi = weight_kg / (h_m * h_m);
    let lbm = if janmahasatian {
        match sex {
            PatientSexForLbm::Male => (9270.0 * weight_kg) / (6680.0 + 216.0 * bmi),
            PatientSexForLbm::Female => (9270.0 * weight_kg) / (8780.0 + 244.0 * bmi),
        }
    } else {
        let ratio = weight_kg / height_cm;
        match sex {
            PatientSexForLbm::Male => 1.10 * weight_kg - 120.0 * ratio * ratio,
            PatientSexForLbm::Female => 1.07 * weight_kg - 148.0 * ratio * ratio,
        }
    };
    if lbm.is_finite() && lbm > 0.0 {
        Some(lbm.min(weight_kg))
    } else {
        None
    }
}

/// Returns the multiplicative factor converting standard `SUVbw` into the chosen `SuvNormalization`.
///
/// - `BodyWeight` -> `1.0`
/// - `LeanBodyMass*` -> `LBM / weight_kg`
/// - `GlucoseCorrected` -> `glucose_mg_dl / 100.0` (standard 100 mg/dL reference)
pub fn suv_normalization_multiplier(
    mode: SuvNormalization,
    weight_kg: f64,
    height_cm: f64,
    sex: PatientSexForLbm,
    glucose_mg_dl: f64,
) -> Option<f64> {
    match mode {
        SuvNormalization::BodyWeight => Some(1.0),
        SuvNormalization::LeanBodyMassJanmahasatian => {
            let lbm = lean_body_mass_kg(weight_kg, height_cm, sex, true)?;
            Some(lbm / weight_kg)
        }
        SuvNormalization::LeanBodyMassJames => {
            let lbm = lean_body_mass_kg(weight_kg, height_cm, sex, false)?;
            Some(lbm / weight_kg)
        }
        SuvNormalization::GlucoseCorrected => {
            if glucose_mg_dl.is_finite() && glucose_mg_dl > 20.0 {
                Some(glucose_mg_dl / 100.0)
            } else {
                None
            }
        }
    }
}

/// What the view's window becomes after converting a PET series to SUV.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SuvViewWindow {
    Unchanged,
    FromSeries,
    Window { level: f32, width: f32 },
}

/// The choice of the SUV sheet (`SUVCONVERSION` preference).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuvSheetConversion {
    LeaveValues = 0,
    ConvertPixels = 1,
    DisplaySuv = 2,
}

#[allow(dead_code)]
impl SuvSheetConversion {
    pub fn from_raw(raw: i32) -> Option<Self> {
        match raw {
            0 => Some(Self::LeaveValues),
            1 => Some(Self::ConvertPixels),
            2 => Some(Self::DisplaySuv),
            _ => None,
        }
    }
}

/// What converting a PET series to SUV does to its windows (`SUVWindowScaling.swift`).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SuvWindowScaling {
    pub factor: f64,
    pub rescales_view: bool,
}

#[allow(dead_code)]
impl SuvWindowScaling {
    pub fn new(current_slice_factor: Option<f64>) -> Self {
        Self {
            factor: current_slice_factor.unwrap_or(1.0),
            rescales_view: current_slice_factor.is_some(),
        }
    }

    pub fn scaled(self, value: f32) -> f32 {
        ((value as f64) * self.factor) as f32
    }

    pub fn view_window(self, current: (f32, f32), windowing: PetWindowing) -> SuvViewWindow {
        if !self.rescales_view {
            return SuvViewWindow::Unchanged;
        }
        if windowing != PetWindowing::Stored {
            return SuvViewWindow::FromSeries;
        }
        SuvViewWindow::Window {
            level: self.scaled(current.0),
            width: self.scaled(current.1),
        }
    }

    pub fn becquerels(megabecquerels: f32) -> f32 {
        ((megabecquerels as f64) * 1_000_000.0) as f32
    }

    pub fn megabecquerels_text(becquerels: f32) -> String {
        format!("{:.3}", (becquerels as f64) / 1_000_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pet_suv_conversion_convertible_values() {
        assert!(PetSuvConversion::can_convert(false, Some("BQML"), 0.0, 3e8, 70.0, true));
        assert!(!PetSuvConversion::can_convert(true, Some("BQML"), 0.0, 3e8, 70.0, true));
        assert!(!PetSuvConversion::can_convert(false, Some("BQML"), 0.0, 0.0, 70.0, true));
        assert!(!PetSuvConversion::can_convert(false, None, 0.0, 3e8, -1.0, true));
        assert!(!PetSuvConversion::can_convert(false, Some("BQML"), 0.0, 3e8, 70.0, false));
        // Philips counts with their factor need neither dose nor weight.
        assert!(PetSuvConversion::can_convert(false, Some("CNTS"), 0.5, 0.0, 0.0, true));
        assert!(!PetSuvConversion::can_convert(false, Some("CNTS"), 0.0, 0.0, 70.0, true));
    }

    #[test]
    fn pet_suv_conversion_factor_multiplies_dose_and_decay_in_float() {
        let dose: f32 = 3.1e8;
        let decay: f32 = 1.0625;
        assert_eq!(
            PetSuvConversion::factor(Some("BQML"), 9.0, 70.5, dose, decay),
            70.5_f64 * 1000.0 / ((dose * decay) as f64)
        );
        assert_eq!(
            PetSuvConversion::factor(Some("CNTS"), 0.00125, 70.5, dose, decay),
            0.00125_f32 as f64
        );
    }

    #[test]
    fn pet_suv_conversion_scales_every_pixel() {
        let mut pixels = vec![1.0_f32, -2.5, 3.0];
        PetSuvConversion::scale(&mut pixels, 2, 1.5);
        assert_eq!(pixels, vec![1.5, -3.75, 3.0]);
        PetSuvConversion::scale(&mut pixels, -1, 2.0);
        assert_eq!(pixels, vec![1.5, -3.75, 3.0]);
    }

    #[test]
    fn suv_window_scaling_already_in_suv_leaves_every_window() {
        let scaling = SuvWindowScaling::new(None);
        assert_eq!(scaling.factor, 1.0);
        assert!(!scaling.rescales_view);
        assert_eq!(scaling.scaled(123.456).to_bits(), 123.456_f32.to_bits());
        assert_eq!(
            scaling.view_window((40.0, 400.0), PetWindowing::Stored),
            SuvViewWindow::Unchanged
        );
        assert_eq!(
            scaling.view_window((40.0, 400.0), PetWindowing::Suv { from: 0.0, to: 6.0 }),
            SuvViewWindow::Unchanged
        );
    }

    #[test]
    fn suv_window_scaling_sheet_conversion_and_doses() {
        assert_eq!(SuvSheetConversion::from_raw(0), Some(SuvSheetConversion::LeaveValues));
        assert_eq!(SuvSheetConversion::from_raw(1), Some(SuvSheetConversion::ConvertPixels));
        assert_eq!(SuvSheetConversion::from_raw(2), Some(SuvSheetConversion::DisplaySuv));
        assert_eq!(SuvSheetConversion::from_raw(3), None);
        assert_eq!(SuvSheetConversion::from_raw(-1), None);

        assert_eq!(
            SuvWindowScaling::becquerels(370.0).to_bits(),
            ((370.0_f64 * 1_000_000.0) as f32).to_bits()
        );
        assert_eq!(SuvWindowScaling::megabecquerels_text(370_000_000.0), "370.000");
        assert_eq!(SuvWindowScaling::megabecquerels_text(0.0), "0.000");
    }

    #[test]
    fn suv_window_scaling_matches_former_viewer_conversion() {
        let factors: [f64; 8] = [0.0, 1.0, 0.000_123_4, 0.5, 1.0 / 3.0, 7.25, 1e-7, 1e6];
        for mode in -1..=4 {
            for converted in [false, true] {
                for &factor in &factors {
                    let scaling = SuvWindowScaling::new(if converted { None } else { Some(factor) });
                    let windowing = PetWindowing::from_mode(mode, 10.0, 90.0, 0.0, 6.0);
                    let cwl = 2500.0_f32;
                    let cww = 5000.0_f32;
                    let vw = scaling.view_window((cwl, cww), windowing);
                    if converted {
                        assert_eq!(vw, SuvViewWindow::Unchanged);
                    } else if mode != 0 {
                        assert_eq!(vw, SuvViewWindow::FromSeries);
                    } else {
                        assert_eq!(
                            vw,
                            SuvViewWindow::Window {
                                level: ((cwl as f64) * factor) as f32,
                                width: ((cww as f64) * factor) as f32,
                            }
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn suv_parameters_fdg_decay_and_factor() {
        // Typical F-18 FDG PET: 370 MBq injected at 09:00:00, acquired at 10:00:00 (3600 s elapsed),
        // half-life 6586.2 s, 70 kg patient, DecayCorrection = START, Units = BQML.
        let params = SuvParameters {
            patients_weight: 70.0,
            units: Some("BQML".to_string()),
            decay_correction: Some("START".to_string()),
            decay_factor: 1.0,
            radionuclide_total_dose: 370_000_000.0,
            halflife: 6586.2,
            radiopharmaceutical_start_datetime: Some("20261118090000.000000".to_string()),
            acquisition_datetime: Some("20261118100000.000000".to_string()),
            ..Default::default()
        };
        let factor = params.compute_factor(false).expect("valid FDG SUV factor");
        // Decayed dose = 370e6 * exp(-3600 * ln(2) / 6586.2) ≈ 253.40e6 Bq
        // Factor = 70 * 1000 / 253.40e6 ≈ 0.00027624
        assert!((factor - 0.00027624).abs() < 1e-6, "got {factor}");
    }

    #[test]
    fn suv_parameters_admin_decay_needs_no_times() {
        let params = SuvParameters {
            patients_weight: 80.0,
            units: Some("BQML".to_string()),
            decay_correction: Some("ADMIN".to_string()),
            decay_factor: 1.0,
            radionuclide_total_dose: 400_000_000.0,
            halflife: 6586.2,
            ..Default::default()
        };
        let factor = params.compute_factor(false).expect("ADMIN SUV factor");
        assert!((factor - 80_000.0 / 400_000_000.0).abs() < 1e-9);
    }

    #[test]
    fn suv_decay_correction_none_decays_to_acquisition_and_frame_duration() {
        // 70 kg patient, 370 MBq F-18 (T1/2 = 6586.2 s), 1 hour elapsed (3600 s).
        // True concentration at 1h for SUV=1.0 is (370e6 / 70000) * 2^(-3600/6586.2) ≈ 3619.99 Bq/mL.
        let conc_1h = (370_000_000.0 / 70_000.0) * (-3600.0 * std::f64::consts::LN_2 / 6586.2).exp();
        let params = SuvParameters {
            patients_weight: 70.0,
            units: Some("BQML".to_string()),
            decay_correction: Some("NONE".to_string()),
            decay_factor: 1.0,
            radionuclide_total_dose: 370_000_000.0,
            halflife: 6586.2,
            radiopharmaceutical_start_datetime: Some("20261118090000".to_string()),
            acquisition_datetime: Some("20261118100000".to_string()),
            frame_duration_secs: 0.0,
            ..Default::default()
        };
        let f_none = params.compute_factor(false).expect("NONE SUV factor");
        assert!((conc_1h * f_none - 1.0).abs() < 1e-4, "SUV={}", conc_1h * f_none);

        // Over a frame equal to 1 half-life, mean observed activity is 1/(2 ln 2) ≈ 0.7213475 of start.
        let mean_frac = SuvComputation::frame_mean_decay_fraction(6586.2, 6586.2);
        assert!((mean_frac - 0.5 / std::f64::consts::LN_2).abs() < 1e-7);
        let mut p_dur = params.clone();
        p_dur.frame_duration_secs = 6586.2;
        let f_dur = p_dur.compute_factor(false).expect("NONE + frame duration");
        assert!((conc_1h * mean_frac * f_dur - 1.0).abs() < 1e-4);

        // Missing half-life or inverted acquisition time -> None for BQML NONE.
        let mut bad_hl = params.clone();
        bad_hl.halflife = 0.0;
        assert!(bad_hl.compute_factor(false).is_none());
        let mut bad_time = params;
        bad_time.acquisition_datetime = Some("20261118080000".to_string());
        assert!(bad_time.compute_factor(false).is_none());

        // Philips CNTS with explicit scale factor still works regardless of decay times.
        let philips = SuvParameters {
            units: Some("CNTS".to_string()),
            decay_correction: Some("NONE".to_string()),
            philips_factor: 0.25,
            ..Default::default()
        };
        assert_eq!(philips.compute_factor(false), Some(0.25));
    }

    #[test]
    fn suv_respects_utc_offsets_and_rejects_ambiguous_mixed_clocks() {
        // 09:00:00+0200 == 07:00:00 UTC; 08:00:00+0000 == 08:00:00 UTC -> exactly 3600 s elapsed!
        let mut params = SuvParameters {
            patients_weight: 70.0,
            units: Some("BQML".to_string()),
            decay_correction: Some("START".to_string()),
            decay_factor: 1.0,
            radionuclide_total_dose: 370_000_000.0,
            halflife: 6586.2,
            radiopharmaceutical_start_datetime: Some("20261118090000+0200".to_string()),
            acquisition_datetime: Some("20261118080000+0000".to_string()),
            ..Default::default()
        };
        let f_both_tz = params.compute_factor(false).expect("both UTC offsets");
        assert!((f_both_tz - 0.00027624).abs() < 1e-6, "got {f_both_tz}");

        // Injection has +0200, acquisition has NO offset, and dataset TimezoneOffsetFromUTC is missing -> reject!
        params.acquisition_datetime = Some("20261118100000".to_string());
        assert!(params.compute_factor(false).is_none());

        // Supplying dataset TimezoneOffsetFromUTC = +0200 resolves acquisition as 10:00:00+0200 (1h after 09:00:00+0200).
        params.timezone_offset_from_utc = Some("+0200".to_string());
        let f_dataset_tz = params.compute_factor(false).expect("dataset UTC offset");
        assert!((f_dataset_tz - 0.00027624).abs() < 1e-6, "got {f_dataset_tz}");
    }

    #[test]
    fn sul_janmahasatian_james_and_glucose_correction_match_published_formulas() {
        // 80 kg, 180 cm male: BMI = 80 / 3.24 = 24.69136
        // Janmahasatian LBM = 9270 * 80 / (6680 + 216 * 24.69136) = 741600 / 12013.33 = 61.7314 kg
        let lbm_m = lean_body_mass_kg(80.0, 180.0, PatientSexForLbm::Male, true).unwrap();
        assert!((lbm_m - 61.7314).abs() < 0.02, "male Janmahasatian LBM={lbm_m}");
        let mul_sul = suv_normalization_multiplier(
            SuvNormalization::LeanBodyMassJanmahasatian,
            80.0,
            180.0,
            PatientSexForLbm::Male,
            100.0,
        )
        .unwrap();
        assert!((mul_sul - lbm_m / 80.0).abs() < 1e-6);

        // 65 kg, 165 cm female: James LBM = 1.07*65 - 148*(65/165)^2 = 69.55 - 22.971 = 46.579 kg
        let lbm_f = lean_body_mass_kg(65.0, 165.0, PatientSexForLbm::Female, false).unwrap();
        assert!((lbm_f - 46.579).abs() < 0.05, "female James LBM={lbm_f}");

        // Glucose 135 mg/dL -> SUVglc = SUVbw * 1.35
        let mul_glc = suv_normalization_multiplier(
            SuvNormalization::GlucoseCorrected,
            80.0,
            180.0,
            PatientSexForLbm::Male,
            135.0,
        )
        .unwrap();
        assert!((mul_glc - 1.35).abs() < 1e-9);
    }
}
