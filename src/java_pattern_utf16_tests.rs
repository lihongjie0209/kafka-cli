//! Actual JDK UTF-16 Matcher/Pattern oracle, including unpaired input units.
use super::JavaPattern;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{
    fmt::Write as _,
    io::Write as _,
    process::{Command, Stdio},
};

fn hex(units: &[u16]) -> String {
    let mut result = String::new();
    for unit in units {
        write!(result, "{unit:04X}").unwrap();
    }
    result
}

fn cases() -> Vec<(&'static str, Vec<u16>, i32)> {
    let patterns = [
        "",
        r"(?=.)",
        r"(?s)(?=.)",
        r"(?=.)|$",
        r"(?<=.)",
        r"(?s)(?<=.)",
        r"(?<!.)",
        r"(?=🙂)",
        r"(?<=🙂)",
        r"(?<!🙂)",
        r"(?=(.))",
        r"(?<=(.))",
        r"(?<!(.))",
        r"(?=(\p{Cs}))",
        r"\p{Cs}",
        r"\P{Cs}",
        r"[\uD800-\uDFFF]",
        r"\uD83D",
        r"\uDE42",
        r"\x{D83D}",
        r"\x{DE42}",
        r"\uD83D\uDE42",
        r"[\uD83D\uDE42]",
        r"\A|(?=\uDE42)",
        r"\A|(?=\p{Cs})",
        r"\G(?=.)|\uDE42",
        r"(?:)|.",
        r"(.)\1",
        r"(?i)(.)\1",
        r"(?iu)(.)\1",
        r"(?=.)a?|(?<=.)",
        r"(?U)\b",
        r"(?U)\B",
        r"\b",
        r"\B",
        r"\G",
        r"\G.",
        r"\G.*?",
        r"\p{InHighSurrogates}",
        r"\p{InLowSurrogates}",
        r"\A|\p{javaDefined}",
        r"[\x{D800}-\x{E000}]",
        r"[^\uD800-\uDFFF]",
        r"\x{110000}",
        r"\u12",
        r"\x{D800",
        r"(?=.{1,2})",
        r"(?<=.{1,2})",
        r"\x{F0000}",
        r"(?:(?=.)|(?<=.))",
        r"(?<=(\uD83D\uDE42))",
        r"(?<=(\p{Cs}))",
        r"(?<=(.))|🙂",
        r"(?<=(.))|\x{1F642}",
        r"(?<=(.))a?",
        r"(?U)\w",
        r"(?U)(?<=\w)",
        r"(?i)(?<=a)|(?=.)",
    ];
    let mut inputs = [
        "",
        "a",
        "ab",
        "🙂",
        "🙂a🙂",
        "a🙂b",
        "𐐀𐐨",
        "🙂🙂",
        "a\u{301}🙂",
        "\u{301}🙂",
        "🙂\u{200d}🙂",
        "\u{f0000}a",
        "\0a",
        "\r\n🙂",
    ]
    .iter()
    .map(|text| text.encode_utf16().collect::<Vec<_>>())
    .collect::<Vec<_>>();
    inputs.extend([
        vec![0xd800],
        vec![0xdc00],
        vec![0xd83d],
        vec![0xde42],
        vec![0xd83d, 0xde42, 0xde42],
        vec![0xd83d, 0xd83d, 0xde42],
        vec![0xdc00, 0x61, 0xd800],
        vec![0xd800, 0xdc00, 0xd800],
        vec![0xdfff, 0xdbff, 0xdfff],
    ]);
    patterns
        .into_iter()
        .flat_map(|pattern| {
            inputs.iter().flat_map(move |units| {
                [0, -1, 1, 2, 3, -2].map(|limit| (pattern, units.clone(), limit))
            })
        })
        .collect()
}

