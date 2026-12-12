//! Calendar arithmetic and immutable locale data. No runtime Java or OS locale mutation.
use std::{collections::BTreeMap, io::Read as _, sync::OnceLock};

use serde::Deserialize;

use super::{Part, numeric_zone, parse};
use crate::error::{Error, Result};

#[derive(Deserialize)]
struct Database {
    locales: BTreeMap<String, Locale>,
    zone_names: BTreeMap<String, BTreeMap<String, usize>>,
    name_lists: Vec<Vec<String>>,
    zones: BTreeMap<String, Zone>,
}

#[derive(Deserialize)]
struct Locale {
    default: String,
    default_symbols: Symbols,
    calendars: BTreeMap<String, Symbols>,
    numbers: BTreeMap<String, Numbers>,
}

#[derive(Deserialize)]
struct Numbers {
    zero: String,
    negative_prefix: String,
    negative_suffix: String,
}

#[derive(Deserialize)]
struct Symbols {
    first: i64,
    minimal: i64,
    months: Vec<String>,
    months_short: Vec<String>,
    months_alone: Vec<String>,
    months_short_alone: Vec<String>,
    standalone: Vec<String>,
    standalone_short: Vec<String>,
    weekdays: Vec<String>,
    weekdays_short: Vec<String>,
    am_pm: Vec<String>,
    number: Numbers,
    eras: BTreeMap<String, String>,
    eras_long: BTreeMap<String, String>,
    first_year_long: String,
}

#[derive(Deserialize)]
struct Zone {
    before: i32,
    transitions: Vec<(i64, i32, bool)>,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Usage(message.into())
}

fn fixed_offset(zone: &str) -> Option<i32> {
    let value = zone.strip_prefix("GMT")?;
    let (sign, value) = if let Some(value) = value.strip_prefix('+') {
        (1, value)
    } else {
        (-1, value.strip_prefix('-')?)
    };
    let (hours, minutes) = if let Some((hours, minutes)) = value.split_once(':') {
        if hours.is_empty() || hours.len() > 2 || minutes.len() != 2 {
            return None;
        }
        (hours.parse::<i32>().ok()?, minutes.parse::<i32>().ok()?)
    } else if value.len() <= 2 {
        (value.parse::<i32>().ok()?, 0)
    } else if value.len() == 3 || value.len() == 4 {
        let at = value.len() - 2;
        (
            value.get(..at)?.parse::<i32>().ok()?,
            value.get(at..)?.parse::<i32>().ok()?,
        )
    } else {
        return None;
    };
    if !(0..=23).contains(&hours) || !(0..=59).contains(&minutes) {
        return None;
    }
    Some(sign * (hours * 3600 + minutes * 60))
}

fn database() -> Result<&'static Database> {
    static DATA: OnceLock<std::result::Result<Database, String>> = OnceLock::new();
    DATA.get_or_init(|| {
        let input = include_bytes!("perf_locale_data.json.gz");
        let mut decoder = flate2::read::GzDecoder::new(input.as_slice()).take(64 * 1024 * 1024 + 1);
        let mut json = Vec::new();
        decoder
            .read_to_end(&mut json)
            .map_err(|error| error.to_string())?;
        if json.len() > 64 * 1024 * 1024 {
            return Err("embedded locale data exceeds its size bound".into());
        }
        serde_json::from_slice(&json).map_err(|error| error.to_string())
    })
    .as_ref()
    .map_err(|message| invalid(format!("invalid embedded locale data: {message}")))
}

/// Julian day number at civil midnight, using astronomical year numbering.
const fn day_number(year: i64, month: i64, day: i64, gregorian: bool) -> i64 {
    let a = (14 - month).div_euclid(12);
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    let base = day + (153 * m + 2).div_euclid(5) + 365 * y + y.div_euclid(4);
    if gregorian {
        base - y.div_euclid(100) + y.div_euclid(400) - 32045
    } else {
        base - 32083
    }
}

