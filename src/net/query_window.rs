//! The Query window's rules: the study-date choices and how each search
//! field is sent.
//!
//! Ported from IsiX `Modules/IsiXDICOMNetwork/Sources/QueryWindowRules.swift`
//! (`QueryDateFilter.criteria`, `studyDateValue`, `birthDateFormat`,
//! `QueryWindowField.filterValue`, `QueryModalityFilter.value`) with its tests
//! (`Tests/QueryWindowRulesTests.swift`). Dates are local wall-clock times
//! (IsiX passes a time zone); the preference storage of `QueryWindowFilters`
//! is not ported.

use chrono::{Duration, NaiveDateTime};

/// The date choices (IsiX tags).
pub mod tag {
    pub const ANY_DATE: i32 = 0;
    pub const TODAY: i32 = 1;
    pub const YESTERDAY: i32 = 2;
    pub const LAST_7_DAYS: i32 = 3;
    pub const LAST_MONTH: i32 = 4;
    pub const BETWEEN: i32 = 5;
    pub const ON: i32 = 6;
    pub const LAST_2_DAYS: i32 = 7;
    pub const LAST_3_MONTHS: i32 = 8;
    pub const DAY_BEFORE_YESTERDAY: i32 = 9;
    pub const TODAY_AM: i32 = 10;
    pub const TODAY_PM: i32 = 11;
    pub const AFTER: i32 = 12;
    pub const LAST_2_MONTHS: i32 = 13;
    pub const LAST_YEAR: i32 = 14;
    /// 100–200: the last (tag − 100) hours; 200–300: the last (tag − 200) minutes.
    pub const HOURS_BASE: i32 = 100;
    pub const MINUTES_BASE: i32 = 200;
}

// IsiX's names, kept.
#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    ExactMatch,
    After,
    ExactDate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    None,
    Date(NaiveDateTime),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudyDate {
    pub value: Value,
    pub matching: Match,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Criteria {
    pub date: StudyDate,
    pub time: Option<String>,
    pub unknown_tag: bool,
}

fn ymd(d: NaiveDateTime) -> String {
    d.format("%Y%m%d").to_string()
}

/// How a StudyDate filter matches for the choice `tag` (IsiX `criteria`).
pub fn criteria(tag: i32, from: NaiveDateTime, to: NaiveDateTime, now: NaiveDateTime, allow_future: bool) -> Criteria {
    let plain = |value, matching| Criteria { date: StudyDate { value, matching }, time: None, unknown_tag: false };
    if tag == tag::BETWEEN {
        let (a, b) = (from.min(to), from.max(to));
        return plain(Value::Text(format!("{}-{}", ymd(a), ymd(b))), Match::ExactMatch);
    }
    if tag == tag::ON {
        return plain(Value::Date(from), Match::ExactDate);
    }
    let day = Duration::seconds(86_400);
    let since = |start: NaiveDateTime| {
        let begin = format!("{}.000-", start.format("%H%M%S"));
        if allow_future { begin } else { format!("{begin}{}.000", now.format("%H%M%S")) }
    };
    let (mut value, mut matching, mut time, mut unknown) = (Value::None, Match::After, None, false);
    match tag {
        tag::ANY_DATE => {}
        tag::TODAY => (value, matching) = (Value::Date(now), Match::ExactDate),
        tag::YESTERDAY => (value, matching) = (Value::Date(now - day), Match::ExactDate),
        tag::DAY_BEFORE_YESTERDAY => (value, matching) = (Value::Date(now - day * 2), Match::ExactDate),
        tag::AFTER => value = Value::Date(from),
        tag::LAST_2_DAYS => value = Value::Date(now - day * 2 - Duration::seconds(1)),
        tag::LAST_7_DAYS => value = Value::Date(now - day * 7 - Duration::seconds(1)),
        tag::LAST_MONTH => value = Value::Date(now - day * 31 - Duration::seconds(1)),
        tag::LAST_3_MONTHS => value = Value::Date(now - day * 93 - Duration::seconds(1)),
        tag::LAST_2_MONTHS => value = Value::Date(now - day * 62 - Duration::seconds(1)),
        tag::LAST_YEAR => value = Value::Date(now - day * 365 - Duration::seconds(1)),
        tag::TODAY_AM | tag::TODAY_PM => {
            (value, matching) = (Value::Date(now), Match::ExactDate);
            time = Some(if tag == tag::TODAY_AM { "000000.000-120000.000" } else { "120000.000-235959.000" }.to_string());
        }
        t if (tag::HOURS_BASE..=tag::MINUTES_BASE).contains(&t) => {
            let start = now - Duration::seconds(3600 * i64::from(t - tag::HOURS_BASE));
            value = Value::Date(start);
            time = Some(since(start));
        }
        t if (tag::MINUTES_BASE..=300).contains(&t) => {
            let start = now - Duration::seconds(60 * i64::from(t - tag::MINUTES_BASE));
            value = Value::Date(start);
            time = Some(since(start));
        }
        _ => unknown = true,
    }
    Criteria { date: StudyDate { value, matching }, time, unknown_tag: unknown }
}

/// The StudyDate filter as sent (IsiX `studyDateValue`).
pub fn study_date_value(date: &StudyDate, now: NaiveDateTime, allow_future: bool) -> Option<String> {
    match &date.value {
        Value::None => None,
        Value::Text(t) => Some(t.clone()),
        Value::Date(instant) => {
            let day = ymd(*instant);
            Some(match date.matching {
                Match::ExactMatch => day,
                Match::ExactDate => format!("{day}-{day}"),
                Match::After if allow_future => format!("{day}-"),
                Match::After => format!("{day}-{}", ymd(now)),
            })
        }
    }
}

/// The format of the birth date for its choice: on (0), before (−1), after (1).
#[allow(dead_code)]
pub fn birth_date_format(tag: i32) -> Option<&'static str> {
    match tag {
        0 => Some("%Y%m%d"),
        -1 => Some("-%Y%m%d"),
        1 => Some("%Y%m%d-"),
        _ => None,
    }
}

