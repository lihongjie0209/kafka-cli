//! Native local process control only targets the fixture's actual broker PID.
use std::process::Command;

#[test]
#[ignore = "requires official Kafka/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn native_and_official_stop_only_the_owned_actual_broker() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka home");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_server_stop.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run owned-process fixture");
    assert!(status.success(), "server stop fixture: {status}");
}
