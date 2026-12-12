//! Actual Kafka delegation-token SCRAM login, distinct from token management.

#[test]
#[ignore = "requires Docker, OpenSSL, Python3, jq and ripgrep"]
fn delegation_token_login_matrix() {
    let status = std::process::Command::new("bash")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/scripts/test-token-auth.sh"
        ))
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run delegation-token authentication fixture");
    assert!(status.success(), "token login matrix failed: {status}");
}
