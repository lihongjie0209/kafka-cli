//! Frozen `FeatureCommand` oracle data; the executable needs no external runtime.
use serde_json::Value;
use std::process::Command;

#[test]
fn features_queries_match_versioned_oracles_without_java_or_python() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/features_catalog_official_corpus.json"
    ))
    .unwrap();
    for case in corpus.as_array().unwrap() {
        let arguments = case["arguments"].as_array().unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
            .args(["--output", "json", "features"])
            .args(arguments.iter().map(|value| value.as_str().unwrap()))
            .env("PATH", "")
            .env_remove("JAVA_HOME")
            .output()
            .unwrap();
        assert!(output.status.success(), "{case}: {:?}", output.stderr);
        let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(actual["data"], case["data"], "{case}");
    }
}
