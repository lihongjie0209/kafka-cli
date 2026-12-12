//! Native formatting for the Java date patterns used by performance tools.
use chrono::{DateTime, Datelike, Local, NaiveDate, Offset, Timelike};
use std::fmt::Write as _;

use crate::error::{Error, Result};

#[derive(Debug)]
enum Part {
    Literal(String),
    Field(char, usize),
}

fn parse(pattern: &str) -> Result<Vec<Part>> {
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
    let parts = parse(pattern)?;
    if parts.iter().any(|part| matches!(part, Part::Field('z', _))) {
        zone_name(0, 0, false)?;
    }
    Ok(())
}

#[expect(
    unsafe_code,
    reason = "read the OS DST flag with localtime_r and checked output initialization"
)]
fn daylight_saving(timestamp_ms: i64) -> bool {
    #[cfg(unix)]
    {
        // time_t can be narrower on other Unix targets.
        #[allow(irrefutable_let_patterns, clippy::useless_conversion)]
        let Ok(seconds) = libc::time_t::try_from(timestamp_ms.div_euclid(1000)) else {
            return false;
        };
        let mut value = std::mem::MaybeUninit::<libc::tm>::uninit();
        // SAFETY: both pointers are valid; the output is read only if libc
        // reports success. localtime_r uses the same OS timezone as chrono.
        unsafe {
            if libc::localtime_r(&raw const seconds, value.as_mut_ptr()).is_null() {
                return false;
            }
            value.assume_init().tm_isdst > 0
        }
    }
    #[cfg(not(unix))]
    {
        let _ = timestamp_ms;
        false
    }
}

fn local_zone_id() -> String {
    std::env::var("TZ")
        .ok()
        .or_else(|| {
            std::fs::read_link("/etc/localtime")
                .ok()
                .and_then(|p| p.to_str()?.split("zoneinfo/").nth(1).map(str::to_owned))
        })
        .unwrap_or_default()
}

fn zone_name(timestamp_ms: i64, offset: i32, long: bool) -> Result<String> {
    // Local supplies the OS timezone's actual offset, including DST. Display
    // names follow explicit Locale.US, independent of LANG/LC_*.
    let zone = local_zone_id();
    let daylight = daylight_saving(timestamp_ms);
    let names = match zone.trim_start_matches(':') {
        "UTC" | "Etc/UTC" | "Etc/UCT" => Some(("UTC", "Coordinated Universal Time")),
        "GMT" | "GMT0" | "Etc/GMT" | "Etc/GMT0" => Some(("GMT", "Greenwich Mean Time")),
        "Asia/Shanghai" | "PRC" => Some(if daylight {
            ("CDT", "China Daylight Time")
        } else {
            ("CST", "China Standard Time")
        }),
        "Asia/Tokyo" | "Japan" => Some(if daylight {
            ("JDT", "Japan Daylight Time")
        } else {
            ("JST", "Japan Standard Time")
        }),
        "Asia/Kolkata" | "Asia/Calcutta" => Some(if daylight {
            ("IDT", "India Daylight Time")
        } else {
            ("IST", "India Standard Time")
        }),
        "America/New_York" | "US/Eastern" => Some(if daylight {
            ("EDT", "Eastern Daylight Time")
        } else {
            ("EST", "Eastern Standard Time")
        }),
        "America/Los_Angeles" | "US/Pacific" => Some(if daylight {
            ("PDT", "Pacific Daylight Time")
        } else {
            ("PST", "Pacific Standard Time")
        }),
        "Europe/London" | "GB" => Some(if daylight {
            ("BST", "British Summer Time")
        } else {
            ("GMT", "Greenwich Mean Time")
        }),
        "Europe/Berlin" => Some(if daylight {
            ("CEST", "Central European Summer Time")
        } else {
            ("CET", "Central European Standard Time")
        }),
        _ => None,
    };
    names.map_or_else(
        || if zone.starts_with("Etc/GMT") {
            Ok(format!("GMT{}", numeric_zone(offset, true, false)))
        } else {
            Err(Error::Usage(format!("unsupported timezone display name '{zone}' in --date-format; use Z or X for numeric offsets")))
        },
        |(short, full)| Ok(if long { full } else { short }.to_owned()),
    )
}

fn calendar_error() -> Error {
    Error::Usage("date timestamp outside the supported native Gregorian calendar range".into())
}

fn checked_local_date(timestamp_ms: i64) -> Result<DateTime<Local>> {
    let utc = DateTime::from_timestamp_millis(timestamp_ms).ok_or_else(calendar_error)?;
    // Keep a full timezone-offset margin before asking the OS for local time.
    // At chrono's extreme years even its timezone backend may need the next
    // civil day. These edge instants are explicitly outside this formatter.
    utc.naive_utc()
        .checked_add_signed(chrono::Duration::days(1))
        .ok_or_else(calendar_error)?;
    utc.naive_utc()
        .checked_sub_signed(chrono::Duration::days(1))
        .ok_or_else(calendar_error)?;
    let date = utc.with_timezone(&Local);
    // DateTime can retain a valid UTC instant whose local date would overflow.
    // Check before any Datelike/Timelike accessor performs local conversion.
    let local = utc
        .naive_utc()
        .checked_add_offset(date.offset().fix())
        .ok_or_else(calendar_error)?;
    if local.year() < 1583 {
        return Err(Error::Usage("dates before 1583 require Java's mixed Julian/Gregorian calendar, which --date-format does not implement".into()));
    }
    if timestamp_ms < -2_208_988_800_000
        && !matches!(
            local_zone_id().trim_start_matches(':'),
            "UTC" | "Etc/UTC" | "Etc/UCT" | "GMT" | "GMT0" | "Etc/GMT" | "Etc/GMT0"
        )
    {
        return Err(Error::Usage("dates before 1900 in non-UTC/GMT zones are unsupported: Java and OS historical timezone offsets can differ".into()));
    }
    Ok(date)
}

