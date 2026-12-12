//! Opt-in real native/official pagination and capability/fault boundaries.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.3.1 jars and Python; set KAFKA_OPERATIONS_TEST_HOME, optionally KAFKA_OPERATIONS_LEGACY_HOME"]
fn topic_partition_limit_against_original_and_real_broker() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka distribution");
    let mut command = Command::new("python3");
    command
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_topic_partition_limit.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home);
    if let Some(legacy) = std::env::var_os("KAFKA_OPERATIONS_LEGACY_HOME") {
        command.arg("--legacy-kafka-home").arg(legacy);
    }
    let status = command.status().expect("real topic pagination fixture");
    assert!(status.success(), "topic pagination fixture: {status}");
}
