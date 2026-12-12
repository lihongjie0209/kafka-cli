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

#[test]
#[ignore = "requires JDK and Kafka 4.4; set KAFKA_OPERATIONS_TEST_HOME"]
fn real_name_discovery_and_batch_omission_match_official_tool() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka 4.4 distribution");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_native_jmx_discovery.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run real JMX discovery with official batch oracle");
    assert!(status.success(), "JMX discovery fixture: {status}");
}

#[test]
#[ignore = "requires JDK; starts a dedicated dynamic-port JVM MBean server"]
fn real_metadata_all_attributes_and_standard_open_data() {
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_native_jmx_allattrs.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run actual metadata and open-data JMX fixture");
    assert!(status.success(), "JMX all attributes fixture: {status}");
}

#[test]
#[ignore = "requires JDK; starts owned short-lease JVM server and loopback JRMP proxy"]
fn continuous_queries_renew_real_leases_and_close_on_sigint() {
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_native_jmx_polling.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .status()
        .expect("run actual short-lease JRMP and interrupt cleanup fixture");
    assert!(status.success(), "JMX polling fixture: {status}");
}

#[test]
#[ignore = "requires JDK/keytool/OpenSSL and NATIVE_KEY_ALGORITHM_ORACLE_DIR encrypted synthetic stores"]
fn shared_native_tls_queries_real_ed448_and_explicit_dsa_servers() {
    let oracle = std::env::var_os("NATIVE_KEY_ALGORITHM_ORACLE_DIR")
        .expect("encrypted synthetic signing-key oracle directory");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_native_jmx_algorithms.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--oracle-dir")
        .arg(oracle)
        .status()
        .expect("run actual Ed448 and explicit TLS1.2 DSA JMX query fixture");
    assert!(status.success(), "JMX signing algorithms fixture: {status}");
}