fn java_output(class: &str, requests: Vec<u8>) -> String {
    let directory = tempfile::tempdir().unwrap();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{class}.java"));
    let mut classpath = directory.path().display().to_string();
    if class == "JavaHeaderUtf16Oracle" {
        let home = std::env::var("KAFKA_HOME")
            .expect("KAFKA_HOME must name the official Kafka distribution");
        write!(classpath, ":{home}/libs/*").unwrap();
    }
    assert!(
        Command::new("javac")
            .args(["-J-Xmx128m", "-J-XX:ActiveProcessorCount=2", "-cp"])
            .arg(&classpath)
            .arg("-d")
            .arg(directory.path())
            .arg(source)
            .status()
            .unwrap()
            .success()
    );
    let mut child = Command::new("java")
        .args(["-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp"])
        .arg(&classpath)
        .arg(class)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&requests).unwrap());
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "requires official KAFKA_HOME and Java/javac; runtime remains Rust"]
fn actual_kafka_header_utf16_oracle() {
    let mut cases = Vec::new();
    for pattern in ["", r"(?=.)", r"\A|(?=\uDE42)", ",", r"(?<=.)"] {
        for headers in ["🙂a🙂", "🙂:v", "🙂:?", "a:v,b:w", "?:v", "a:?", ""] {
            for separator in ["?", ":"] {
                for marker in [None, Some("NULL")] {
                    for ignore in [false, true] {
                        cases.push((pattern, headers, separator, marker, ignore));
                    }
                }
            }
        }
    }
    // The raw low-surrogate key must not be mistaken for the UTF-8 '?' marker.
    cases.push((r"\A|(?=\uDE42)", "🙂:v", ":", Some("?"), true));
    let mut requests = Vec::new();
    for (pattern, headers, separator, marker, ignore) in &cases {
        writeln!(
            requests,
            "{}\t{}\t{}\t{}\t{ignore}",
            STANDARD.encode(pattern),
            STANDARD.encode(headers),
            STANDARD.encode(separator),
            marker.map_or_else(|| "-".into(), |s| STANDARD.encode(s))
        )
        .unwrap();
    }
    let output = java_output("JavaHeaderUtf16Oracle", requests);
    assert_eq!(output.lines().count(), cases.len());
    for ((pattern, headers, separator, marker, ignore), expected) in
        cases.iter().zip(output.lines())
    {
        let actual = JavaPattern::new(pattern)
            .unwrap()
            .split_header_fields(headers, separator, *marker, *ignore)
            .map_or_else(
                |_| "ERROR".into(),
                |pairs| {
                    pairs
                        .iter()
                        .map(|(key, value)| {
                            format!(
                                "{}:{}",
                                STANDARD.encode(key),
                                value
                                    .as_ref()
                                    .map_or_else(|| "-".into(), |s| STANDARD.encode(s))
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("|")
                },
            );
        assert_eq!(
            actual, expected,
            "pattern={pattern:?} headers={headers:?} separator={separator:?} marker={marker:?} ignore={ignore}"
        );
    }
    eprintln!(
        "Actual Kafka LineMessageReader passed {} UTF16 header cases",
        cases.len()
    );
}

fn native_result(pattern: &str, units: &[u16], limit: i32) -> String {
    let Ok(regex) = java_regex::Regex::new(pattern) else {
        return "COMPILE_ERROR".into();
    };
    let parts = regex.try_split_utf16(units, limit).unwrap();
    let matches = regex
        .try_find_utf16(units)
        .unwrap()
        .iter()
        .map(|found| {
            let mut text = format!(
                "{}:{}:{}",
                found.start,
                found.end,
                STANDARD.encode(&found.matched_text)
            );
            for (position, group) in found.group_positions.iter().zip(&found.groups) {
                match (position, group) {
                    (Some((start, end)), Some(group)) => {
                        write!(text, "/{start}:{end}:{}", STANDARD.encode(group)).unwrap();
                    }
                    (None, None) => text.push_str("/n"),
                    _ => panic!("inconsistent capture"),
                }
            }
            text
        })
        .collect::<Vec<_>>()
        .join("|");
    format!(
        "{}\t{}\t{}\t{matches}",
        regex.try_matches_utf16(units).unwrap(),
        parts.len(),
        parts
            .iter()
            .map(|part| hex(part))
            .collect::<Vec<_>>()
            .join(",")
    )
}

#[test]
#[ignore = "requires Java/javac; production is entirely native Rust"]
fn real_utf16_matcher_split_and_capture_oracle() {
    let cases = cases();
    let mut requests = Vec::new();
    for (pattern, units, limit) in &cases {
        writeln!(
            requests,
            "{}\t{}\t{limit}",
            STANDARD.encode(pattern),
            hex(units)
        )
        .unwrap();
    }
    let output = java_output("JavaUtf16PatternOracle", requests);
    let lines = output.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), cases.len());
    let mut differences = Vec::new();
    for ((pattern, units, limit), expected) in cases.iter().zip(lines) {
        let actual = native_result(pattern, units, *limit);
        if actual != expected {
            differences.push(format!(
                "{pattern:?}/{} limit={limit}: native={actual:?} java={expected:?}",
                hex(units)
            ));
        }
    }
    assert!(
        differences.is_empty(),
        "{} differences over {} cases:\n{}",
        differences.len(),
        cases.len(),
        differences
            .iter()
            .take(80)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    eprintln!(
        "UTF16 actual Java oracle passed {} split/matches/find/capture cases",
        cases.len()
    );
}

#[test]
fn header_units_survive_separator_and_null_marker_checks() {
    let all = JavaPattern::new("").unwrap();
    assert_eq!(
        all.split_header_fields("🙂a🙂", "?", None, true).unwrap(),
        vec![
            ("?".into(), None),
            ("?".into(), None),
            ("a".into(), None),
            ("?".into(), None),
            ("?".into(), None)
        ]
    );
    assert!(all.split_header_fields("🙂", "?", None, false).is_err());
    let split = JavaPattern::new(r"\A|(?=\uDE42)").unwrap();
    assert_eq!(
        split
            .split_header_fields("🙂:v", ":", Some("?"), true)
            .unwrap(),
        vec![("?".into(), None), ("?".into(), Some("v".into()))]
    );
}