const fn civil(day: i64, gregorian: bool) -> (i64, i64, i64) {
    let (centuries, remainder) = if gregorian {
        let shifted = day + 32044;
        let centuries = (4 * shifted + 3).div_euclid(146_097);
        (centuries, shifted - (146_097 * centuries).div_euclid(4))
    } else {
        (0, day + 32082)
    };
    let quad_year = (4 * remainder + 3).div_euclid(1461);
    let day_of_cycle = remainder - (1461 * quad_year).div_euclid(4);
    let month_index = (5 * day_of_cycle + 2).div_euclid(153);
    (
        if gregorian { 100 * centuries } else { 0 } + quad_year - 4800 + month_index.div_euclid(10),
        month_index + 3 - 12 * month_index.div_euclid(10),
        day_of_cycle - (153 * month_index + 2).div_euclid(5) + 1,
    )
}

fn hybrid_day(year: i64, month: i64, day: i64, japanese: bool) -> i64 {
    day_number(
        year,
        month,
        day,
        japanese || (year, month, day) >= (1582, 10, 15),
    )
}

const fn week_start(start: i64, first: i64, minimal: i64) -> i64 {
    let delta = (start + 1 - first).rem_euclid(7);
    start - delta + if 7 - delta < minimal { 7 } else { 0 }
}

fn number(value: i64, width: usize, symbols: &Numbers) -> Result<String> {
    // Pattern length is user controlled, so enforce an output allocation bound.
    if width > 65536 {
        return Err(invalid("date field width exceeds 65536"));
    }
    let zero = symbols
        .zero
        .chars()
        .next()
        .ok_or_else(|| invalid("empty locale digit"))?;
    let text = format!("{:0width$}", value.unsigned_abs());
    let mut result = String::new();
    if value < 0 {
        result.push_str(&symbols.negative_prefix);
    }
    for digit in text.bytes() {
        result.push(
            char::from_u32(u32::from(zero) + u32::from(digit - b'0'))
                .ok_or_else(|| invalid("invalid locale digit"))?,
        );
    }
    if value < 0 {
        result.push_str(&symbols.negative_suffix);
    }
    Ok(result)
}

fn text(values: &[String], index: i64) -> Result<&str> {
    usize::try_from(index)
        .ok()
        .and_then(|at| values.get(at))
        .map(String::as_str)
        .ok_or_else(|| invalid("locale field index out of range"))
}

fn zone_offset(zone: &Zone, milliseconds: i64) -> (i32, bool) {
    if let Some(value) = extreme_zone_offset(zone, milliseconds) {
        return value;
    }
    let seconds = milliseconds.div_euclid(1000);
    // Gregorian recurring rules repeat every 400 years. Generated data includes
    // a complete settled cycle, independently checked against legacy TimeZone.
    let cycle_begin = (day_number(2400, 1, 1, true) - 2_440_588) * 86400;
    let cycle = 146_097 * 86400;
    let lookup = if seconds >= cycle_begin + cycle {
        cycle_begin + (seconds - cycle_begin).rem_euclid(cycle)
    } else {
        seconds
    };
    let at = zone.transitions.partition_point(|entry| entry.0 <= lookup);
    at.checked_sub(1)
        .and_then(|at| zone.transitions.get(at))
        .map_or((zone.before, false), |entry| (entry.1, entry.2))
}

