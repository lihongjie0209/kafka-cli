//! Existing Share offset extensions on the actual Kafka 4.4 server and oracle.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.4.0 distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn actual_share_csv_export_and_absent_group_initialization() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka 4.4 distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_share_group_offsets.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .arg("--extended")
        .status()
        .expect("run dedicated Share extended offsets workload and oracle");
    assert!(status.success(), "Share extended offsets fixture: {status}");
}
