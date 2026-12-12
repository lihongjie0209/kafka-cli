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

#[test]
fn native_default_quota_paths_work_through_the_binary() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/metadata_shell_default_quota_native_extension.json"
    ))
    .unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("default-quotas.checkpoint");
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
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            case["output"].as_str().unwrap()
        );
    }
}

#[test]
fn malformed_snapshot_cli_returns_nonzero_without_partial_image_or_panic() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/metadata_shell_44_official_corpus.json"
    ))
    .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(corpus["snapshot_base64"].as_str().unwrap())
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("invalid.checkpoint");
    let mut huge = bytes.clone();
    huge[8..12].copy_from_slice(&i32::MAX.to_be_bytes());
    for case in [vec![], huge, bytes[..bytes.len() - 1].to_vec()] {
        fs::write(&path, case).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
            .args(["metadata-shell", "--snapshot"])
            .arg(&path)
            .args(["--node", "/image"])
            .env("PATH", "")
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked at"));
    }
}

#[cfg(unix)]
#[test]
fn snapshot_file_and_directory_remain_read_only_and_unchanged() {
    use std::os::unix::fs::PermissionsExt;
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/metadata_shell_44_official_corpus.json"
    ))
    .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(corpus["snapshot_base64"].as_str().unwrap())
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("read-only.checkpoint");
    fs::write(&path, &bytes).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let before = fs::read_dir(root.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect::<Vec<_>>();
    let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args(["metadata-shell", "--snapshot"])
        .arg(&path)
        .args(["cat", "/image/features/metadataVersion"])
        .env("PATH", "")
        .env_remove("JAVA_HOME")
        .output()
        .unwrap();
    let after = fs::read_dir(root.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect::<Vec<_>>();
    let actual = fs::read(&path).unwrap();
    let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    let directory_mode = fs::metadata(root.path()).unwrap().permissions().mode() & 0o777;
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, b"Optional[4.4-IV2]\n");
    assert_eq!(
        before, after,
        "native reader created a lock/history/other file"
    );
    assert_eq!(actual, bytes);
    assert_eq!((file_mode, directory_mode), (0o444, 0o555));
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
