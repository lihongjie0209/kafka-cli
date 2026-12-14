//! Actual official Kafka `StringDeserializer` oracle for native JDK charsets.
use super::{canonical, catalog, decode, lookup};
type Case = (&'static str, Vec<u8>);
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{
    io::{BufRead as _, BufReader, BufWriter, Write as _},
    process::{Command, Stdio},
};

fn multibyte_cases(name: &'static str, cases: &mut Vec<Case>) {
    for first in 0..=255 {
        for second in 0..=255 {
            cases.push((name, vec![first, second]));
        }
    }
    if name == "GB18030" {
        for first in 0x81..=0xfe {
            for second in 0x30..=0x39 {
                for third in 0x81..=0xfe {
                    for fourth in 0x30..=0x39 {
                        cases.push((name, vec![first, second, third, fourth]));
                    }
                }
            }
        }
    }
    if matches!(
        name,
        "EUC-JP" | "x-euc-jp-linux" | "x-eucJP-Open" | "x-IBM29626C" | "x-IBM33722"
    ) {
        for second in 0xa1..=0xfe {
            for third in 0xa1..=0xfe {
                cases.push((name, vec![0x8f, second, third]));
            }
        }
    }
    if matches!(name, "x-EUC-TW" | "x-IBM964") {
        for plane in 0xa1..=0xb0 {
            for third in 0xa1..=0xfe {
                for fourth in 0xa1..=0xfe {
                    cases.push((name, vec![0x8e, plane, third, fourth]));
                }
            }
        }
    }
}

fn iscii_cases(name: &'static str, cases: &mut Vec<Case>) {
    for first in 0..=255 {
        for second in 0..=255 {
            cases.push((name, vec![first, second]));
            for third in [0xe8, 0xe9, 0xef, 0xf0] {
                cases.push((name, vec![first, second, third]));
            }
        }
    }
}

fn stateful_prefixes(name: &str) -> Vec<Vec<u8>> {
    if name.starts_with("x-IBM") {
        return vec![vec![14]];
    }
    let mut prefixes = vec![vec![27], vec![27, b'$']];
    if name.contains("JP") || name.contains("jp") || name.contains("5022") {
        prefixes.extend([
            vec![27, b'(', b'B'],
            vec![27, b'(', b'J'],
            vec![27, b'(', b'I'],
            vec![27, b'$', b'B'],
            vec![27, b'$', b'@'],
            vec![27, b'$', b'(', b'D'],
            vec![14],
        ]);
    } else if name.contains("CN") {
        prefixes.extend([
            vec![14],
            vec![27, b'$', b')', b'A', 14],
            vec![27, b'$', b')', b'G', 14],
            vec![27, b'N'],
            vec![27, b'O'],
            vec![27, b'$', b'*', b'H', 27, b'N'],
            vec![27, b'$', b'+', b'I', 27, b'O'],
        ]);
    } else {
        prefixes.extend([
            vec![14],
            vec![27, b'$', b')', b'C', 14],
            vec![27, b'N'],
            vec![27, b'O'],
        ]);
    }
    prefixes
}

fn stateful_cases(name: &'static str, cases: &mut Vec<Case>) {
    multibyte_cases(name, cases);
    let prefixes = stateful_prefixes(name);
    for prefix in &prefixes {
        for first in 0..=255 {
            for second in 0..=255 {
                let mut bytes = prefix.clone();
                bytes.extend_from_slice(&[first, second]);
                cases.push((name, bytes));
            }
        }
    }
    for first in &prefixes {
        for second in &prefixes {
            for payload in [
                &b"\\~"[..],
                &b"!!"[..],
                &[0xff, 0xff][..],
                &[14, 15, 14, 15][..],
            ] {
                let mut bytes = first.clone();
                bytes.extend_from_slice(second);
                bytes.extend_from_slice(&[14, 15]);
                bytes.extend_from_slice(payload);
                cases.push((name, bytes));
            }
        }
    }
    if name.contains("CN") {
        for marker in [b'N', b'O', b'x'] {
            for pair in [[0x21, 0x21], [14, 15], [0xff, 0xff]] {
                let mut bytes = vec![27, b'$', b')', b'G', 14, 27, marker];
                bytes.extend_from_slice(&pair);
                bytes.extend_from_slice(b"\\~");
                cases.push((name, bytes));
            }
        }
    }
}

fn autodetect_cases(name: &'static str, cases: &mut Vec<Case>) {
    multibyte_cases(name, cases);
    for middle in [27, 14, 15, 0x8e, 0x8f, 0xa4, 0xff] {
        for first in 0..=255 {
            for last in 0..=255 {
                cases.push((name, vec![first, middle, last]));
            }
        }
    }
    for prefix in [
        &b"ASCII"[..],
        &[14, 15][..],
        &b"\x1b$B"[..],
        &b"\x1b(B"[..],
        &b"\x1b(J"[..],
        &b"\x1b(I"[..],
    ] {
        for payload in [
            &[0xa4, 0xa2][..],
            &[0xa4, 0xa2, 0xa4, 0xa4][..],
            &[0x8e, 0xa6, 0x8e, 0xa8][..],
            &[0x82, 0xa0, 0x82, 0xa2][..],
            &[0x8f, 0xa2, 0xaf][..],
            &[0xff, 27, 0x8f, 0x80][..],
        ] {
            for width in 0..=payload.len() {
                let mut bytes = prefix.to_vec();
                bytes.extend_from_slice(&payload[..width]);
                cases.push((name, bytes));
            }
        }
    }
}

fn random_cases(name: &'static str, cases: &mut Vec<Case>) {
    let mut seed = 0x15ab_cafe_1234_5678_u64;
    for width in 0..=12 {
        for _ in 0..128 {
            let bytes = (0..width)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    seed.to_le_bytes()[0]
                })
                .collect();
            cases.push((name, bytes));
        }
    }
}

