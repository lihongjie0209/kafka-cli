//! Official generated serializers/JsonConverters supply both wire bytes and fields.
use base64::Engine;
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn available_official_versions_match_fields_and_reject_truncation_and_unknown_versions() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/decoder_version_official_corpus.json"
    ))
    .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("00000000000000000000.log");
    for fixture in corpus["fixtures"].as_array().unwrap().iter().chain(
        corpus["schema_only_fixtures"]
            .as_array()
            .into_iter()
            .flatten(),
    ) {
        let group = fixture["group"].as_str().unwrap();
        let flag = match group {
            "cluster" | "control" => "--cluster-metadata-decoder",
            "offsets" => "--offsets-decoder",
            "transaction" => "--transaction-log-decoder",
            "remote" => "--remote-log-metadata-decoder",
            "share" => "--share-group-state-decoder",
            _ => panic!("unexpected fixture group"),
        };
        let mut variants = vec!["normal", "truncated", "unknown"];
        if fixture["invalid_legacy_version"].is_string() {
            variants.push("invalid_legacy_version");
        }
        variants.extend(
            [
                "tombstone",
                "unknown_key",
                "truncated_key",
                "missing_key",
                "trailing_value",
                "huge_key_length",
                "huge_array",
            ]
            .into_iter()
            .filter(|variant| fixture[*variant].is_string()),
        );
        for variant in variants {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(fixture[variant].as_str().unwrap())
                .unwrap();
            fs::write(&path, bytes).unwrap();
            let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
                .args(["dump-log", "--files", path.to_str().unwrap(), flag])
                .env("PATH", "")
                .output()
                .unwrap();
            let label = format!("{} v{} {variant}", fixture["name"], fixture["version"]);
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(!error.contains("panicked at"), "{label}: {error}");
            if variant != "normal" && variant != "tombstone" {
                assert!(!output.status.success(), "accepted {label}");
                if variant == "unknown" || variant == "invalid_legacy_version" {
                    assert!(error.contains("unsupported"), "{label}: {error}");
                }
                continue;
            }
            assert!(output.status.success(), "{label}: {error}");
            let text = String::from_utf8(output.stdout).unwrap();
            let line = text
                .lines()
                .find(|line| line.starts_with("offset:") && line.contains('{'))
                .unwrap();
            let decoded: Value = serde_json::from_str(&line[line.find('{').unwrap()..]).unwrap();
            let actual = if group == "offsets" || group == "transaction" || group == "share" {
                json!({"key":decoded["key"]["data"],"value":decoded["value"]["data"]})
            } else {
                json!({"data":decoded["data"]})
            };
            let expected = if variant == "tombstone" {
                json!({"key":fixture["expected"]["key"],"value":null})
            } else {
                fixture["expected"].clone()
            };
            assert_eq!(actual, expected, "{label}");
        }
    }
}
