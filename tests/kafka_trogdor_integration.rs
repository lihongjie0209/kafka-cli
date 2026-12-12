//! Actual official Trogdor REST services with native safe `NoOp` lifecycle.
use std::process::Command;

#[test]
#[ignore = "requires official Kafka 4.4/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn actual_trogdor_agent_and_coordinator_noop_lifecycle() {
    let home =
        std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("official Kafka 4.4 distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_trogdor_native.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run owned Trogdor services and native NoOp REST lifecycle");
    assert!(status.success(), "native Trogdor REST fixture: {status}");
}