fn cases(filter: Option<&str>) -> Vec<Case> {
    let mut cases = Vec::new();
    for charset in catalog().unwrap() {
        if lookup(&charset.name).is_err()
            || filter.is_some_and(|name| name != charset.name && name != charset.kind.as_str())
        {
            continue;
        }
        for name in std::iter::once(&charset.name).chain(&charset.aliases) {
            cases.push((name.as_str(), vec![0, 65, 0x80, 0xff]));
        }
        match charset.kind.as_str() {
            "autodetect" => autodetect_cases(&charset.name, &mut cases),
            "stateful" => stateful_cases(&charset.name, &mut cases),
            "iscii" => iscii_cases(&charset.name, &mut cases),
            "multibyte" => multibyte_cases(&charset.name, &mut cases),
            "single_byte" => {
                for byte in 0..=255 {
                    cases.push((charset.name.as_str(), vec![byte]));
                }
                cases.push((charset.name.as_str(), (0..=255).collect()));
            }
            "utf32" => {
                for codepoint in [
                    0,
                    65,
                    0xfeff,
                    0xfffe,
                    0xd7ff,
                    0xd800,
                    0xdbff,
                    0xdc00,
                    0xdfff,
                    0xe000,
                    0xffff,
                    0x10000,
                    0x1f642,
                    0x0010_ffff,
                    0x0011_0000,
                    u32::MAX,
                ] {
                    for bytes in [codepoint.to_be_bytes(), codepoint.to_le_bytes()] {
                        for width in 0..=4 {
                            cases.push((charset.name.as_str(), bytes[..width].to_vec()));
                        }
                    }
                }
                for bytes in [
                    vec![0, 0, 0xd8, 0, 0, 0, 0xdc, 0],
                    vec![0, 0, 0xfe, 0xff, 0, 0, 0, 65],
                    vec![0xff, 0xfe, 0, 0, 65, 0, 0, 0],
                ] {
                    cases.push((charset.name.as_str(), bytes));
                }
            }
            "unicode" => {
                for bytes in [
                    vec![0xfe, 0xff, 0, 65],
                    vec![0xff, 0xfe, 65, 0],
                    vec![0xd8, 0, 0, 65],
                    vec![0, 0xdc, 65, 0],
                    vec![0xed, 0xa0, 0x80],
                    vec![0xf0, 0x9f, 0x99, 0x82],
                ] {
                    cases.push((charset.name.as_str(), bytes));
                }
            }
            "cesu8" => {
                for high in 0..=255 {
                    for low in 0..=255 {
                        cases.push((charset.name.as_str(), vec![high, low]));
                    }
                }
                for bytes in [
                    vec![0xed, 0xa0, 0x80],
                    vec![0xed, 0xb0, 0x80],
                    vec![0xed, 0xa0, 0xbd, 0xed, 0xb9, 0x82],
                    "🙂".as_bytes().to_vec(),
                ] {
                    cases.push((charset.name.as_str(), bytes));
                }
            }
            _ => unreachable!(),
        }
        if charset.kind.as_str() != "single_byte" {
            random_cases(&charset.name, &mut cases);
        }
    }
    cases
}

