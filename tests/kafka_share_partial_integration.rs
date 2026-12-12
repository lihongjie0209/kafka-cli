//! Broker-confirmed partial success within one broker and across two brokers.

#[test]
#[ignore = "requires Docker and Python3"]
fn share_partial_partition_results() {
    let status = std::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/scripts/test-share-partial.py"
        ))
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run two-broker Share partial fixture");
    assert!(status.success(), "Share partial matrix failed: {status}");
}
