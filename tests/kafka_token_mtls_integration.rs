//! Delegation-token credentials and mandatory TLS client certificates together.

#[test]
#[ignore = "requires Docker, OpenSSL, Python3, jq and ripgrep"]
fn token_mutual_tls_matrix() {
    let status = std::process::Command::new("bash")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/scripts/test-token-mtls.sh"
        ))
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run token+mTLS fixture");
    assert!(status.success(), "token+mTLS matrix failed: {status}");
}
