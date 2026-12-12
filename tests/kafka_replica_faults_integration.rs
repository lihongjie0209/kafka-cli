//! Opt-in real Kafka RF=2 / Fetch proxy integration; never a fabricated unit fixture.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.3.1 jars and Python test proxy; set KAFKA_REPLICA_TEST_HOME"]
fn replica_frame_faults_against_real_brokers_and_original_tool() {
    let kafka_home = std::env::var_os("KAFKA_REPLICA_TEST_HOME")
        .expect("set KAFKA_REPLICA_TEST_HOME to Kafka 4.3.1 distribution");
    let status = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_replica_faults.py"
        ))
        .args(["--kafka-home"])
        .arg(kafka_home)
        .args(["--binary", env!("CARGO_BIN_EXE_kafka")])
        .status()
        .expect("run real broker/frame proxy integration");
    assert!(
        status.success(),
        "replica fault integration failed: {status}"
    );
}

#[test]
#[ignore = "requires Kafka 4.3.1 jars and Python test proxy; set KAFKA_REPLICA_TEST_HOME"]
fn replica_topic_selection_against_real_brokers_and_original_tool() {
    let kafka_home = std::env::var_os("KAFKA_REPLICA_TEST_HOME").expect("Kafka 4.3.1 distribution");
    let status = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_replica_faults.py"
        ))
        .arg("--topic-filter-only")
        .arg("--kafka-home")
        .arg(kafka_home)
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("real replica topic selection fixture");
    assert!(status.success(), "replica selection fixture: {status}");
}
