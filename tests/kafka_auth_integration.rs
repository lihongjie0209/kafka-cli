//! Opt-in real Kafka auth matrix; fixture teardown runs even on failure.

#[test]
#[ignore = "requires Docker, OpenSSL, jq, ripgrep and Python3"]
fn kafka_auth_matrix() {
    let status = std::process::Command::new("bash")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/test-auth.sh"))
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run auth fixture");
    assert!(status.success(), "auth matrix failed: {status}");
}
