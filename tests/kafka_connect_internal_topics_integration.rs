//! Real Connect internal topic state and original-tool differential.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.4.0 distribution/JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn actual_connect_internal_topic_creation_and_authorization() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka 4.4 distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_connect_internal_topics.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run dedicated Connect internal topic fixture and oracle");
    assert!(
        status.success(),
        "Connect internal topics fixture: {status}"
    );
}
