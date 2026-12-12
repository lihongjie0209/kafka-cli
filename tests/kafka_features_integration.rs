//! Dedicated temporary Kafka broker; no workload data or production endpoints.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.3.1 jars; set KAFKA_FEATURES_TEST_HOME"]
fn feature_mutations_have_real_finalized_readback_and_rejection_is_unchanged() {
    let home = std::env::var_os("KAFKA_FEATURES_TEST_HOME").expect("Kafka distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_features_levels.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("dedicated feature fixture");
    assert!(status.success(), "feature fixture: {status}");
}
