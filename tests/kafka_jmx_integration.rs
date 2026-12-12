//! Native JMX against a dedicated real JVM `MBean` server and Java oracle.
use std::process::Command;

#[test]
#[ignore = "requires JDK; starts dedicated dynamic-port JMX servers"]
fn native_jrmp_reads_real_attributes_and_closes_error_sessions() {
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_native_jmx.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run actual native JMX and Java oracle fixture");
    assert!(status.success(), "native JMX fixture: {status}");
}

#[test]
#[ignore = "requires JDK/keytool; starts dedicated dynamic-port TLS JMX servers"]
fn standard_ssl_rmi_factory_has_verified_identity_and_no_downgrade() {
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_native_jmx_tls.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run standard TLS RMI fixture and identity oracle");
    assert!(status.success(), "native TLS JMX fixture: {status}");
}
