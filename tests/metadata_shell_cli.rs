//! Full binary metadata-shell dispatch, aliases, and external-runtime isolation.
use std::{fs, process::Command};

use base64::Engine;
use serde_json::Value;

#[test]
fn metadata_shell_binary_matches_official_oracles_with_empty_path() {
    for corpus in [
        include_str!("fixtures/metadata_shell_44_official_corpus.json"),
        include_str!("fixtures/metadata_shell_records_official_corpus.json"),
        include_str!("fixtures/metadata_shell_batch_boundaries_official_corpus.json"),
    ] {
        let corpus: Value = serde_json::from_str(corpus).unwrap();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("snapshot.checkpoint");
        fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(corpus["snapshot_base64"].as_str().unwrap())
                .unwrap(),
        )
        .unwrap();
        for case in corpus["commands"].as_array().unwrap() {
            let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
                .args(["metadata-shell", "--snapshot"])
                .arg(&path)
                .args(
                    case["command"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_str().unwrap()),
                )
                .env("PATH", "")
                .env_remove("JAVA_HOME")
                .env_remove("PYTHONHOME")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                case["output"].as_str().unwrap(),
                "{:?}",
                case["command"]
            );
        }
    }
}

#[test]
fn metadata_shell_help_exposes_native_snapshot_and_node_options() {
    let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args(["metadata-shell", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for flag in ["--snapshot", "--node", "COMMAND"] {
        assert!(help.contains(flag), "missing {flag}: {help}");
    }
    assert!(!help.contains("not implemented"));
}

#[cfg(unix)]
#[test]
fn original_metadata_shell_script_name_dispatches_to_native_help() {
    let root = tempfile::tempdir().unwrap();
    let alias = root.path().join("kafka-metadata-shell.sh");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_kafka"), &alias).unwrap();
    let output = Command::new(alias).arg("--help").output().unwrap();
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("--snapshot")
    );
}
