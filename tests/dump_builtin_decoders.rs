//! Execute the Rust binary against bytes/fields from actual official decoders.

use base64::Engine;
use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn builtin_key_value_decoders_match_official_current_and_legacy_corpus() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/builtin_decoder_official_corpus.json"
    ))
    .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("00000000000000000000.log");
    for case in corpus["fixtures"].as_array().unwrap() {
        fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(case["bytes"].as_str().unwrap())
                .unwrap(),
        )
        .unwrap();
        for metadata in [true, false] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_kafka"));
            command
                .args(["dump-log", "--files"])
                .arg(&path)
                .args([
                    "--key-decoder-class",
                    case["key_decoder"].as_str().unwrap(),
                    "--value-decoder-class",
                    case["value_decoder"].as_str().unwrap(),
                ])
                .env("PATH", "");
            if !metadata {
                command.arg("--skip-record-metadata");
            }
            let output = command.output().unwrap();
            let error = String::from_utf8_lossy(&output.stderr);
            let label = format!("{} metadata={metadata}", case["name"]);
            assert!(!error.contains("panicked at"), "{label}: {error}");
            if case["error"].as_bool().unwrap() {
                assert!(!output.status.success(), "{label}");
                assert!(error.contains("requires at least"), "{label}: {error}");
                continue;
            }
            assert!(output.status.success(), "{label}: {error}");
            let text = String::from_utf8(output.stdout).unwrap();
            for expected in case["expected"].as_array().unwrap() {
                assert!(text.contains(expected.as_str().unwrap()), "{label}: {text}");
            }
        }
    }
}

#[test]
fn builtin_aliases_are_explicit_and_custom_classes_are_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("00000000000000000000.log");
    let mut batch = krafka::protocol::RecordBatch::new();
    batch.add_record(krafka::protocol::Record::new(
        Some(bytes::Bytes::copy_from_slice(&(-17_i32).to_be_bytes())),
        Some(bytes::Bytes::copy_from_slice(&123_i64.to_be_bytes())),
    ));
    fs::write(&path, batch.encode().unwrap()).unwrap();
    for key in ["int", "integer", "IntegerDecoder"] {
        for value in ["long", "LongDecoder"] {
            let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
                .args(["dump-log", "--files"])
                .arg(&path)
                .args(["--key-decoder-class", key, "--value-decoder-class", value])
                .env("PATH", "")
                .output()
                .unwrap();
            assert!(output.status.success());
            assert!(String::from_utf8_lossy(&output.stdout).contains("key: -17 payload: 123"));
        }
    }
    for field in ["--key-decoder-class", "--value-decoder-class"] {
        for class in ["example.CustomDecoder", "example.StringDecoder"] {
            let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
                .args(["dump-log", "--files"])
                .arg(&path)
                .args([field, class])
                .env("PATH", "")
                .output()
                .unwrap();
            assert!(!output.status.success());
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(error.contains("not supported natively"), "{error}");
            assert!(!error.contains("panicked at"), "{error}");
        }
    }
    for alias in [
        "bytes",
        "bytearray",
        "DefaultDecoder",
        "kafka.serializer.DefaultDecoder",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
            .args(["dump-log", "--files"])
            .arg(&path)
            .args(["--key-decoder-class", alias, "--value-decoder-class", alias])
            .env("PATH", "")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stdout)
                .contains("key: [-1, -1, -1, -17] payload: [0, 0, 0, 0, 0, 0, 0, 123]")
        );
    }
}
