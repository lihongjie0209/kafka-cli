//! Native formatting for the Java date patterns used by performance tools.
use crate::error::{Error, Result};

#[path = "perf_calendar.rs"]
mod calendar;

/// Formats with an explicit BCP47 locale and timezone, without changing global state.
pub fn format_with_locale(
    timestamp_ms: i64,
    pattern: &str,
    locale: &str,
    timezone: &str,
) -> Result<String> {
    calendar::format(timestamp_ms, pattern, locale, timezone)
}

#[derive(Debug)]
enum Part {
    Literal(String),
    Field(char, usize),
}

fn parse(pattern: &str) -> Result<Vec<Part>> {
    if pattern.len() > 65_536 {
        return Err(Error::Usage("--date-format exceeds 65536 bytes".into()));
    }
    let mut parts = Vec::new();
    let mut chars = pattern.chars().peekable();
    let mut literal = String::new();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                literal.push('\'');
            } else {
                quoted = !quoted;
            }
        } else if !quoted && ch.is_ascii_alphabetic() {
            if !literal.is_empty() {
                parts.push(Part::Literal(std::mem::take(&mut literal)));
            }
            let mut width = 1;
            while chars.peek() == Some(&ch) {
                chars.next();
                width += 1;
            }
            if !"GyYMLwWDdFEuHhKkmsSaZXz".contains(ch) || (ch == 'X' && width > 3) {
                return Err(Error::Usage(format!(
                    "unsupported --date-format field '{ch}' (width {width})"
                )));
            }
            parts.push(Part::Field(ch, width));
        } else {
            literal.push(ch);
        }
    }
    if quoted {
        return Err(Error::Usage("unterminated quote in --date-format".into()));
    }
    if !literal.is_empty() {
        parts.push(Part::Literal(literal));
    }
    Ok(parts)
}

/// Checks pattern syntax before connecting to Kafka.
pub fn validate(pattern: &str) -> Result<()> {
    parse(pattern).map(|_| ())
}

fn local_zone_id() -> String {
    std::env::var("TZ")
        .ok()
        .or_else(|| {
            std::fs::read_link("/etc/localtime")
                .ok()
                .and_then(|p| p.to_str()?.split("zoneinfo/").nth(1).map(str::to_owned))
        })
        .or_else(|| {
            std::fs::read_to_string("/etc/timezone")
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        })
        .unwrap_or_default()
}

fn numeric_zone(offset: i32, colon: bool, hours_only: bool) -> String {
    let absolute = offset.unsigned_abs();
    let sign = if offset < 0 { '-' } else { '+' };
    let hours = absolute / 3600;
    let minutes = absolute % 3600 / 60;
    if hours_only {
        format!("{sign}{hours:02}")
    } else if colon {
        format!("{sign}{hours:02}:{minutes:02}")
    } else {
        format!("{sign}{hours:02}{minutes:02}")
    }
}

/// Formats an epoch timestamp in the host timezone with Locale.US text/week rules.
///
/// This does not select a calendar from the host locale.
/// Numeric fields use Java minimum widths; `S` is milliseconds, not a fraction.
pub fn format_local(timestamp_ms: i64, pattern: &str) -> Result<String> {
    format_selected(timestamp_ms, pattern, "en-US", None)
}

/// Formats with an explicit locale and optional timezone, without mutating the environment.
pub fn format_selected(
    timestamp_ms: i64,
    pattern: &str,
    locale: &str,
    timezone: Option<&str>,
) -> Result<String> {
    let local = timezone.is_none().then(local_zone_id);
    let zone = timezone.unwrap_or_else(|| {
        local
            .as_deref()
            .filter(|value| !value.is_empty())
            .unwrap_or("UTC")
    });
    calendar::format(timestamp_ms, pattern, locale, zone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    #[test]
    fn quotes_and_invalid_fields_are_checked() {
        validate("G y Y w W F L LL LLL LLLL D u").expect("US Gregorian fields");
        validate("yyyy-MM-dd'T'HH:mm:ss.SSSXXX 'it''s 100% yyyy'").expect("quoted");
        validate("% 'Q'").expect("percent is Java literal");
        for pattern in ["Q", "XXXX", "yyyy 'open"] {
            assert!(validate(pattern).is_err(), "{pattern}");
        }
    }

    #[test]
    fn us_week_year_uses_sunday_and_one_day_not_iso_rules() {
        for (year, month, day, expected_year, expected_week) in [
            (2020, 12, 26, 2020, 52),
            (2020, 12, 27, 2021, 1),
            (2021, 1, 1, 2021, 1),
            (2016, 12, 31, 2016, 53),
            (2017, 1, 1, 2017, 1),
            (1999, 12, 26, 2000, 1),
            (9999, 12, 31, 10000, 1),
        ] {
            let date = NaiveDate::from_ymd_opt(year, month, day).unwrap();
            let milliseconds = date
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp_millis();
            assert_eq!(
                format_with_locale(milliseconds, "Y w", "en-US", "UTC").unwrap(),
                format!("{expected_year} {expected_week}")
            );
        }
        let last_monday = NaiveDate::from_ymd_opt(2021, 5, 31).unwrap();
        assert_eq!(
            format_with_locale(
                last_monday
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp_millis(),
                "W F",
                "en-US",
                "UTC"
            )
            .unwrap(),
            "6 5"
        );
    }

    #[test]
    fn unrepresentable_epoch_values_are_results_not_panics() {
        for value in [i64::MIN, i64::MAX] {
            assert!(format_with_locale(value, "G yyyy YYYY ww W F D u", "en-US", "UTC").is_ok());
        }
    }
}
