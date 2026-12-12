//! Real Java plugin metadata and original tool readback; no broker required.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.4.0 distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn static_plugin_metadata_and_manifest_changes_have_real_java_readback() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka 4.4 distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_connect_plugin_path.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run native plugin path fixture and Java oracle");
    assert!(status.success(), "plugin-path fixture: {status}");
}
