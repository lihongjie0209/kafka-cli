//! Java creates oracle stores; the CLI uses only its native Rust executable.

#[test]
#[ignore = "requires Docker, Java JDK (oracle only), OpenSSL, Python3, jq and ripgrep"]
fn jks_tls_and_mutual_tls_matrix() {
    let status = std::process::Command::new("bash")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/test-jks.sh"))
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run JKS fixture");
    assert!(status.success(), "JKS matrix failed: {status}");
}