// Legacy SimpleTimeZone evaluates its two annual boundaries in signed-long
// milliseconds. Preserve that public API behavior even at Date's final year,
// where a boundary later in that year can wrap past Long.MAX_VALUE.
fn extreme_zone_offset(zone: &Zone, milliseconds: i64) -> Option<(i32, bool)> {
    let year = civil(milliseconds.div_euclid(86_400_000) + 2_440_588, true).0;
    if year < 292_278_993 {
        return None;
    }
    let sample_year = 2400 + year.rem_euclid(400);
    let start = (day_number(sample_year, 1, 1, true) - 2_440_588) * 86400;
    let end = (day_number(sample_year + 1, 1, 1, true) - 2_440_588) * 86400;
    let transitions = zone
        .transitions
        .iter()
        .filter(|entry| entry.0 >= start && entry.0 < end)
        .collect::<Vec<_>>();
    if transitions.len() != 2 {
        return None;
    }
    let to_daylight = transitions.iter().find(|entry| entry.2)?;
    let to_standard = transitions.iter().find(|entry| !entry.2)?;
    let delta =
        i128::from(day_number(year, 1, 1, true) - day_number(sample_year, 1, 1, true)) * 86_400_000;
    let boundary = |seconds: i64| {
        let value = i128::from(seconds) * 1000 + delta;
        i64::try_from((value + (1_i128 << 63)).rem_euclid(1_i128 << 64) - (1_i128 << 63)).ok()
    };
    let beginning = boundary(to_daylight.0)?;
    let ending = boundary(to_standard.0)?;
    let daylight = if beginning <= ending {
        milliseconds >= beginning && milliseconds < ending
    } else if milliseconds < ending {
        milliseconds >= adjacent_boundary(zone, year - 1, true)?
    } else if milliseconds >= beginning {
        milliseconds < adjacent_boundary(zone, year + 1, false)?
    } else {
        false
    };
    Some((
        if daylight {
            to_daylight.1
        } else {
            to_standard.1
        },
        daylight,
    ))
}

fn adjacent_boundary(zone: &Zone, year: i64, daylight: bool) -> Option<i64> {
    let sample_year = 2400 + year.rem_euclid(400);
    let start = (day_number(sample_year, 1, 1, true) - 2_440_588) * 86400;
    let end = (day_number(sample_year + 1, 1, 1, true) - 2_440_588) * 86400;
    let entry = zone
        .transitions
        .iter()
        .find(|entry| entry.0 >= start && entry.0 < end && entry.2 == daylight)?;
    let delta =
        i128::from(day_number(year, 1, 1, true) - day_number(sample_year, 1, 1, true)) * 86_400_000;
    let value = i128::from(entry.0) * 1000 + delta;
    i64::try_from((value + (1_i128 << 63)).rem_euclid(1_i128 << 64) - (1_i128 << 63)).ok()
}

struct Selection<'a> {
    tag: &'a str,
    symbols: &'a Symbols,
    numbers: &'a Numbers,
    japanese: bool,
    buddhist: bool,
    first: i64,
    minimal: i64,
}

