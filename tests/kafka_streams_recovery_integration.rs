//! Real official Streams application; product management remains the Rust CLI.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.3.1 distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn actual_streams_application_recovery_and_group_administration() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_streams_recovery.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run dedicated Streams workload and oracle");
    assert!(status.success(), "Streams recovery fixture: {status}");
}
