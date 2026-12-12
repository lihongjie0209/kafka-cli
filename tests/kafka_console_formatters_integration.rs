//! Built-in formatter consumption, filtering, commits and Share acknowledgements.
use std::process::Command;

#[test]
#[ignore = "requires Kafka distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn built_in_formatters_operate_on_actual_classic_and_share_records() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_console_formatters.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run actual formatter fixture");
    assert!(status.success(), "formatter fixture failed: {status}");
}