fn locale<'a>(data: &'a Database, requested: &str) -> Result<Selection<'a>> {
    let normalized = requested.replace('_', "-");
    let (base, extensions) = normalized.split_once("-u-").unwrap_or((&normalized, ""));
    let fields = extensions.split('-').collect::<Vec<_>>();
    let keyword = |key| {
        fields
            .windows(2)
            .find(|pair| pair[0] == key)
            .map(|pair| pair[1])
    };
    let region = keyword("rg").and_then(|value| value.strip_suffix("zzzz"));
    let regional_tag =
        region.map(|region| format!("{}-{region}", base.split('-').next().unwrap_or("und")));
    let exact = data
        .locales
        .keys()
        .find(|tag| tag.eq_ignore_ascii_case(&normalized))
        .map(String::as_str);
    let mut search = regional_tag
        .as_deref()
        .unwrap_or_else(|| exact.unwrap_or(base));
    let (tag, chosen) = loop {
        if let Some(found) = data
            .locales
            .iter()
            .find(|(tag, _)| tag.eq_ignore_ascii_case(search))
        {
            break found;
        }
        if let Some((parent, _)) = search.rsplit_once('-') {
            search = parent;
        } else if search == "und" {
            return Err(invalid("embedded root locale is missing"));
        } else {
            search = "und";
        }
    };
    let calendar = keyword("ca").unwrap_or(&chosen.default);
    let symbols = if keyword("ca").is_none() || tag.eq_ignore_ascii_case(&normalized) {
        &chosen.default_symbols
    } else {
        chosen
            .calendars
            .get(calendar)
            .or_else(|| chosen.calendars.get("gregory"))
            .ok_or_else(|| invalid("embedded calendar is missing"))?
    };
    let numbers = keyword("nu")
        .and_then(|system| chosen.numbers.get(system))
        .unwrap_or(&symbols.number);
    let region_rules = region
        .and_then(|region| {
            let language = base.split('-').next()?;
            let requested = format!("{language}-{region}");
            data.locales
                .iter()
                .find(|(tag, _)| tag.eq_ignore_ascii_case(&requested))
                .and_then(|(_, value)| {
                    value
                        .calendars
                        .get(calendar)
                        .or_else(|| value.calendars.get("gregory"))
                })
        })
        .unwrap_or(symbols);
    let first = keyword("fw")
        .and_then(|value| {
            ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
                .iter()
                .position(|candidate| *candidate == value)
        })
        .and_then(|value| i64::try_from(value).ok())
        .unwrap_or(region_rules.first);
    Ok(Selection {
        tag: exact
            .or_else(|| {
                data.locales
                    .keys()
                    .find(|tag| tag.eq_ignore_ascii_case(base))
                    .map(String::as_str)
            })
            .unwrap_or(tag),
        symbols,
        numbers,
        japanese: calendar == "japanese",
        buddhist: calendar == "buddhist",
        first,
        minimal: region_rules.minimal,
    })
}

struct CalendarYear {
    era: i64,
    number: i64,
    start: i64,
    month_start: i64,
    week_year: i64,
    week: i64,
}

fn calendar_year_fields(
    year: i64,
    month: i64,
    day: i64,
    offset: i32,
    locale: &Selection<'_>,
) -> Result<CalendarYear> {
    let (mut era, mut display_year, start) =
        calendar_year(year, day, locale.japanese, locale.buddhist);
    if locale.japanese && i128::from(day - 2_440_588) * 86_400_000 < i128::from(i64::MIN) {
        // Legacy imperial normalization selects an era through a signed-long
        // midnight conversion, even when the complete time of day is valid.
        era = 5;
        display_year = year - 2019 + 1;
    }
    let mut year_start = start.unwrap_or_else(|| hybrid_day(year, 1, 1, locale.japanese));
    if locale.japanese {
        let minimum =
            (i128::from(i64::MIN) + i128::from(offset) * 1000).div_euclid(86_400_000) + 2_440_588;
        let minimum =
            i64::try_from(minimum).map_err(|_| invalid("minimum calendar day overflow"))?;
        year_start = year_start.max(minimum);
    }
    let month_start = hybrid_day(year, month, 1, locale.japanese)
        .max(start.unwrap_or_else(|| hybrid_day(year, 1, 1, locale.japanese)));
    let week_begin = week_start(year_start, locale.first, locale.minimal);
    let next_boundary = if locale.japanese {
        [
            (1868, 1, 1),
            (1912, 7, 30),
            (1926, 12, 25),
            (1989, 1, 8),
            (2019, 5, 1),
        ]
        .into_iter()
        .map(|(y, m, d)| day_number(y, m, d, true))
        .find(|candidate| *candidate > day && *candidate < hybrid_day(year + 1, 1, 1, true))
        .unwrap_or_else(|| hybrid_day(year + 1, 1, 1, true))
    } else {
        hybrid_day(year + 1, 1, 1, false)
    };
    let next = week_start(next_boundary, locale.first, locale.minimal);
    let (week_year, week) = if day >= next {
        (year + 1, 1)
    } else if day < week_begin {
        let previous = week_start(
            hybrid_day(year - 1, 1, 1, locale.japanese),
            locale.first,
            locale.minimal,
        );
        (year - 1, (day - previous).div_euclid(7) + 1)
    } else {
        (year, (day - week_begin).div_euclid(7) + 1)
    };
    Ok(CalendarYear {
        era,
        number: display_year,
        start: year_start,
        month_start,
        week_year,
        week,
    })
}

