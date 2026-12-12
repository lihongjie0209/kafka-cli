//! Regression for the upstream rust-rdkafka in-memory private-key disclosure.
use rdkafka::config::ClientConfig;

#[test]
fn debug_and_errors_redact_while_map_preserves_upstream_values() {
    for key in [
        "ssl.key.pem",
        "ssl.keystore.password",
        "ssl.truststore.password",
        "ssl.key.password",
        "sasl.password",
        "sasl.oauthbearer.config",
        "vendor.secret",
    ] {
        for secret in ["PRIVATE-KEY-MARKER", "TOKEN-HMAC-MARKER"] {
            let mut config = ClientConfig::new();
            config.set(key, secret);
            assert!(
                !format!("{config:?}").contains(secret),
                "Debug exposed {key}"
            );
            assert_eq!(
                config.config_map()[key].contains(secret),
                matches!(
                    key,
                    "ssl.key.pem" | "sasl.oauthbearer.config" | "vendor.secret"
                ),
                "public config_map value semantics must match upstream"
            );
            config.set(key, format!("{secret}\0invalid"));
            let error = config.create_native_config().err().expect("NUL must fail");
            assert!(
                !format!("{error:?}").contains(secret),
                "error Debug exposed {key}"
            );
            assert!(
                !error.to_string().contains(secret),
                "error Display exposed {key}"
            );
        }
    }
    // Unknown native Java password property exercises the native setter's
    // failure branch separately from CString's NUL failure.
    let mut config = ClientConfig::new();
    config.set("ssl.truststore.password", "STORE-PASSWORD-MARKER");
    let error = config
        .create_native_config()
        .err()
        .expect("unknown native key");
    assert!(!format!("{error:?}").contains("STORE-PASSWORD-MARKER"));
}

#[test]
fn clone_set_remove_extend_and_public_certificate_semantics_remain() {
    let mut config = ClientConfig::new();
    config
        .set("ssl.key.pem", "PRIVATE-KEY-MARKER")
        .set("ssl.certificate.pem", "PUBLIC-CERTIFICATE");
    let mut copy = config.clone();
    copy.remove("ssl.key.pem");
    assert_eq!(config.get("ssl.key.pem"), Some("PRIVATE-KEY-MARKER"));
    assert_eq!(config.config_map()["ssl.key.pem"], "PRIVATE-KEY-MARKER");
    assert_eq!(copy.get("ssl.key.pem"), None);
    assert!(format!("{copy:?}").contains("PUBLIC-CERTIFICATE"));
    let mut collected: ClientConfig =
        std::iter::once(("sasl.password".into(), "HMAC-MARKER".into())).collect();
    collected.extend([("client.id".into(), "public-client".into())]);
    assert_eq!(collected.get("sasl.password"), Some("HMAC-MARKER"));
    assert!(!format!("{collected:?}").contains("HMAC-MARKER"));
    collected.extend([
        ("sasl.password".into(), "new-marker".into()),
        ("sasl.password".into(), "final-marker".into()),
    ]);
    assert_eq!(collected.get("sasl.password"), Some("final-marker"));
    collected.remove("sasl.password");
    assert_eq!(collected.get("sasl.password"), None);
}

#[test]
fn native_tls_identity_parse_error_does_not_echo_private_key() {
    let mut config = ClientConfig::new();
    config
        .set("bootstrap.servers", "localhost:1")
        .set("security.protocol", "SSL")
        .set(
            "ssl.key.pem",
            "-----BEGIN PRIVATE KEY-----\nPRIVATE-KEY-MARKER\n-----END PRIVATE KEY-----",
        );
    let error = config
        .create::<rdkafka::producer::BaseProducer>()
        .err()
        .expect("invalid PEM must fail");
    assert!(!format!("{error:?} {error}").contains("PRIVATE-KEY-MARKER"));
}