fn official_child(class: &str) -> (tempfile::TempDir, std::process::Child) {
    let home = std::env::var("KAFKA_OPERATIONS_TEST_HOME").expect("official Kafka home required");
    let directory = tempfile::tempdir().unwrap();
    let classpath = format!("{}:{home}/libs/*", directory.path().display());
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/fixtures/{class}.java"));
    assert!(
        Command::new("javac")
            .args([
                "-J-Xmx128m",
                "-J-XX:ActiveProcessorCount=2",
                "-proc:none",
                "-cp",
                &classpath,
                "-d"
            ])
            .arg(directory.path())
            .arg(source)
            .status()
            .unwrap()
            .success()
    );
    let child = Command::new("java")
        .args([
            "-Xmx128m",
            "-XX:ActiveProcessorCount=2",
            "-cp",
            &classpath,
            class,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    (directory, child)
}

fn official_output(requests: Vec<u8>, class: &str) -> String {
    let (_directory, mut child) = official_child(class);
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
#[ignore = "requires official Kafka jars and Java/javac; native runtime has no JVM"]
fn actual_kafka_builtin_charset_oracle() {
    compare_official(&cases(None));
}

#[test]
#[ignore = "requires official Kafka jars and Java/javac"]
fn actual_kafka_iscii_context_oracle() {
    compare_official(&cases(Some("x-ISCII91")));
}

#[test]
#[ignore = "requires official Kafka jars and Java/javac"]
fn actual_kafka_stateful_charset_oracle() {
    compare_official(&cases(Some("stateful")));
}

#[test]
#[ignore = "requires official Kafka jars and Java/javac"]
fn actual_kafka_jis_autodetect_oracle() {
    compare_official(&cases(Some("autodetect")));
}

fn compare_official(cases: &[Case]) {
    let names = cases
        .iter()
        .map(|(name, _)| *name)
        .collect::<std::collections::BTreeSet<_>>();
    let decoders = names
        .into_iter()
        .map(|name| (name, lookup(name).unwrap()))
        .collect::<std::collections::BTreeMap<_, _>>();
    let (_directory, mut child) = official_child("ConsoleDeserializerOracle");
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (count, differences) = std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            let mut writer = BufWriter::new(stdin);
            for (name, bytes) in cases {
                writeln!(
                    writer,
                    "StringDeserializer\t{name}\t{}\tvalue",
                    STANDARD.encode(bytes)
                )
                .unwrap();
            }
            writer.flush().unwrap();
        });
        let result = compare_lines(cases, &decoders, stdout);
        writer.join().unwrap();
        result
    });
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        count,
        0,
        "{count} differences of {} cases:\n{}",
        cases.len(),
        differences.join("\n")
    );
    eprintln!(
        "actual Kafka charset oracle passed {} cases across {} native canonical charsets",
        cases.len(),
        decoders
            .keys()
            .map(|name| canonical(name).unwrap())
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    );
}

fn compare_lines(
    cases: &[Case],
    decoders: &std::collections::BTreeMap<&str, super::Handle>,
    stdout: std::process::ChildStdout,
) -> (usize, Vec<String>) {
    let mut lines = BufReader::new(stdout).lines();
    let mut differences = Vec::new();
    let mut count = 0;
    for (name, bytes) in cases {
        let expected = lines
            .next()
            .expect("official oracle omitted a response")
            .unwrap();
        let actual = STANDARD.encode(decode(decoders[*name], bytes));
        if actual != expected {
            count += 1;
            if differences.len() < 40 {
                differences.push(format!(
                    "{name}/{} native={actual} java={expected}",
                    STANDARD.encode(bytes)
                ));
            }
        }
    }
    assert!(
        lines.next().is_none(),
        "official oracle produced extra responses"
    );
    (count, differences)
}

