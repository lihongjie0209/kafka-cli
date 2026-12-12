//! Real Kafka producer/consumer performance metrics acceptance.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.3.1 jars and Python test fixture; set KAFKA_PERF_TEST_HOME"]
fn native_performance_statistics_against_real_broker() {
    let home = std::env::var_os("KAFKA_PERF_TEST_HOME").expect("Kafka 4.3.1 distribution");
    let status = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_perf_native.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("real perf fixture");
    assert!(status.success(), "real perf fixture: {status}");
}
