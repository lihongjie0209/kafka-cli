//! Offline CLI rejection: no broker, Java, container or secret output required.
use std::{io::Write, process::Command};

#[test]
fn unsupported_store_types_and_jks_binary_headers_fail_safely_in_both_cli_routes() {
    for (kind, bytes) in [
        ("JCEKS", &b"-----BEGIN CERTIFICATE-----\nPUBLIC\n"[..]),
        ("PKCS12", &b"-----BEGIN CERTIFICATE-----\nPUBLIC\n"[..]),
        ("SECRET-TYPE-MARKER", &b""[..]),
        ("JKS", &b"\xce\xce\xce\xce\0\0\0\x02"[..]),
        ("JKS", &b"\x30\x82\0\x10"[..]),
        ("JKS", &b"\xfe\xed\xfe\xed\0\0\0\x03"[..]),
    ] {
        let mut store = tempfile::NamedTempFile::new().unwrap();
        store.write_all(bytes).unwrap();
        let mut config = tempfile::NamedTempFile::new().unwrap();
        writeln!(config, "security.protocol=SSL\nssl.truststore.type={kind}\nssl.truststore.location={}\nssl.truststore.password=PASSWORD-SECRET-MARKER\nsasl.password=HMAC-SECRET-MARKER", store.path().display()).unwrap();
        for route in [
            &["--bootstrap-server", "127.0.0.1:1", "topics", "list"][..],
            &[
                "cluster",
                "--bootstrap-controller",
                "127.0.0.1:1",
                "api-versions",
            ],
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
                .args(["--timeout-ms", "200", "--command-config"])
                .arg(config.path())
                .args(route)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2));
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(text.contains("configuration error"));
            for marker in [
                "SECRET-TYPE-MARKER",
                "PASSWORD-SECRET-MARKER",
                "HMAC-SECRET-MARKER",
                "panicked",
            ] {
                assert!(!text.contains(marker));
            }
        }
    }
}
