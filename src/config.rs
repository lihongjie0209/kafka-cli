//! Kafka client property loading and normalization.

use std::{collections::HashMap, fs::File, path::Path};

use krafka::{
    admin::{AdminClient, AdminClientBuilder},
    auth::{AuthConfig, TlsConfig},
};
use rdkafka::ClientConfig;

use crate::error::{Error, Result};

/// Loads a Kafka properties file.
pub fn load_properties(path: &Path) -> Result<HashMap<String, String>> {
    let file = File::open(path)?;
    java_properties::read(file).map_err(|error| Error::Config(error.to_string()))
}

/// Builds an rdkafka configuration from Java-compatible properties.
pub fn client_config(bootstrap: &str, path: Option<&Path>) -> Result<ClientConfig> {
    let mut values = match path {
        Some(path) => load_properties(path)?,
        None => HashMap::new(),
    };
    values.insert("bootstrap.servers".into(), bootstrap.into());

    let mut config = ClientConfig::new();
    for (key, value) in values {
        config.set(normalize_key(&key), value);
    }
    Ok(config)
}

/// Builds the pure-Rust admin client used for APIs absent from librdkafka.
pub async fn protocol_admin(
    bootstrap: &str,
    timeout: std::time::Duration,
    path: Option<&Path>,
) -> Result<AdminClient> {
    let values = match path {
        Some(path) => load_properties(path)?,
        None => HashMap::new(),
    };
    let connect_timeout = timeout.min(std::time::Duration::from_secs(10));
    let mut builder = AdminClientBuilder::default()
        .bootstrap_servers(bootstrap)
        .client_id("kafka-cli-admin")
        .connect_timeout(connect_timeout)
        .request_timeout(timeout);
    let auth = protocol_auth(&values)?;
    if let Some(auth) = auth {
        builder = builder.auth(auth);
    }
    Ok(builder.build().await?)
}

pub(crate) fn protocol_auth(values: &HashMap<String, String>) -> Result<Option<AuthConfig>> {
    let security = values
        .get("security.protocol")
        .map_or("PLAINTEXT", String::as_str)
        .to_ascii_uppercase();
    let tls = || -> Result<TlsConfig> {
        let mut tls = TlsConfig::new().with_native_roots();
        if let Some(ca) = values
            .get("ssl.ca.location")
            .or_else(|| values.get("ssl.truststore.location"))
        {
            tls = tls.with_ca_cert(ca);
        }
        match (
            values.get("ssl.certificate.location"),
            values.get("ssl.key.location"),
        ) {
            (Some(cert), Some(key)) => tls = tls.with_client_cert(cert, key),
            (None, None) => {}
            _ => {
                return Err(Error::Config(
                    "ssl.certificate.location and ssl.key.location must be configured together"
                        .into(),
                ));
            }
        }
        Ok(tls)
    };
    let credentials = || -> Result<(&str, &str)> {
        let username = values
            .get("sasl.username")
            .map(String::as_str)
            .ok_or_else(|| Error::Config("sasl.username is required".into()))?;
        let password = values
            .get("sasl.password")
            .map(String::as_str)
            .ok_or_else(|| Error::Config("sasl.password is required".into()))?;
        Ok((username, password))
    };
    let mechanism = values
        .get("sasl.mechanism")
        .map_or("PLAIN", String::as_str)
        .to_ascii_uppercase();
    let auth = match (security.as_str(), mechanism.as_str()) {
        ("PLAINTEXT", _) => None,
        ("SSL", _) => Some(AuthConfig::ssl(tls()?)),
        ("SASL_PLAINTEXT", "PLAIN") => {
            let (username, password) = credentials()?;
            Some(AuthConfig::sasl_plain(username, password)?)
        }
        ("SASL_PLAINTEXT", "SCRAM-SHA-256") => {
            let (username, password) = credentials()?;
            Some(AuthConfig::sasl_scram_sha256(username, password))
        }
        ("SASL_PLAINTEXT", "SCRAM-SHA-512") => {
            let (username, password) = credentials()?;
            Some(AuthConfig::sasl_scram_sha512(username, password))
        }
        ("SASL_SSL", "PLAIN") => {
            let (username, password) = credentials()?;
            Some(AuthConfig::sasl_plain_ssl(username, password, tls()?)?)
        }
        ("SASL_SSL", "SCRAM-SHA-256") => {
            let (username, password) = credentials()?;
            Some(
                AuthConfig::sasl_scram_sha256(username, password)
                    .with_tls(tls()?)
                    // Kafka does not implement the SCRAM-PLUS channel-binding extension.
                    .with_scram_channel_binding(false),
            )
        }
        ("SASL_SSL", "SCRAM-SHA-512") => {
            let (username, password) = credentials()?;
            Some(
                AuthConfig::sasl_scram_sha512(username, password)
                    .with_tls(tls()?)
                    .with_scram_channel_binding(false),
            )
        }
        (protocol, _) => {
            return Err(Error::Config(format!(
                "unsupported security.protocol: {protocol}"
            )));
        }
    };
    Ok(auth)
}

