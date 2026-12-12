//! Runtime storage mapping/format regressions without Java, Python, or brokers.
use serde_json::Value;
use std::{
    fs,
    process::{Command, Output},
};

fn native(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args(arguments)
        .env("PATH", "")
        .env_remove("JAVA_HOME")
        .env_remove("PYTHONHOME")
        .output()
        .unwrap()
}

#[test]
fn storage_queries_match_official_corpus_without_external_runtimes() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/storage_mapping_official_corpus.json"
    ))
    .unwrap();
    let latest: Value = serde_json::from_str(include_str!(
        "fixtures/storage_mapping_44_official_corpus.json"
    ))
    .unwrap();
    for mapping in corpus["mappings"].as_array().unwrap() {
        let mut arguments = vec!["storage", "version-mapping"];
        if let Some(release) = mapping["release"].as_str() {
            arguments.extend(["--release-version", release]);
        }
        let output = native(&arguments);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let actual = String::from_utf8(output.stdout).unwrap();
        if mapping["release"].is_null() || mapping["release"] == "4.4-IV0" {
            // 4.3.1's implicit default and experimental 31 are historical
            // observations; the current storage catalog targets actual 4.4.
            let expected = latest["mappings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["release"] == mapping["release"])
                .unwrap();
            assert_eq!(actual, expected["output"].as_str().unwrap());
            assert_ne!(actual, mapping["output"].as_str().unwrap());
        } else {
            assert_eq!(actual, mapping["output"].as_str().unwrap());
        }
    }
    for dependency in corpus["dependencies"].as_array().unwrap() {
        let output = native(&[
            "storage",
            "feature-dependencies",
            "--feature",
            dependency["feature"].as_str().unwrap(),
        ]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            dependency["output"].as_str().unwrap()
        );
    }
}

#[test]
fn invalid_storage_query_is_not_a_successful_referral() {
    for arguments in [
        vec!["storage", "version-mapping", "--release-version", "4.5-IV1"],
        vec![
            "storage",
            "feature-dependencies",
            "--feature",
            "streams.version=2",
        ],
        vec![
            "storage",
            "feature-dependencies",
            "--feature",
            "metadata.version=-32768",
        ],
        vec![
            "storage",
            "feature-dependencies",
            "--feature",
            "group.version=1",
            "--feature",
            "unknown.feature=1",
        ],
    ] {
        let output = native(&arguments);
        assert!(!output.status.success());
        assert!(
            output.stdout.is_empty(),
            "must not print partial success or referral text"
        );
        assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked at"));
    }
}

#[test]
fn rust_format_seeds_streams_only_at_its_default_release_boundary() {
    let temp = tempfile::tempdir().unwrap();
    for (release, enabled) in [("4.2-IV0", false), ("4.2-IV1", true), ("4.3-IV0", true)] {
        let data = temp.path().join(release);
        let config = temp.path().join(format!("{release}.properties"));
        fs::write(
            &config,
            format!(
                "process.roles=broker\nnode.id=4\nlog.dirs={}\n",
                data.display()
            ),
        )
        .unwrap();
        let output = native(&[
            "storage",
            "format",
            "--config",
            config.to_str().unwrap(),
            "--cluster-id",
            "MkU3OEVBNTcwNTJENDM2Qk",
            "--release-version",
            release,
        ]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let checkpoint = data.join("bootstrap.checkpoint");
        let output = native(&[
            "dump-log",
            "--files",
            checkpoint.to_str().unwrap(),
            "--cluster-metadata-decoder",
        ]);
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout)
                .unwrap()
                .contains("\"name\":\"streams.version\""),
            enabled,
            "{release}"
        );
    }
}
