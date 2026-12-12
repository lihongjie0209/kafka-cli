//! Explicit Kafka 4.4 experimental metadata opt-in, entirely native at runtime.
use serde_json::Value;
use std::fmt::Write as _;
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::{Command, Output},
};

fn format(root: &Path, enabled: Option<&str>, selector: &[&str]) -> (Output, std::path::PathBuf) {
    let data = root.join("data");
    let config = root.join("server.properties");
    let mut properties = format!(
        "process.roles=broker,controller\nnode.id=1\ncontroller.quorum.voters=1@localhost:19093\ncontroller.listener.names=CONTROLLER\nlisteners=PLAINTEXT://localhost:19092,CONTROLLER://localhost:19093\nlistener.security.protocol.map=PLAINTEXT:PLAINTEXT,CONTROLLER:PLAINTEXT\nlog.dirs={}\n",
        data.display()
    );
    if let Some(value) = enabled {
        writeln!(properties, "unstable.feature.versions.enable={value}").unwrap();
    }
    fs::write(&config, properties).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args([
            "storage",
            "format",
            "--cluster-id",
            "MkU3OEVBNTcwNTJENDM2Qk",
            "--config",
        ])
        .arg(&config)
        .args(selector)
        .env("PATH", "")
        .env_remove("JAVA_HOME")
        .output()
        .unwrap();
    (output, data)
}

fn features(data: &Path) -> BTreeMap<String, i64> {
    let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args(["dump-log", "--cluster-metadata-decoder", "--files"])
        .arg(data.join("bootstrap.checkpoint"))
        .env("PATH", "")
        .env_remove("JAVA_HOME")
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| {
            let json: Value = serde_json::from_str(&line[line.find('{')?..]).ok()?;
            (json["type"] == "FeatureLevelRecord").then(|| {
                (
                    json["data"]["name"].as_str().unwrap().to_owned(),
                    json["data"]["featureLevel"].as_i64().unwrap(),
                )
            })
        })
        .collect()
}

#[test]
fn production_guard_rejects_34_without_publishing_formatted_state() {
    for enabled in [None, Some("false")] {
        for selector in [
            ["--release-version", "4.5-IV0"],
            ["--feature", "metadata.version=34"],
        ] {
            let root = tempfile::tempdir().unwrap();
            let (output, data) = format(root.path(), enabled, &selector);
            assert!(!output.status.success());
            assert!(
                String::from_utf8(output.stderr)
                    .unwrap()
                    .contains("experimental")
            );
            assert!(!data.exists(), "refused format created state");
        }
    }
}

#[test]
fn explicit_unstable_optin_and_default_select_known_34_binary_checkpoint() {
    for selector in [
        vec![],
        vec!["--release-version", "4.5-IV0"],
        vec!["--feature", "metadata.version=34"],
    ] {
        let root = tempfile::tempdir().unwrap();
        let (output, data) = format(root.path(), Some("true"), &selector);
        assert!(output.status.success(), "{:?}", output.stderr);
        let actual = features(&data);
        assert_eq!(actual["metadata.version"], 34);
        assert_eq!(actual["share.version"], 2);
        assert_eq!(actual["streams.version"], 1);
        assert!(data.join("meta.properties").is_file());
        assert!(!data.join("kafka-cli-bootstrap.residual.json").exists());
    }
}

#[test]
fn optin_preserves_explicit_production_choice_and_does_not_invent_future_levels() {
    let root = tempfile::tempdir().unwrap();
    let (output, data) = format(
        root.path(),
        Some("TRUE "),
        &["--release-version", "4.4-IV2"],
    );
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(features(&data)["metadata.version"], 33);
    for (enabled, selector) in [
        ("yes", vec!["--release-version", "4.5-IV0"]),
        ("true", vec!["--feature", "metadata.version=35"]),
        ("true", vec!["--release-version", "4.5-IV1"]),
        (
            "true",
            vec![
                "--release-version",
                "4.5-IV0",
                "--feature",
                "test.feature.version=2",
            ],
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (output, data) = format(root.path(), Some(enabled), &selector);
        assert!(!output.status.success());
        assert!(!data.exists());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked at"));
    }
}

#[test]
fn native_policy_matches_frozen_actual_44_format_and_reader_corpus() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/storage_unstable_44_official_corpus.json"
    ))
    .unwrap();
    for case in corpus["cases"].as_array().unwrap() {
        let root = tempfile::tempdir().unwrap();
        let selector = case["selector"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect::<Vec<_>>();
        let (output, data) = format(root.path(), case["enabled"].as_str(), &selector);
        assert_eq!(
            output.status.success(),
            case["success"].as_bool().unwrap(),
            "{case}: {:?}",
            output.stderr
        );
        if output.status.success() {
            let expected = case["reader_features"]["java"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(name, value)| {
                    (
                        name.clone(),
                        value.as_str().unwrap().parse::<i64>().unwrap(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            assert_eq!(features(&data), expected);
        } else {
            assert!(!data.exists());
        }
    }
}
