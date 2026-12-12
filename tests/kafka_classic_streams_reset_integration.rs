//! Actual classic consumer commits and official `StreamsResetter` differential.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.3.1 distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn classic_streams_reset_strategies_and_stale_member_force() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_classic_streams_reset.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run dedicated classic reset fixture and oracle");
    assert!(status.success(), "classic Streams reset fixture: {status}");
}
