//! Real Share delivery, offset readback and original admin-tool differential.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.3.1 distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn actual_share_group_offset_mutations_and_refusals() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka distribution");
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
        .status()
        .expect("run dedicated Share offsets workload and oracle");
    assert!(status.success(), "Share offsets fixture: {status}");
}