fn local_day(milliseconds: i64, offset: i32) -> Result<(i64, i64)> {
    let local = i128::from(milliseconds) + i128::from(offset) * 1000;
    let day = i64::try_from(local.div_euclid(86_400_000))
        .map_err(|_| invalid("calendar day overflow"))?
        + 2_440_588;
    let millis = i64::try_from(local.rem_euclid(86_400_000))
        .map_err(|_| invalid("calendar time overflow"))?;
    Ok((day, millis))
}

/// Formats with a selected BCP47 locale and explicit Java timezone identifier.
pub(super) fn format(
    milliseconds: i64,
    pattern: &str,
    language: &str,
    zone: &str,
) -> Result<String> {
    let data = database()?;
    let locale = locale(data, language)?;
    let zone = zone.trim_start_matches(':');
    let (offset, daylight) = if let Some(rules) = data.zones.get(zone) {
        zone_offset(rules, milliseconds)
    } else {
        (
            fixed_offset(zone).ok_or_else(|| invalid(format!("unknown date timezone '{zone}'")))?,
            false,
        )
    };
    let (day, millis) = local_day(milliseconds, offset)?;
    let (year, month, dom) = civil(day, locale.japanese || day >= 2_299_161);
    let CalendarYear {
        era,
        number: display_year,
        start: year_start,
        month_start,
        week_year,
        week,
    } = calendar_year_fields(year, month, day, offset, &locale)?;
    let parts = parse(pattern)?;
    let standalone = parts
        .iter()
        .filter(|part| matches!(part, Part::Field(_, _)))
        .count()
        == 1;
    let mut output = String::new();
    for part in parts {
        match part {
            Part::Literal(value) => output.push_str(&value),
            Part::Field(field, width) => {
                let hour = millis / 3_600_000;
                let numeric = match field {
                    'y' => Some(if width == 2 && !locale.japanese {
                        display_year % 100
                    } else {
                        display_year
                    }),
                    'Y' => {
                        let value = if locale.japanese {
                            display_year
                        } else {
                            week_year
                                + if locale.buddhist {
                                    if year > 0 { 543 } else { -543 }
                                } else {
                                    0
                                }
                        };
                        Some(if width == 2 && !locale.japanese {
                            value % 100
                        } else {
                            value
                        })
                    }
                    'M' | 'L' if width < 3 => Some(month),
                    'd' => Some(dom),
                    'D' => Some(day - year_start + 1),
                    'w' => Some(week),
                    'W' => Some(
                        (day - week_start(month_start, locale.first, locale.minimal)).div_euclid(7)
                            + 1,
                    ),
                    'F' => Some((day - hybrid_day(year, month, 1, locale.japanese)) / 7 + 1),
                    'u' => Some((day.rem_euclid(7)) + 1),
                    'H' => Some(hour),
                    'k' => Some(if hour == 0 { 24 } else { hour }),
                    'K' => Some(hour % 12),
                    'h' => Some(if hour % 12 == 0 { 12 } else { hour % 12 }),
                    'm' => Some(millis / 60000 % 60),
                    's' => Some(millis / 1000 % 60),
                    'S' => Some(millis % 1000),
                    _ => None,
                };
                if let Some(value) = numeric {
                    if locale.japanese && matches!(field, 'y' | 'Y') && value == 1 && width >= 4 {
                        output.push_str(&locale.symbols.first_year_long);
                        continue;
                    }
                    let effective_width =
                        if locale.japanese && matches!(field, 'y' | 'Y') && width != 2 {
                            1
                        } else {
                            width
                        };
                    output.push_str(&number(value, effective_width, locale.numbers)?);
                } else {
                    output.push_str(&format_text(
                        data, &locale, field, width, month, day, hour, era, offset, daylight, zone,
                        standalone,
                    )?);
                }
            }
        }
    }
    Ok(output)
}