/// The search fields of the Query window (IsiX `QueryWindowField`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code, clippy::enum_variant_names)]
pub enum Field {
    PatientName,
    PatientId,
    AccessionNumber,
    PatientBirthDate,
    StudyDescription,
    ReferringPhysician,
    StudyComments,
    InstitutionName,
    CustomField,
}

impl Field {
    /// The filter sent for what was typed: names and descriptions match from
    /// their start (a trailing `*`); description and comments are sent as
    /// typed, the others trimmed; nothing for an empty field or a birth date.
    #[allow(dead_code)]
    pub fn filter_value(self, typed: &str) -> Option<String> {
        if self == Field::PatientBirthDate {
            return None;
        }
        let trims = !matches!(self, Field::StudyDescription | Field::StudyComments);
        let v = if trims { typed.trim() } else { typed };
        if v.is_empty() {
            return None;
        }
        Some(match self {
            Field::PatientName | Field::ReferringPhysician | Field::InstitutionName | Field::StudyDescription | Field::StudyComments => {
                format!("{v}*")
            }
            _ => v.to_string(),
        })
    }
}

/// Several modalities in one value (IsiX `QueryModalityFilter.value`).
#[allow(dead_code)]
pub fn modality_value(modalities: &[&str]) -> Option<String> {
    (!modalities.is_empty()).then(|| modalities.join("\\"))
}

