//! Real remote offload, local eviction and Rust/official offset differential.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.3.1 distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn tiered_offsets_should_match_official_after_offload_and_local_eviction() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_tiered_offsets.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run dedicated tiered storage fixture");
    assert!(status.success(), "tiered storage fixture: {status}");
}
