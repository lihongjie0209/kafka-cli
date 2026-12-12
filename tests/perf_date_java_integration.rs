//! Opt-in JDK differential. Child processes isolate chrono's local timezone cache.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{fs, process::Command};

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
fn perf_date_matches_simple_date_format() {
    let root = tempfile::tempdir().expect("temporary fixture");
    let cases = root.path().join("cases.tsv");
    let timestamps = [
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
    println!("PASS {compared} SimpleDateFormat differential cases across seven timezones");
}
