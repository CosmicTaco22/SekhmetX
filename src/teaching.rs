// SPDX-License-Identifier: LGPL-3.0-only
//! Teaching copies: one case's date shift and UIDs, and its register.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only):
//! `crates/ruthos-dicom/src/deid/dates.rs` (`DateShift`, `parse_da`, tests),
//! `crates/ruthos-dicom/src/deid/uid.rs` (`derive_uid`, tests) and
//! `crates/ruthos-core/src/teaching.rs` (`TeachingCase`, `random_offset_days`,
//! `valid_label`, `suggest_reference`). This file stays under Ruthos's licence.
//!
//! One offset per case is subtracted from every date, including the birth
//! date, so ages and intervals survive while calendar dates become
//! fictitious; times of day are kept. With "keep the season" the offset is a
//! whole number of years, so day and month stay real. Each original UID maps
//! to `2.25.<first 128 bits of HMAC-SHA256(case secret, UID)>`: stable within
//! a case, so a corrected re-export replaces the earlier copy, unrelated
//! across cases, and irreversible without the secret, which never leaves the
//! library.
//!
//! Differences from Ruthos (see `DEVIATIONS.md`): the date arithmetic is
//! written here (Ruthos uses the chrono crate) and HMAC is built on the sha2
//! crate (Ruthos uses the hmac crate); Ruthos's fixed test vectors pin both.
//! Animal names for veterinary cases are left out.

use sha2::{Digest, Sha256};

/// A case's date shift (Ruthos `DateShift`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateShift {
    /// Days subtracted from every date (positive).
    pub offset_days: i64,
    /// Shift by whole years only, keeping the day and month.
    pub preserve_season: bool,
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
pub(crate) fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day count since 1970-01-01.
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// The first eight digits of a DA value as a valid date (Ruthos `parse_da`).
pub fn parse_da(s: &str) -> Option<(i64, u32, u32)> {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).take(8).collect();
    if digits.len() != 8 {
        return None;
    }
    let (y, m, d) = (digits[..4].parse::<i64>().ok()?, digits[4..6].parse::<u32>().ok()?, digits[6..].parse::<u32>().ok()?);
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then_some((y, m, d))
}

impl DateShift {
    pub fn new(offset_days: i64, preserve_season: bool) -> Self {
        Self { offset_days: offset_days.abs().max(1), preserve_season }
    }

    /// Years subtracted when keeping the season: at least one.
    pub fn years(&self) -> i64 {
        (self.offset_days / 365).max(1)
    }

    /// Shift a DA value (`YYYYMMDD`). Values that are not a date come back
    /// as `None` and must not be copied.
    pub fn shift(&self, da: &str) -> Option<String> {
        let (y, m, d) = parse_da(da)?;
        let (y, m, d) = if self.preserve_season {
            // Whole months back, the day clamped to the month (29 Feb → 28 Feb).
            let ny = y - self.years();
            (ny, m, d.min(days_in_month(ny, m)))
        } else {
            civil_from_days(days_from_civil(y, m, d) - self.offset_days)
        };
        (y >= 0).then(|| format!("{y:04}{m:02}{d:02}"))
    }

    /// Shift the date part of a DT value (`YYYYMMDDHHMMSS.FFFFFF&ZZXX`),
    /// keeping the time and dropping any timezone suffix.
    pub fn shift_dt(&self, dt: &str) -> Option<String> {
        let dt = dt.trim();
        // A value from a file need not be ASCII, so byte 8 need not be a
        // character boundary.
        let date = self.shift(dt.get(..8)?)?;
        let rest = dt.get(8..)?;
        let rest = match rest.find(['+', '-']) {
            Some(i) => &rest[..i],
            None => rest,
        };
        Some(format!("{date}{rest}"))
    }
}

/// HMAC-SHA256 (RFC 2104) on the sha2 crate.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let pad = |b: u8| k.map(|x| x ^ b);
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(message).finalize();
    Sha256::new().chain_update(pad(0x5c)).chain_update(inner).finalize().into()
}

/// The teaching-copy UID for `original` under a case secret (Ruthos `derive_uid`).
pub fn derive_uid(secret: &[u8; 32], original: &str) -> String {
    let original = original.trim_end_matches('\0').trim();
    let digest = hmac_sha256(secret, original.as_bytes());
    let mut first = [0u8; 16];
    first.copy_from_slice(&digest[..16]);
    format!("2.25.{}", u128::from_be_bytes(first))
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    if getrandom::fill(&mut b).is_err() {
        // No system randomness: mix the clock and the process's hash keys.
        use std::hash::{BuildHasher, Hasher};
        for (i, chunk) in b.chunks_mut(8).enumerate() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(i);
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
            chunk.copy_from_slice(&h.finish().to_le_bytes()[..chunk.len()]);
        }
    }
    b
}

/// A new case's secret.
pub fn random_secret() -> [u8; 32] {
    random_bytes::<32>()
}

