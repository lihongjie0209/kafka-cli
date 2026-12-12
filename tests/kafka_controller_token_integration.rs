//! Token login and actual API negotiation on a dedicated controller process.

#[test]
#[ignore = "requires Docker, OpenSSL, Python3, jq and ripgrep"]
fn dedicated_controller_token_matrix() {
    let status = std::process::Command::new("bash")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/scripts/test-controller-token.sh"
        ))
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run dedicated controller token fixture");
    assert!(status.success(), "controller token matrix failed: {status}");
}
