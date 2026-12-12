//! Real broker / frame proxy differential for log directory results and failures.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.3.1 jars and Python fixture; set KAFKA_OPERATIONS_TEST_HOME"]
fn log_directory_rows_and_failures_against_original() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_log_dirs.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("real log directory fixture");
    assert!(status.success(), "log directory fixture: {status}");
}