// Locale.US GregorianCalendar: Sunday first, minimalDaysInFirstWeek = 1.
// ISO week dates are deliberately not used. In this rule January 1 is always
// week 1, and a final partial December week can belong to the following year.
fn us_week(date: NaiveDate) -> Result<(i64, u32)> {
    let ordinal = date.ordinal0();
    let jan_weekday = (date.weekday().num_days_from_sunday() + 7 - ordinal % 7) % 7;
    let days = NaiveDate::from_ymd_opt(date.year(), 12, 31)
        .ok_or_else(calendar_error)?
        .ordinal();
    let next_jan_weekday = (jan_weekday + days % 7) % 7;
    if ordinal >= days - next_jan_weekday {
        Ok((i64::from(date.year()) + 1, 1))
    } else {
        Ok((i64::from(date.year()), (ordinal + jan_weekday) / 7 + 1))
    }
}

fn us_week_in_month(date: NaiveDate) -> u32 {
    let first_weekday = (date.weekday().num_days_from_sunday() + 7 - date.day0() % 7) % 7;
    (date.day0() + first_weekday) / 7 + 1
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

/// Formats an epoch timestamp in the OS timezone with Locale.US text/week rules.
///
/// This does not select a calendar from the host locale.
/// Numeric fields use Java minimum widths; `S` is milliseconds, not a fraction.
pub fn format_local(timestamp_ms: i64, pattern: &str) -> Result<String> {
    let parts = parse(pattern)?;
    let date = checked_local_date(timestamp_ms)?;
    let mut result = String::new();
    for part in parts {
        match part {
            Part::Literal(value) => result.push_str(&value),
            Part::Field(field, width) => {
                let numeric = match field {
                    'y' | 'Y' => {
                        let year = if field == 'Y' {
                            us_week(date.date_naive())?.0
                        } else {
                            i64::from(date.year())
                        };
                        Some(if width == 2 {
                            year.rem_euclid(100)
                        } else {
                            year
                        })
                    }
                    'M' | 'L' if width < 3 => Some(i64::from(date.month())),
                    'w' => Some(i64::from(us_week(date.date_naive())?.1)),
                    'W' => Some(i64::from(us_week_in_month(date.date_naive()))),
                    'F' => Some(i64::from(date.day0() / 7 + 1)),
                    'd' => Some(i64::from(date.day())),
                    'D' => Some(i64::from(date.ordinal())),
                    'u' => Some(i64::from(date.weekday().number_from_monday())),
                    'H' => Some(i64::from(date.hour())),
                    'k' => Some(i64::from(if date.hour() == 0 { 24 } else { date.hour() })),
                    'K' => Some(i64::from(date.hour() % 12)),
                    'h' => Some(i64::from(if date.hour() % 12 == 0 {
                        12
                    } else {
                        date.hour() % 12
                    })),
                    'm' => Some(i64::from(date.minute())),
                    's' => Some(i64::from(date.second())),
                    'S' => Some(i64::from(date.timestamp_subsec_millis())),
                    _ => None,
                };
                if let Some(number) = numeric {
                    let _ = write!(result, "{number:0width$}");
                    continue;
                }
                let offset = date.offset().fix().local_minus_utc();
                result.push_str(&match field {
                    'M' | 'L' => date
                        .format(if width == 3 { "%b" } else { "%B" })
                        .to_string(),
                    'E' => date.format(if width < 4 { "%a" } else { "%A" }).to_string(),
                    'a' => date.format("%p").to_string(),
                    'G' => "AD".into(),
                    'Z' => numeric_zone(offset, false, false),
                    'X' if offset == 0 => "Z".into(),
                    'X' => numeric_zone(offset, width == 3, width == 1),
                    'z' => zone_name(timestamp_ms, offset, width >= 4)?,
                    _ => return Err(Error::Usage("unsupported date field".into())),
                });
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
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
            assert_eq!(us_week(date).unwrap(), (expected_year, expected_week));
        }
        let last_monday = NaiveDate::from_ymd_opt(2021, 5, 31).unwrap();
        assert_eq!(us_week_in_month(last_monday), 6);
        assert_eq!(last_monday.day0() / 7 + 1, 5);
    }

    #[test]
    fn unrepresentable_epoch_values_are_results_not_panics() {
        for value in [i64::MIN, i64::MAX] {
            assert!(format_local(value, "G yyyy YYYY ww W F D u").is_err());
        }
    }
}
