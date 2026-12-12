//! Opt-in JDK differential. Child processes isolate chrono's local timezone cache.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{NaiveDate, TimeZone, Utc};
use std::{fmt::Write as _, fs, process::Command};

#[test]
#[ignore = "test helper launched by the Java oracle differential"]
fn perf_date_child() {
    let Some(path) = std::env::var_os("PERF_DATE_CASES") else {
        return;
    };
    let cases = fs::read_to_string(path).expect("cases");
    let results: Vec<Option<String>> = cases
        .lines()
        .map(|line| {
            let (ms, pattern) = line.split_once('\t').expect("case fields");
            kafka_cli::perf_date::format_local(ms.parse().expect("milliseconds"), pattern).ok()
        })
        .collect();
    fs::write(
        std::env::var_os("PERF_DATE_RESULTS").expect("output"),
        serde_json::to_vec(&results).expect("json"),
    )
    .expect("write");
}

#[test]
#[ignore = "requires JDK 11+ test oracle; runtime formatting is entirely Rust"]
#[expect(
    clippy::too_many_lines,
    reason = "keep the timestamp/pattern/timezone differential matrix visible together"
)]
fn perf_date_matches_simple_date_format() {
    let root = tempfile::tempdir().expect("temporary fixture");
    let cases = root.path().join("cases.tsv");
    let mut timestamps = vec![
        -1001_i64,
        -1000,
        -999,
        -1,
        0,
        1,
        7,
        99,
        100,
        999,
        1000,
        1_704_067_199_999,
        1_710_053_999_999,
        1_710_054_000_000,
        1_730_613_599_999,
        1_730_613_600_000,
    ];
    for year in [
        1900, 1944, 1950, 1968, 1969, 1970, 1990, 1999, 2000, 2015, 2016, 2017, 2020, 2021, 2024,
        2100, 9999, 10000,
    ] {
        let jan = Utc
            .with_ymd_and_hms(year, 1, 1, 0, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        for delta in [-1_i64, 0, 1, 86_400_000, 3 * 86_400_000, 6 * 86_400_000] {
            if jan + delta >= -2_208_988_800_000 {
                timestamps.push(jan + delta);
            }
        }
        let end = Utc
            .with_ymd_and_hms(year, 12, 25, 0, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        for day in 0..7 {
            timestamps.push(end + day * 86_400_000);
        }
    }
    // Leap/non-leap centuries, sixth week of month, and exact DST boundaries.
    for (year, month, day) in [
        (1900, 3, 1),
        (1944, 7, 1),
        (1950, 7, 1),
        (1990, 7, 1),
        (2000, 2, 29),
        (2100, 3, 1),
        (2021, 5, 31),
    ] {
        timestamps.push(
            Utc.with_ymd_and_hms(year, month, day, 0, 0, 0)
                .single()
                .unwrap()
                .timestamp_millis(),
        );
    }
    for transition in [
        1_710_054_000_000_i64,
        1_730_613_600_000,
        1_711_846_800_000,
        1_729_990_800_000,
    ] {
        for delta in [-1, 0, 1] {
            timestamps.push(transition + delta);
        }
    }
    timestamps.sort_unstable();
    timestamps.dedup();
    let patterns = [
        "yyyy-MM-dd HH:mm:ss:SSS",
        "y yy yyy yyyy M MM MMM MMMM d dd",
        "H HH h hh K KK k kk m mm s ss a",
        "S SS SSS SSSS SSSSS",
        "yyyy-MM-dd'T'HH:mm:ss.SSSXXX",
        "'yyyy MM SSS' 'it''s' '' '%' %",
        "Z ZZ ZZZZ X XX XXX",
        "z zzzz",
        "E EEE EEEE D DDD u",
        "G GGGG GGGGG y yy Y YY YYY YYYY w ww www W WW F FF",
        "M MM MMM MMMM L LL LLL LLLL LLLLL",
        "yyyy-MM-dd 'US week' YYYY-'W'ww 'month' W 'ordinal weekday' F D u EEEE",
        "'时间' yyyy/MM/dd",
        "Q",
        "XXXX",
        "yyyy 'unterminated",
    ];
    let input = timestamps
        .iter()
        .flat_map(|ms| {
            patterns
                .iter()
                .map(move |pattern| format!("{ms}\t{pattern}\n"))
        })
        .collect::<String>();
    fs::write(&cases, &input).expect("write cases");
    let mut compared = 0;
    for zone in [
        "UTC",
        "Asia/Shanghai",
        "Asia/Tokyo",
        "Asia/Kolkata",
        "America/New_York",
        "America/Los_Angeles",
        "Europe/Berlin",
        "Europe/London",
    ] {
        let official = Command::new("java")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/PerfDateOracle.java"
            ))
            .arg(zone)
            .arg(&cases)
            .output()
            .expect("Java test oracle");
        assert!(
            official.status.success(),
            "{}",
            String::from_utf8_lossy(&official.stderr)
        );
        let output = root.path().join("native.json");
        let native = Command::new(std::env::current_exe().expect("test executable"))
            .args(["--ignored", "--exact", "perf_date_child"])
            .env("TZ", zone)
            .env("PERF_DATE_CASES", &cases)
            .env("PERF_DATE_RESULTS", &output)
            .output()
            .expect("native child");
        assert!(
            native.status.success(),
            "{}",
            String::from_utf8_lossy(&native.stderr)
        );
        let actual: Vec<Option<String>> =
            serde_json::from_slice(&fs::read(&output).expect("native output")).expect("json");
        let expected: Vec<Option<String>> = String::from_utf8(official.stdout)
            .expect("oracle utf8")
            .lines()
            .map(|line| {
                (line != "ERROR").then(|| {
                    String::from_utf8(STANDARD.decode(line).expect("base64")).expect("oracle value")
                })
            })
            .collect();
        assert_eq!(actual.len(), expected.len());
        for ((case, native), java) in input.lines().zip(actual).zip(expected) {
            assert_eq!(native, java, "timezone={zone}, case={case}");
            compared += 1;
        }
    }
    println!("PASS {compared} SimpleDateFormat differential cases across eight timezones");
}