pub(crate) fn normalize_key(key: &str) -> &str {
    match key {
        "ssl.truststore.location" => "ssl.ca.location",
        "ssl.keystore.location" => "ssl.certificate.location",
        "ssl.key.location" => "ssl.key.location",
        "ssl.key.password" => "ssl.key.password",
        _ => key,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn tls_client_identity_requires_both_certificate_and_private_key() {
        for key in ["ssl.certificate.location", "ssl.key.location"] {
            let values = HashMap::from([
                ("security.protocol".into(), "SSL".into()),
                (key.into(), "/private/identity.pem".into()),
            ]);
            let error = protocol_auth(&values).expect_err("incomplete TLS identity");
            assert!(error.to_string().contains("configured together"));
            assert!(!error.to_string().contains("/private/identity.pem"));
        }
    }

    #[test]
    fn protocol_auth_tls_scram_preserves_ca_identity_and_redacts_password() {
        use krafka::auth::{SaslMechanism, SecurityProtocol};
        for (name, mechanism) in [
            ("SCRAM-SHA-256", SaslMechanism::ScramSha256),
            ("SCRAM-SHA-512", SaslMechanism::ScramSha512),
        ] {
            let values = HashMap::from([
                ("security.protocol".into(), "SASL_SSL".into()),
                ("sasl.mechanism".into(), name.into()),
                ("sasl.username".into(), "alice".into()),
                ("sasl.password".into(), "test-secret-marker".into()),
                ("ssl.ca.location".into(), "/private/ca.pem".into()),
                (
                    "ssl.certificate.location".into(),
                    "/private/client.pem".into(),
                ),
                ("ssl.key.location".into(), "/private/client.key".into()),
            ]);
            let auth = protocol_auth(&values).expect("valid config").expect("auth");
            assert_eq!(auth.security_protocol(), &SecurityProtocol::SaslSsl);
            assert_eq!(auth.sasl_mechanism(), Some(&mechanism));
            assert!(!auth.scram_channel_binding());
            let tls = auth.tls_config().expect("TLS configured");
            assert!(tls.verify_server_cert());
            assert_eq!(tls.ca_cert_path(), Some("/private/ca.pem"));
            assert_eq!(tls.client_cert_path(), Some("/private/client.pem"));
            assert_eq!(tls.client_key_path(), Some("/private/client.key"));
            assert!(!format!("{auth:?}").contains("test-secret-marker"));
        }
    }

    #[test]
    fn load_properties_should_parse_java_properties() {
        let mut file = tempfile::NamedTempFile::new().expect("temporary file");
        writeln!(file, "security.protocol=SASL_SSL").expect("write properties");
        let values = load_properties(file.path()).expect("load properties");
        assert_eq!(
            values.get("security.protocol").map(String::as_str),
            Some("SASL_SSL")
        );
    }

    #[test]
    fn normalize_key_should_map_java_truststore() {
        assert_eq!(normalize_key("ssl.truststore.location"), "ssl.ca.location");
    }

    #[test]
    fn protocol_auth_should_build_scram_sha_512() {
        let values = HashMap::from([
            ("security.protocol".into(), "SASL_PLAINTEXT".into()),
            ("sasl.mechanism".into(), "SCRAM-SHA-512".into()),
            ("sasl.username".into(), "alice".into()),
            ("sasl.password".into(), "secret".into()),
        ]);
        assert!(protocol_auth(&values).is_ok());
    }

    #[test]
    fn normalize_key_should_map_keystore_and_pass_through_unknown() {
        assert_eq!(
            normalize_key("ssl.keystore.location"),
            "ssl.certificate.location"
        );
        assert_eq!(normalize_key("ssl.key.password"), "ssl.key.password");
        assert_eq!(normalize_key("bootstrap.servers"), "bootstrap.servers");
    }

    #[test]
    fn protocol_auth_should_reject_missing_scram_credentials() {
        let values = HashMap::from([
            ("security.protocol".into(), "SASL_PLAINTEXT".into()),
            ("sasl.mechanism".into(), "SCRAM-SHA-256".into()),
            ("sasl.username".into(), "alice".into()),
            // missing password
        ]);
        let err = protocol_auth(&values).expect_err("password required");
        assert!(
            err.to_string().contains("password")
                || err.to_string().contains("sasl")
                || err.to_string().contains("credential"),
            "{err}"
        );
    }

    #[test]
    fn load_properties_should_ignore_comments_and_blank_lines() {
        let mut file = tempfile::NamedTempFile::new().expect("temporary file");
        writeln!(file, "# header").expect("write");
        writeln!(file).expect("blank");
        writeln!(file, "! bang comment").expect("write");
        writeln!(file, "client.id=demo").expect("write");
        let values = load_properties(file.path()).expect("load");
        assert_eq!(values.get("client.id").map(String::as_str), Some("demo"));
        assert!(!values.contains_key("# header"));
    }

    #[test]
    fn client_config_should_accept_bootstrap_and_optional_properties_file() {
        let plain = client_config("127.0.0.1:9092", None).expect("plain config");
        // Creating a client fails without a live broker, but config construction must succeed.
        drop(plain);
        let mut file = tempfile::NamedTempFile::new().expect("cfg");
        writeln!(file, "client.id=from-file").expect("write");
        writeln!(file, "request.timeout.ms=5000").expect("write");
        let with_file = client_config("broker:9092", Some(file.path())).expect("with file");
        drop(with_file);
        let missing = client_config(
            "broker:9092",
            Some(std::path::Path::new("/no/such/file.props")),
        );
        assert!(missing.is_err(), "missing properties file must error");
    }
}
