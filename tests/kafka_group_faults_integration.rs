//! Bounded real group authorization and coordinator/rebalance acceptance.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.4 and JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn mixed_group_and_topic_authorization_preserves_per_item_results() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("official Kafka 4.4 home");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_group_faults.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run finite mixed authorization fixture");
    assert!(
        status.success(),
        "mixed group authorization fixture: {status}"
    );
}
