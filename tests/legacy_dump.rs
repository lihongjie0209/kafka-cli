//! Official Kafka 3.6.2 message-set bytes, independent of the native encoder.
use base64::Engine;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn dump(path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args([
            "dump-log",
            "--files",
            path.to_str().unwrap(),
            "--print-data-log",
        ])
        .output()
        .unwrap()
}

fn fields(output: &str) -> Value {
    let matcher = regex::Regex::new(
        r"\b(offset|CreateTime|LogAppendTime|NoTimestampType|keySize|valueSize|crc): (-?\d+)",
    )
    .unwrap();
    let rows = output
        .lines()
        .filter(|line| line.starts_with('|'))
        .map(|line| {
            let mut row = serde_json::Map::new();
            for capture in matcher.captures_iter(line) {
                row.insert(
                    capture[1].to_owned(),
                    json!(capture[2].parse::<i64>().unwrap()),
                );
            }
            if let Some((_, text)) = line.split_once(" key: ") {
                let (key, value) = text.split_once(" payload: ").unwrap();
                row.insert("key".into(), json!(key));
                row.insert(
                    "value".into(),
                    if value == "null" {
                        Value::Null
                    } else {
                        json!(value)
                    },
                );
            }
            Value::Object(row)
        })
        .collect::<Vec<_>>();
    Value::Array(rows)
}

#[test]
fn legacy_dump_matches_official_fields_and_rejects_corruption() {
    let corpus: Value =
        serde_json::from_str(include_str!("fixtures/legacy_official_corpus.json")).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("00000000000000000041.log");
    for fixture in corpus["fixtures"].as_array().unwrap() {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(fixture["bytes"].as_str().unwrap())
            .unwrap();
        fs::write(&path, &bytes).unwrap();
        let output = dump(&path);
        assert!(
            output.status.success(),
            "{}: {}",
            fixture["name"],
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            fields(&String::from_utf8(output.stdout).unwrap()),
            fixture["records"],
            "{}",
            fixture["name"]
        );
        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(
            !dump(&path).status.success(),
            "truncation {}",
            fixture["name"]
        );
        let mut damaged = bytes.clone();
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&path, &damaged).unwrap();
        let output = dump(&path);
        assert!(!output.status.success(), "CRC {}", fixture["name"]);
        assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked at"));
        // A valid checksum must not let an unknown legacy version through.
        let mut damaged = bytes;
        let size = usize::try_from(i32::from_be_bytes(damaged[8..12].try_into().unwrap())).unwrap();
        damaged[16] = 9;
        let crc = crc32fast::hash(&damaged[16..12 + size]);
        damaged[12..16].copy_from_slice(&crc.to_be_bytes());
        fs::write(&path, damaged).unwrap();
        assert!(!dump(&path).status.success(), "version {}", fixture["name"]);
    }
}
