//! Native formatting for the Java date patterns used by performance tools.
use chrono::{DateTime, Datelike, Local, Offset, Timelike};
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
            if !"yMdHhKkmsSaEDuZXz".contains(ch) || (ch == 'X' && width > 3) {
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

fn zone_name(timestamp_ms: i64, offset: i32, long: bool) -> Result<String> {
    // Local supplies the OS timezone's actual offset, including DST. Display
    // names follow Java's English defaults for the common zones below.
    let zone = std::env::var("TZ")
        .ok()
        .or_else(|| {
            std::fs::read_link("/etc/localtime")
                .ok()
                .and_then(|p| p.to_str()?.split("zoneinfo/").nth(1).map(str::to_owned))
        })
        .unwrap_or_default();
    let daylight = daylight_saving(timestamp_ms);
    let names = match zone.trim_start_matches(':') {
        "UTC" | "Etc/UTC" | "Etc/UCT" => Some(("UTC", "Coordinated Universal Time")),
        "GMT" | "GMT0" | "Etc/GMT" | "Etc/GMT0" => Some(("GMT", "Greenwich Mean Time")),
        "Asia/Shanghai" | "PRC" => Some(("CST", "China Standard Time")),
        "Asia/Tokyo" | "Japan" => Some(("JST", "Japan Standard Time")),
        "Asia/Kolkata" | "Asia/Calcutta" => Some(("IST", "India Standard Time")),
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

/// Formats an epoch millisecond timestamp in the operating system's timezone.
/// Numeric fields use Java minimum widths; `S` is milliseconds, not a fraction.
pub fn format_local(timestamp_ms: i64, pattern: &str) -> Result<String> {
    let parts = parse(pattern)?;
    let date = DateTime::from_timestamp_millis(timestamp_ms)
        .ok_or_else(|| Error::Usage("date timestamp outside native calendar range".into()))?
        .with_timezone(&Local);
    let mut result = String::new();
    for part in parts {
        match part {
            Part::Literal(value) => result.push_str(&value),
            Part::Field(field, width) => {
                let numeric = match field {
                    'y' => Some(if width == 2 {
                        i64::from(date.year().rem_euclid(100))
                    } else {
                        i64::from(date.year())
                    }),
                    'M' if width < 3 => Some(i64::from(date.month())),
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
                    'M' => date
                        .format(if width == 3 { "%b" } else { "%B" })
                        .to_string(),
                    'E' => date.format(if width < 4 { "%a" } else { "%A" }).to_string(),
                    'a' => date.format("%p").to_string(),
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
        validate("yyyy-MM-dd'T'HH:mm:ss.SSSXXX 'it''s 100% yyyy'").expect("quoted");
        validate("% 'Q'").expect("percent is Java literal");
        for pattern in ["Q", "XXXX", "yyyy 'open"] {
            assert!(validate(pattern).is_err(), "{pattern}");
        }
    }
}
