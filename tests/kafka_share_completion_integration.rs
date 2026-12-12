//! Real Share callback semantics with a frame-aware delaying proxy and Kafka ACLs.

#[test]
#[ignore = "requires Docker and Python3"]
fn share_completion_and_acl_matrix() {
    let status = std::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/scripts/test-share-completion.py"
        ))
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run Share completion fixture");
    assert!(status.success(), "Share completion matrix failed: {status}");
}