#[test]
#[ignore = "requires JDK 11+ oracle; verifies historical scope and deterministic Locale.US"]
#[expect(
    clippy::too_many_lines,
    reason = "explicit locale and rejection matrices are one isolated oracle scenario"
)]
fn perf_date_history_and_locale_boundaries() {
    let root = tempfile::tempdir().unwrap();
    let cases = root.path().join("cases.tsv");
    let format = "G yyyy YYYY ww W F D u MMMM LLLL EEEE HH:mm:ss.SSS Z zzzz";
    let mut input = String::new();
    for year in [1583, 1600, 1700, 1800, 1899] {
        let ms = Utc
            .with_ymd_and_hms(year, 12, 31, 23, 59, 59)
            .single()
            .unwrap()
            .timestamp_millis();
        writeln!(input, "{ms}\t{format}").unwrap();
    }
    fs::write(&cases, &input).unwrap();
    let java = Command::new("java")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/PerfDateOracle.java"
        ))
        .args(["UTC", cases.to_str().unwrap(), "th-TH"])
        .output()
        .unwrap();
    assert!(
        java.status.success(),
        "{}",
        String::from_utf8_lossy(&java.stderr)
    );
    let expected: Vec<Option<String>> = String::from_utf8(java.stdout)
        .unwrap()
        .lines()
        .map(|line| Some(String::from_utf8(STANDARD.decode(line).unwrap()).unwrap()))
        .collect();
    let output = root.path().join("result.json");
    for locale in ["C", "fr_FR.UTF-8", "th_TH.UTF-8", "ja_JP.UTF-8"] {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "perf_date_child"])
            .env("TZ", "UTC")
            .env("LANG", locale)
            .env("LC_ALL", locale)
            .env("PERF_DATE_CASES", &cases)
            .env("PERF_DATE_RESULTS", &output)
            .output()
            .unwrap();
        assert!(child.status.success());
        let actual: Vec<Option<String>> =
            serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(
            actual, expected,
            "explicit Locale.US with host locale={locale}"
        );
    }
    let before_cutover = Utc
        .with_ymd_and_hms(1582, 10, 15, 0, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let historical = Utc
        .with_ymd_and_hms(1850, 1, 1, 0, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let epoch_1900 = -2_208_988_800_000_i64;
    let bce = Utc
        .with_ymd_and_hms(0, 1, 1, 0, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    // These formerly rejected dates now use native mixed-calendar arithmetic
    // and the frozen legacy timezone rules rather than OS historical offsets.
    for (zone, rejected) in [
        ("UTC", vec![before_cutover, bce, i64::MIN, i64::MAX]),
        (
            "America/New_York",
            vec![
                before_cutover,
                bce,
                historical,
                epoch_1900 - 1,
                i64::MIN,
                i64::MAX,
            ],
        ),
        (
            "Asia/Kolkata",
            vec![chrono::DateTime::<Utc>::MAX_UTC.timestamp_millis()],
        ),
    ] {
        let mut input = String::new();
        for ms in &rejected {
            writeln!(input, "{ms}\t{format}").unwrap();
        }
        fs::write(&cases, input).unwrap();
        let java = Command::new("java")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/PerfDateOracle.java"
            ))
            .args([zone, cases.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(java.status.success());
        let java_values = String::from_utf8(java.stdout).unwrap();
        assert_eq!(java_values.lines().count(), rejected.len());
        assert!(
            java_values.lines().all(|value| value != "ERROR"),
            "all historical oracle dates are valid"
        );
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "perf_date_child"])
            .env("TZ", zone)
            .env("PERF_DATE_CASES", &cases)
            .env("PERF_DATE_RESULTS", &output)
            .output()
            .unwrap();
        assert!(child.status.success(), "no panic at zone={zone}");
        let actual: Vec<Option<String>> =
            serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        let expected = java_values
            .lines()
            .map(|value| Some(String::from_utf8(STANDARD.decode(value).unwrap()).unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(
            actual, expected,
            "historical/complete-range parity at zone={zone}"
        );
    }
    assert!(NaiveDate::from_ymd_opt(10000, 1, 1).is_some());
    println!(
        "PASS historical UTC, four host locales, mixed-calendar/BCE/historical-zone/full-range parity"
    );
}