/// A random offset: 365 to 3650 days, or whole years when keeping the season
/// (Ruthos `random_offset_days`).
pub fn random_offset_days(preserve_season: bool) -> i64 {
    let r = u64::from_le_bytes(random_bytes::<8>());
    if preserve_season {
        365 * (1 + (r % 10) as i64)
    } else {
        365 + (r % (3650 - 365 + 1)) as i64
    }
}

/// Characters allowed in a teaching name or reference (Ruthos `valid_label`).
pub fn valid_label(s: &str, allow_caret: bool) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= 64
        && s.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '\'' || (allow_caret && c == '^'))
}

/// The suggested reference and name for case number `n`.
pub fn suggest_reference(year: &str, n: u64) -> (String, String) {
    (format!("TEACH-{year}-{n:04}"), format!("CASE^{n:04}"))
}

/// A row of the register (Ruthos `TeachingCase`).
#[derive(Debug, Clone, PartialEq)]
pub struct TeachingCase {
    pub id: i64,
    pub reference: String,
    pub name: String,
    pub title: String,
    pub secret: [u8; 32],
    pub offset_days: i64,
    pub preserve_season: bool,
    /// Source studies (Study Instance UIDs): the only link back, kept in the library.
    pub studies: Vec<String>,
}

impl TeachingCase {
    pub fn shift(&self) -> DateShift {
        DateShift::new(self.offset_days, self.preserve_season)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days_between(a: &str, b: &str) -> i64 {
        let (pa, pb) = (parse_da(a).unwrap(), parse_da(b).unwrap());
        days_from_civil(pb.0, pb.1, pb.2) - days_from_civil(pa.0, pa.1, pa.2)
    }

    /// Ruthos `shifts_by_days_and_keeps_intervals`.
    #[test]
    fn shifts_by_days_and_keeps_intervals() {
        let d = DateShift::new(400, false);
        let a = d.shift("20240310").unwrap();
        let b = d.shift("20240410").unwrap();
        assert_eq!(days_between(&a, &b), 31);
        assert_ne!(a, "20240310");
        assert_eq!(days_between(&a, "20240310"), 400);
    }

    /// Ruthos `preserve_season_keeps_day_and_month`.
    #[test]
    fn preserve_season_keeps_day_and_month() {
        let d = DateShift::new(1000, true);
        assert_eq!(d.years(), 2);
        assert_eq!(d.shift("20240310").unwrap(), "20220310");
        assert_eq!(d.shift("20240229").unwrap(), "20220228", "clamped as chrono does");
    }

    /// Ruthos `datetime_keeps_time_and_drops_zone`.
    #[test]
    fn datetime_keeps_time_and_drops_zone() {
        let d = DateShift::new(365, false);
        assert_eq!(d.shift_dt("20240310121530.000000+0100").unwrap(), "20230311121530.000000");
    }

    #[test]
    fn not_a_date_is_not_copied() {
        let d = DateShift::new(400, false);
        assert!(d.shift("garbage").is_none());
        assert!(d.shift("20241332").is_none());
        assert!(d.shift("20230229").is_none());
        for (y, m, dd) in [(1900, 3, 1), (2000, 2, 29), (2024, 12, 31), (1970, 1, 1)] {
            assert_eq!(civil_from_days(days_from_civil(y, m, dd)), (y, m, dd));
        }
    }

    /// Ruthos `stable_within_a_secret_and_distinct_across_secrets`.
    #[test]
    fn stable_within_a_secret_and_distinct_across_secrets() {
        let (a, b) = ([7u8; 32], [9u8; 32]);
        let u1 = derive_uid(&a, "1.2.840.113619.2.1");
        assert_eq!(u1, derive_uid(&a, "1.2.840.113619.2.1"));
        assert_ne!(u1, derive_uid(&b, "1.2.840.113619.2.1"));
        assert_ne!(u1, derive_uid(&a, "1.2.840.113619.2.2"));
        assert!(u1.starts_with("2.25.") && u1.len() <= 64 && u1[5..].chars().all(|c| c.is_ascii_digit()), "{u1}");
    }

    /// Ruthos `matches_an_independent_hmac_sha256`: a fixed vector computed
    /// with Python's hmac and hashlib, so this HMAC gives Ruthos's UIDs.
    #[test]
    fn matches_an_independent_hmac_sha256() {
        let mut secret = [0u8; 32];
        for (i, b) in secret.iter_mut().enumerate() {
            *b = i as u8;
        }
        assert_eq!(
            derive_uid(&secret, "1.2.840.113619.2.55.3.604688119.971.1234567890.123"),
            "2.25.112631843393072956509169126607165593597"
        );
    }

    #[test]
    fn offsets_and_labels() {
        for _ in 0..50 {
            let d = random_offset_days(false);
            assert!((365..=3650).contains(&d));
            assert_eq!(random_offset_days(true) % 365, 0);
        }
        assert_ne!(random_secret(), random_secret());
        assert!(valid_label("CASE^0001", true) && !valid_label("CASE^0001", false));
        assert!(!valid_label("A/B", true) && !valid_label("  ", false));
        assert_eq!(suggest_reference("2026", 7), ("TEACH-2026-0007".to_string(), "CASE^0007".to_string()));
    }
}
