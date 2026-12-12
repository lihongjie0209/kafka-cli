//! Kafka 4.4 `StorageTool`'s frozen oracle, executed without Java/Python at runtime.
use serde_json::Value;
use std::process::Command;

#[test]
fn latest_storage_catalog_matches_actual_44_jar_outputs_with_empty_path() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/storage_mapping_44_official_corpus.json"
    ))
    .unwrap();
    for mapping in corpus["mappings"].as_array().unwrap() {
        let mut args = vec!["storage", "version-mapping"];
        if let Some(release) = mapping["release"].as_str() {
            args.extend(["--release-version", release]);
        }
        let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
            .args(args)
            .env("PATH", "")
            .env_remove("JAVA_HOME")
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert_eq!(String::from_utf8(output.stdout).unwrap(), mapping["output"]);
    }
    for dependency in corpus["dependencies"].as_array().unwrap() {
        let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
            .args([
                "storage",
                "feature-dependencies",
                "--feature",
                dependency["feature"].as_str().unwrap(),
            ])
            .env("PATH", "")
            .env_remove("JAVA_HOME")
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            dependency["output"]
        );
    }
}
