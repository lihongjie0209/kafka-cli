//! Explicit locale/calendar differential; Java is only an independent test oracle.
use std::{fmt::Write as _, fs, io::Read as _, process::Command};

use base64::{Engine as _, engine::general_purpose::STANDARD};

fn catalog_cases(cases: &mut String) {
    let mut json = Vec::new();
    flate2::read::GzDecoder::new(include_bytes!("../src/perf_locale_data.json.gz").as_slice())
        .read_to_end(&mut json)
        .unwrap();
    let data: serde_json::Value = serde_json::from_slice(&json).unwrap();
    for locale in data["locales"].as_object().unwrap().keys() {
        for timestamp in [
            -62_167_219_200_000_i64,
            -1,
            1_556_668_800_000,
            1_710_054_000_000,
        ] {
            for pattern in [
                "G yyyy Y w W F D u MMMM MMM LLLL EEEE a",
                "MMMM 'month'",
                "LLLL",
            ] {
                writeln!(cases, "{locale}\tUTC\t{timestamp}\t{pattern}").unwrap();
            }
        }
    }
    for zone in data["zones"].as_object().unwrap().keys() {
        for timestamp in [
            i64::MIN,
            -2_208_988_800_001,
            -1,
            0,
            1_710_054_000_000,
            1_730_613_600_000,
            26_192_246_400_000,
            i64::MAX,
        ] {
            writeln!(
                cases,
                "en-US\t{zone}\t{timestamp}\tG yyyy-MM-dd EEEE HH:mm:ss.SSS Z z zzzz"
            )
            .unwrap();
        }
    }
}

fn extension_cases(cases: &mut String) {
    for locale in [
        "en-US",
        "en-GB",
        "ru-RU",
        "pl-PL",
        "zh-CN",
        "ar-EG",
        "fa-IR",
        "bn-BD",
        "th-TH",
        "ja-JP-u-ca-japanese",
        "en-US-u-ca-japanese",
        "en-US-u-ca-buddhist",
        "ar-EG-u-nu-latn",
        "en-US-u-nu-thai",
        "en-US-u-fw-mon",
        "en-US-u-rg-gbzzzz",
        "en-GB-u-fw-sun",
        "ja-JP-u-ca-japanese-nu-thai",
        "und-u-ca-gregory",
    ] {
        for zone in [
            "UTC",
            "Asia/Shanghai",
            "Europe/London",
            "America/New_York",
            "GMT+05:45",
            "GMT-0330",
        ] {
            for timestamp in [
                i64::MIN,
                i64::MIN + 1,
                i64::MIN + 86_400_000,
                -62_167_219_200_000,
                -12_219_292_800_000,
                -12_219_206_400_000,
                -3_217_516_800_000,
                -1,
                0,
                600_220_800_000,
                1_556_668_800_000,
                1_710_054_000_000,
                253_402_300_800_000,
                i64::MAX,
                i64::MAX - 86_400_000,
            ] {
                for pattern in [
                    "G yyyy yy Y YY YYYY w W F D u MM dd HH kk KK hh mm ss SSS Z XXX",
                    "GGGG y MMMM MMM LLLL LLL EEEE EEE a z zzzz",
                    "MMMM",
                    "LLLL",
                ] {
                    writeln!(cases, "{locale}\t{zone}\t{timestamp}\t{pattern}").unwrap();
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a JDK test oracle, not needed by the native formatter"]
fn locale_and_calendar_match_java() {
    let root = tempfile::tempdir().expect("fixture directory");
    let mut cases = String::new();
    extension_cases(&mut cases);
    catalog_cases(&mut cases);
    let input = root.path().join("cases.tsv");
    fs::write(&input, &cases).expect("case input");
    let oracle = Command::new("java")
        .arg("-Xmx256m")
        .arg(format!(
            "{}/tests/fixtures/PerfCalendarOracle.java",
            env!("CARGO_MANIFEST_DIR")
        ))
        .arg(&input)
        .output()
        .expect("launch Java oracle");
    assert!(
        oracle.status.success(),
        "{}",
        String::from_utf8_lossy(&oracle.stderr)
    );
    let output = String::from_utf8(oracle.stdout).expect("base64 oracle output");
    let expected = output.lines().collect::<Vec<_>>();
    assert_eq!(cases.lines().count(), expected.len());
    let mut mismatches = Vec::new();
    for (case, encoded) in cases.lines().zip(expected) {
        let fields = case.splitn(4, '\t').collect::<Vec<_>>();
        let actual = kafka_cli::perf_date::format_with_locale(
            fields[2].parse().unwrap(),
            fields[3],
            fields[0],
            fields[1],
        );
        let expected = String::from_utf8(STANDARD.decode(encoded).expect("base64")).unwrap();
        if actual.as_ref().ok() != Some(&expected) {
            mismatches.push(format!("{case}\nJava: {expected:?}\nRust: {actual:?}"));
        }
    }
    let report = root.path().join("mismatches.txt");
    fs::write(&report, mismatches.join("\n\n")).unwrap();
    if !mismatches.is_empty() {
        let retained = root.keep();
        panic!(
            "{} differences; full report {}\n{}",
            mismatches.len(),
            retained.display(),
            mismatches
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n\n")
        );
    }
    println!(
        "PASS {} explicit locale/calendar/timezone cases",
        cases.lines().count()
    );
}