fn calendar_year(year: i64, day: i64, japanese: bool, buddhist: bool) -> (i64, i64, Option<i64>) {
    if japanese {
        for (era, y, m, d) in [
            (5, 2019, 5, 1),
            (4, 1989, 1, 8),
            (3, 1926, 12, 25),
            (2, 1912, 7, 30),
            (1, 1868, 1, 1),
        ] {
            let beginning = day_number(y, m, d, true);
            if day >= beginning {
                return (era, year - y + 1, (year == y).then_some(beginning));
            }
        }
        (0, year, None)
    } else {
        let value = if year > 0 { year } else { 1 - year } + if buddhist { 543 } else { 0 };
        (i64::from(year > 0), value, None)
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "formatting context consists of independent calendar fields"
)]
fn format_text(
    data: &Database,
    locale: &Selection<'_>,
    field: char,
    width: usize,
    month: i64,
    day: i64,
    hour: i64,
    era: i64,
    offset: i32,
    daylight: bool,
    zone: &str,
    alone: bool,
) -> Result<String> {
    let symbols = locale.symbols;
    let value = match field {
        'M' | 'L' => text(
            match (field == 'L', alone, width == 3) {
                (true, _, true) => &symbols.standalone_short,
                (true, _, false) => &symbols.standalone,
                (_, true, true) => &symbols.months_short_alone,
                (_, true, false) => &symbols.months_alone,
                (_, _, true) => &symbols.months_short,
                _ => &symbols.months,
            },
            month - 1,
        )?,
        'E' => text(
            if width < 4 {
                &symbols.weekdays_short
            } else {
                &symbols.weekdays
            },
            (day + 1).rem_euclid(7),
        )?,
        'a' => text(&symbols.am_pm, hour / 12)?,
        'G' => (if width >= 4 {
            &symbols.eras_long
        } else {
            &symbols.eras
        })
        .get(&era.to_string())
        .map(String::as_str)
        .ok_or_else(|| invalid("missing calendar era"))?,
        'Z' => return Ok(numeric_zone(offset, false, false)),
        'X' if offset == 0 => "Z",
        'X' => return Ok(numeric_zone(offset, width == 3, width == 1)),
        'z' => {
            let names = data
                .zone_names
                .get(locale.tag)
                .and_then(|names| names.get(zone))
                .and_then(|index| data.name_lists.get(*index));
            let value = names
                .and_then(|names| names.get(usize::from(daylight) * 2 + usize::from(width < 4)))
                .cloned()
                .unwrap_or_else(|| format!("GMT{}", numeric_zone(offset, true, false)));
            if value.contains(':') && data.zones.contains_key(zone) {
                let source = u32::from(
                    symbols
                        .number
                        .zero
                        .chars()
                        .next()
                        .ok_or_else(|| invalid("empty digit"))?,
                );
                let target = u32::from(
                    locale
                        .numbers
                        .zero
                        .chars()
                        .next()
                        .ok_or_else(|| invalid("empty digit"))?,
                );
                return value
                    .chars()
                    .map(|ch| {
                        let digit = u32::from(ch)
                            .checked_sub(source)
                            .filter(|digit| *digit < 10)
                            .or_else(|| ch.to_digit(10));
                        digit.map_or(Ok(ch), |digit| {
                            char::from_u32(target + digit)
                                .ok_or_else(|| invalid("invalid timezone digit"))
                        })
                    })
                    .collect();
            }
            return Ok(value);
        }
        _ => return Err(invalid("unsupported date text field")),
    };
    Ok(value.to_owned())
}