/// The date choices offered in SekhmetX's PACS window, with their labels.
pub fn menu() -> [(i32, &'static str); 10] {
    use crate::i18n::l;
    [
        (tag::ANY_DATE, l("Any date (or as typed)", "Cualquier fecha (o la escrita)")),
        (tag::TODAY, l("Today", "Hoy")),
        (tag::YESTERDAY, l("Yesterday", "Ayer")),
        (tag::DAY_BEFORE_YESTERDAY, l("Day before yesterday", "Anteayer")),
        (tag::LAST_2_DAYS, l("Last 2 days", "Últimos 2 días")),
        (tag::LAST_7_DAYS, l("Last 7 days", "Últimos 7 días")),
        (tag::LAST_MONTH, l("Last month", "Último mes")),
        (tag::LAST_2_MONTHS, l("Last 2 months", "Últimos 2 meses")),
        (tag::LAST_3_MONTHS, l("Last 3 months", "Últimos 3 meses")),
        (tag::LAST_YEAR, l("Last year", "Último año")),
    ]
}

/// The StudyDate to send for a menu choice now (local time).
pub fn study_date_for(tag: i32) -> Option<String> {
    let now = chrono::Local::now().naive_local();
    study_date_value(&criteria(tag, now, now, now, false).date, now, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-10-28 14:05:09 (IsiX's test instant, in UTC).
    fn now() -> NaiveDateTime {
        chrono::DateTime::from_timestamp(1_793_196_309, 750_000_000).unwrap().naive_utc()
    }

    fn c(t: i32, from: Option<NaiveDateTime>, future: bool) -> Criteria {
        criteria(t, from.unwrap_or(now()), now(), now(), future)
    }

    #[test]
    fn a_range_is_written_earlier_first() {
        let later = now() + Duration::seconds(3 * 86_400);
        let range = c(tag::BETWEEN, Some(later), false);
        assert_eq!(range.date, StudyDate { value: Value::Text("20261028-20261031".into()), matching: Match::ExactMatch });
        assert!(range.time.is_none());
        assert_eq!(c(tag::ON, Some(later), false).date, StudyDate { value: Value::Date(later), matching: Match::ExactDate });
        assert_eq!(c(tag::ANY_DATE, None, false).date, StudyDate { value: Value::None, matching: Match::After });
    }

    #[test]
    fn days_are_calendar_days_and_periods_are_seconds() {
        let n = now();
        assert_eq!(c(tag::TODAY, None, false).date, StudyDate { value: Value::Date(n), matching: Match::ExactDate });
        assert_eq!(c(tag::YESTERDAY, None, false).date.value, Value::Date(n - Duration::seconds(86_400)));
        assert_eq!(c(tag::DAY_BEFORE_YESTERDAY, None, false).date.value, Value::Date(n - Duration::seconds(2 * 86_400)));
        assert_eq!(c(tag::LAST_7_DAYS, None, false).date, StudyDate { value: Value::Date(n - Duration::seconds(604_801)), matching: Match::After });
        assert_eq!(c(tag::LAST_YEAR, None, false).date.value, Value::Date(n - Duration::seconds(31_536_001)));
    }

    #[test]
    fn half_days_and_recent_hours_add_a_time() {
        assert_eq!(c(tag::TODAY_AM, None, false).time.as_deref(), Some("000000.000-120000.000"));
        assert_eq!(c(tag::TODAY_PM, None, false).time.as_deref(), Some("120000.000-235959.000"));
        assert_eq!(c(102, None, false).time.as_deref(), Some("120509.000-140509.000"));
        assert_eq!(c(102, None, true).time.as_deref(), Some("120509.000-"));
        assert_eq!(c(230, None, false).time.as_deref(), Some("133509.000-140509.000"));
        // 200 is still read as hours.
        assert_eq!(c(200, None, false).date.value, Value::Date(now() - Duration::seconds(100 * 3600)));
        let unknown = c(50, None, false);
        assert!(unknown.unknown_tag && unknown.date.value == Value::None && unknown.time.is_none());
    }

    #[test]
    fn each_field_sends_its_filter() {
        assert_eq!(Field::PatientName.filter_value("  doe ").as_deref(), Some("doe*"));
        assert_eq!(Field::StudyDescription.filter_value("  ct ").as_deref(), Some("  ct *"));
        assert_eq!(Field::PatientId.filter_value(" 12 ").as_deref(), Some("12"));
        assert_eq!(Field::AccessionNumber.filter_value(" \n"), None);
        assert_eq!(Field::CustomField.filter_value("x").as_deref(), Some("x"));
        assert_eq!(Field::PatientBirthDate.filter_value("x"), None);
        assert_eq!((birth_date_format(-1), birth_date_format(2)), (Some("-%Y%m%d"), None));
    }

    #[test]
    fn modalities_go_in_one_value() {
        assert_eq!(modality_value(&["CT", "MR"]).as_deref(), Some("CT\\MR"));
        assert_eq!(modality_value(&[]), None);
    }

    #[test]
    fn the_study_date_as_sent() {
        let n = now();
        let week = c(tag::LAST_7_DAYS, None, false).date;
        assert_eq!(study_date_value(&week, n, false).as_deref(), Some("20261021-20261028"));
        assert_eq!(study_date_value(&week, n, true).as_deref(), Some("20261021-"));
        assert_eq!(study_date_value(&c(tag::TODAY, None, false).date, n, false).as_deref(), Some("20261028-20261028"));
        assert_eq!(study_date_value(&c(tag::ANY_DATE, None, false).date, n, false), None);
    }
}
