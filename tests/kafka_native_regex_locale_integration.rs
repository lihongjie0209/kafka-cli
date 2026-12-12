//! Real Java-compatible topic discovery and native locale output on both perf routes.
use std::process::Command;

#[test]
#[ignore = "requires Kafka distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn java_regex_discovery_and_perf_locales_reach_real_broker_paths() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_native_regex_locale.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("real regex and locale fixture");
    assert!(status.success(), "native regex/locale fixture: {status}");
}
