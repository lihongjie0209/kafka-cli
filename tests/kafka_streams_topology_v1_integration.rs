//! Full Streams graph on an actual v1-capable broker and application.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.4.0 distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn actual_streams_topology_v1_matches_official_graph() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka 4.4 distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_streams_topology_v1.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run dedicated Streams graph workload and oracle");
    assert!(status.success(), "Streams v1 topology fixture: {status}");
}