#[test]
fn native_singlebyte_utf32_cesu8_regressions() {
    assert_eq!(catalog().unwrap().len(), 173);
    assert_eq!(decode(lookup("Cp037").unwrap(), &[0xc1, 0xc2, 0xc3]), "ABC");
    assert_eq!(
        decode(
            lookup("UTF-32").unwrap(),
            &[0xff, 0xfe, 0, 0, 0x42, 0xf6, 1, 0]
        ),
        "🙂"
    );
    assert_eq!(decode(lookup("UTF-32BE").unwrap(), &[0, 0, 0xd8, 0]), "?");
    assert_eq!(
        decode(
            lookup("CESU-8").unwrap(),
            &[0xed, 0xa0, 0xbd, 0xed, 0xb9, 0x82]
        ),
        "🙂"
    );
    assert_eq!(decode(lookup("CESU-8").unwrap(), &[0xe0, 0xa0]), "\u{fffd}");
}

#[test]
#[ignore = "requires official Kafka jars and Java/javac"]
fn actual_charset_names_are_java_aliases_not_whatwg_labels() {
    let unknown = [
        "replacement",
        " UTF-8",
        "UTF-8 ",
        "\tUTF-8",
        "utf-8\n",
        "x-user-defined",
        "iso-8859-8-i",
        "csiso2022kr-unknown",
        "",
        "not-a-charset",
    ];
    let known = catalog()
        .unwrap()
        .iter()
        .filter(|charset| lookup(&charset.name).is_ok())
        .flat_map(|charset| {
            std::iter::once(charset.name.as_str()).chain(charset.aliases.iter().map(String::as_str))
        });
    let names = unknown.iter().copied().chain(known).collect::<Vec<_>>();
    let mut requests = Vec::new();
    for name in &names {
        writeln!(requests, "{}", STANDARD.encode(name)).unwrap();
    }
    let output = official_output(requests, "CharsetNameOracle");
    assert_eq!(names.len(), output.lines().count());
    for (name, expected) in names.iter().zip(output.lines()) {
        let actual = super::super::TextEncoding::parse(name).map_or_else(
            |_| "ERROR".into(),
            |encoding| STANDARD.encode(encoding.decode(b"A")),
        );
        assert_eq!(actual, expected, "label {name:?}");
    }
    for name in unknown {
        assert!(
            super::super::TextEncoding::parse(name).is_err(),
            "label {name:?}"
        );
    }
    eprintln!(
        "actual Kafka Java alias/WHATWG rejection oracle passed {} labels",
        names.len()
    );
}

#[test]
fn java_names_require_exact_aliases_without_label_trimming() {
    for name in [
        "replacement",
        " UTF-8",
        "UTF-8 ",
        "\tUTF-8",
        "utf-8\n",
        "x-user-defined",
        "iso-8859-8-i",
        "",
    ] {
        assert!(super::super::TextEncoding::parse(name).is_err(), "{name:?}");
    }
    for name in [
        "UTF8",
        "unicode-1-1-utf-8",
        "Cp037",
        "UTF_32LE_BOM",
        "MS950_HKSCS",
    ] {
        assert!(super::super::TextEncoding::parse(name).is_ok(), "{name:?}");
    }
}

#[test]
fn iscii_flush_halant_nukta_and_replacement_context() {
    let encoding = lookup("x-ISCII91").unwrap();
    assert_eq!(decode(encoding, &[0xa1, 0xe9]), "\u{950}");
    assert_eq!(decode(encoding, &[0xe8, 0xe8]), "\u{94d}\u{200c}");
    assert_eq!(decode(encoding, &[0xe8, 0xe9]), "\u{94d}\u{200d}");
    assert_eq!(decode(encoding, &[0xef, 65]), "\u{fffd}\u{fffd}");
    assert_eq!(decode(encoding, &[0xa1, 0xff]), "\u{901}\u{ffff}");
    assert_eq!(decode(encoding, &[0xa1]), "\u{901}");
    assert_eq!(decode(encoding, b"ABC"), "ABC");
}

