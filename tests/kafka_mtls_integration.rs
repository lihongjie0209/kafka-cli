//! Client certificate acceptance/refusal in native and pure Rust transports.

#[test]
#[ignore = "requires Docker, OpenSSL, Python3, jq and ripgrep"]
fn mutual_tls_matrix() {
    let status = std::process::Command::new("bash")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/test-mtls.sh"))
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run mTLS fixture");
    assert!(status.success(), "mTLS matrix failed: {status}");
}