#[test]
fn stateful_output_error_and_shift_effects() {
    for name in ["ISO-2022-CN", "x-ISO-2022-CN-CNS", "x-ISO-2022-CN-GB"] {
        let encoding = lookup(name).unwrap();
        assert_eq!(
            decode(encoding, b"\x1b$)G\x0e\x1bN\x0e\x0f\\~"),
            "\u{fffd}\u{8365}"
        );
        assert_eq!(
            decode(encoding, b"\x1b$)G\x0e\x1bO\x0e\x0f\\~"),
            "\u{fffd}\u{8365}"
        );
        assert_eq!(
            decode(encoding, b"\x1b$)G\x0e\x1bN!!\\~"),
            "\u{4e42}\u{8365}"
        );
    }
    assert_eq!(
        decode(
            lookup("ISO-2022-JP").unwrap(),
            b"\x1b$B$\x22\x0e!\x0f$$\x1b(BA"
        ),
        "\u{3042}\u{ff61}\u{3044}A"
    );
    assert_eq!(
        decode(lookup("ISO-2022-KR").unwrap(), b"\x0e0!\x0fA"),
        "\u{ac00}A"
    );
    assert_eq!(
        decode(
            lookup("x-IBM930").unwrap(),
            &[0xc1, 14, 0x42, 0x41, 15, 0xc2]
        ),
        "A\u{fffd}B"
    );
}

#[test]
fn autodetect_preserves_ascii_progress_ambiguity_and_record_reset() {
    let encoding = lookup("x-JISAutoDetect").unwrap();
    assert_eq!(
        decode(encoding, &[0xa4, 0xa2, 0xa4, 0xa4]),
        "\u{3042}\u{3044}"
    );
    assert_eq!(decode(encoding, &[0xa4, 0xa2]), "\u{ff64}\u{ff62}");
    assert_eq!(decode(encoding, b"\x0e\x1b$B$\x22"), "\x0e\u{3042}");
    assert_eq!(decode(encoding, &[0x8f]), "\u{fffd}");
    assert_eq!(decode(encoding, b"ASCII\x0e\x0f"), "ASCII\x0e\x0f");
    assert_eq!(
        catalog()
            .unwrap()
            .iter()
            .filter(|charset| lookup(&charset.name).is_ok())
            .count(),
        173
    );
}

fn windows_fact_hex(value: &str) -> Vec<u8> {
    assert_eq!(value.len() % 2, 0);
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).unwrap())
        .collect()
}

#[test]
fn windows_jis_autodetect_matches_frozen_public_jdk_and_kafka_facts() {
    let tables = super::autodetect::windows_tables_for_test().unwrap();
    let shift_jis = lookup("Shift_JIS").unwrap();
    let windows = lookup("windows-31j").unwrap();
    let mut selections = std::collections::BTreeMap::new();
    let mut differences = 0;
    let mut count = 0;
    for line in include_str!("../tests/fixtures/windows-jis/facts.tsv")
        .lines()
        .skip(1)
    {
        let fields = line.split('\t').collect::<Vec<_>>();
        assert_eq!(fields.len(), 6);
        let bytes = windows_fact_hex(fields[0]);
        let actual = super::autodetect::decode(&tables, &bytes);
        let utf16 = |value: &str| {
            value
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            utf16(&actual),
            windows_fact_hex(fields[2]),
            "Auto {}",
            fields[0]
        );
        assert_eq!(
            actual.as_bytes(),
            STANDARD.decode(fields[5]).unwrap(),
            "Kafka {}",
            fields[0]
        );
        assert_eq!(
            utf16(&decode(shift_jis, &bytes)),
            windows_fact_hex(fields[3]),
            "Shift_JIS {}",
            fields[0]
        );
        assert_eq!(
            utf16(&decode(windows, &bytes)),
            windows_fact_hex(fields[4]),
            "windows-31j {}",
            fields[0]
        );
        *selections.entry(fields[1]).or_insert(0) += 1;
        differences += usize::from(fields[3] != fields[4]);
        count += 1;
    }
    assert_eq!(count, 382);
    assert_eq!(selections.get("windows-31j"), Some(&316));
    assert_eq!(selections.get("EUC-JP"), Some(&14));
    assert_eq!(selections.get("ISO-2022-JP"), Some(&15));
    assert_eq!(selections.get("none"), Some(&37));
    assert_eq!(differences, 158);
}
