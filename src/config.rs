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
    token_auth(&values)?;
    let material = jks_material(&values)?;

    let mut config = ClientConfig::new();
    for (key, value) in values {
        if is_jks_property(&key, &material) {
            continue;
        }
        config.set(normalize_key(&key), value);
    }
    if let Some(certs) = material.ca {
        let mut pem = String::new();
        for cert in certs {
            pem.push_str(&crate::jks::pem("CERTIFICATE", &cert));
        }
        config.set("ssl.ca.pem", pem);
    }
    if let Some((chain, key)) = material.identity {
        let mut pem = String::new();
        for cert in chain {
            pem.push_str(&crate::jks::pem("CERTIFICATE", &cert));
        }
        config.set("ssl.certificate.pem", pem);
        config.set("ssl.key.pem", &*crate::jks::pem("PRIVATE KEY", &key));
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
    let token_auth = token_auth(values)?;
    let material = jks_material(values)?;
    let security = values
        .get("security.protocol")
        .map_or("PLAINTEXT", String::as_str)
        .to_ascii_uppercase();
    let tls = || -> Result<TlsConfig> {
        let mut tls = material.ca.as_ref().map_or_else(
            || TlsConfig::new().with_native_roots(),
            |certs| TlsConfig::new().with_ca_cert_der(certs.clone()),
        );
        if material.ca.is_none()
            && let Some(ca) = values
                .get("ssl.ca.location")
                .or_else(|| values.get("ssl.truststore.location"))
        {
            tls = tls.with_ca_cert(ca);
        }
        if let Some((chain, key)) = &material.identity {
            tls = tls.with_client_cert_der(chain.clone(), key.to_vec());
        } else {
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
        .or_else(|| values.get("sasl.mechanisms"))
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
    Ok(auth.map(|auth| auth.with_scram_token_auth(token_auth)))
}

#[derive(Default)]
struct JksMaterial {
    ca: Option<Vec<Vec<u8>>>,
    identity: Option<crate::jks::Identity>,
}

fn is_jks_property(key: &str, material: &JksMaterial) -> bool {
    (material.ca.is_some()
        && matches!(
            key,
            "ssl.truststore.type" | "ssl.truststore.location" | "ssl.truststore.password"
        ))
        || (material.identity.is_some()
            && matches!(
                key,
                "ssl.keystore.type"
                    | "ssl.keystore.location"
                    | "ssl.keystore.password"
                    | "ssl.key.password"
            ))
}

fn jks_material(values: &HashMap<String, String>) -> Result<JksMaterial> {
    let mut material = JksMaterial::default();
    for (prefix, identity) in [("ssl.truststore", false), ("ssl.keystore", true)] {
        let Some(kind) = values.get(&format!("{prefix}.type")) else {
            continue;
        };
        if kind.eq_ignore_ascii_case("PEM") {
            continue;
        }
        if !kind.eq_ignore_ascii_case("JKS") {
            return Err(Error::Config(
                "unsupported TLS store type; supported types are JKS and PEM, not JCEKS or PKCS12"
                    .into(),
            ));
        }
        let path = values
            .get(&format!("{prefix}.location"))
            .ok_or_else(|| Error::Config(format!("{prefix}.location is required for JKS")))?;
        let password = values.get(&format!("{prefix}.password")).ok_or_else(|| {
            Error::Config(format!(
                "{prefix}.password is required for JKS integrity validation"
            ))
        })?;
        let store = crate::jks::Store::load(Path::new(path), password)?;
        if identity {
            if [
                "ssl.certificate.location",
                "ssl.key.location",
                "ssl.certificate.pem",
                "ssl.key.pem",
            ]
            .iter()
            .any(|key| values.contains_key(*key))
            {
                return Err(Error::Config(
                    "JKS keystore conflicts with explicit PEM identity".into(),
                ));
            }
            material.identity =
                Some(store.identity(values.get("ssl.key.password").unwrap_or(password))?);
        } else {
            if values.contains_key("ssl.ca.location") || values.contains_key("ssl.ca.pem") {
                return Err(Error::Config(
                    "JKS truststore conflicts with explicit PEM CA".into(),
                ));
            }
            if store.certs.is_empty() {
                return Err(Error::Config(
                    "JKS truststore contains no trusted certificate entries".into(),
                ));
            }
            material.ca = Some(store.certs);
        }
    }
    Ok(material)
}

fn token_auth(values: &HashMap<String, String>) -> Result<bool> {
    let enabled = match values
        .get("sasl.token.auth")
        .map(|value| value.to_ascii_lowercase())
    {
        None => false,
        Some(value) if value == "false" => false,
        Some(value) if value == "true" => true,
        Some(_) => {
            return Err(Error::Config(
                "sasl.token.auth must be true or false".into(),
            ));
        }
    };
    if enabled {
        let protocol = values
            .get("security.protocol")
            .map(|value| value.to_ascii_uppercase());
        let mechanism = values
            .get("sasl.mechanism")
            .or_else(|| values.get("sasl.mechanisms"))
            .map(|value| value.to_ascii_uppercase());
        if !matches!(protocol.as_deref(), Some("SASL_SSL" | "SASL_PLAINTEXT"))
            || !matches!(
                mechanism.as_deref(),
                Some("SCRAM-SHA-256" | "SCRAM-SHA-512")
            )
        {
            return Err(Error::Config("sasl.token.auth requires SASL_SSL or SASL_PLAINTEXT with SCRAM-SHA-256 or SCRAM-SHA-512".into()));
        }
    }
    Ok(enabled)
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
    fn java_unicode_password_escapes_support_pairs_without_echoing_invalid_input() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(br"password=\u5bc6\u78bc\ud83d\udd11")
            .unwrap();
        assert_eq!(load_properties(file.path()).unwrap()["password"], "密碼🔑");
        for invalid in [
            r"\ud83d",
            r"\udd11",
            r"\udd11\ud83d",
            r"\ud83d\ud83d",
            r"\ud83d\u0041",
            r"\ud83d\uXYZ1",
        ] {
            let mut file = tempfile::NamedTempFile::new().unwrap();
            write!(file, "password=SECRET-MARKER{invalid}").unwrap();
            let error = load_properties(file.path()).unwrap_err();
            assert!(!format!("{error:?} {error}").contains("SECRET-MARKER"));
        }
    }

    #[test]
    fn native_token_auth_defaults_to_false_and_reports_the_configured_value() {
        let native = client_config("localhost:9092", None)
            .unwrap()
            .create_native_config()
            .expect("create linked native SDK config");
        assert_eq!(native.get("sasl.token.auth").unwrap(), "false");
        let mut config = ClientConfig::new();
        config.set("sasl.token.auth", "true");
        let native = config.create_native_config().unwrap();
        assert_eq!(native.get("sasl.token.auth").unwrap(), "true");
    }

    #[test]
    fn delegation_token_configuration_is_shared_by_native_and_protocol_transports() {
        for protocol in ["SASL_PLAINTEXT", "SASL_SSL"] {
            for mechanism in ["SCRAM-SHA-256", "SCRAM-SHA-512"] {
                let values = HashMap::from([
                    ("security.protocol".into(), protocol.into()),
                    ("sasl.mechanism".into(), mechanism.into()),
                    ("sasl.token.auth".into(), "true".into()),
                    ("sasl.username".into(), "token-id".into()),
                    ("sasl.password".into(), "token-hmac-secret".into()),
                ]);
                let auth = protocol_auth(&values).unwrap().unwrap();
                assert!(auth.scram_token_auth());
                assert!(!format!("{auth:?}").contains("token-hmac-secret"));
                let mut file = tempfile::NamedTempFile::new().unwrap();
                for (key, value) in values {
                    writeln!(file, "{key}={value}").unwrap();
                }
                client_config("localhost:9092", Some(file.path()))
                    .unwrap()
                    .create_native_config()
                    .expect("native SDK recognizes sasl.token.auth");
            }
        }
    }

    #[test]
    fn delegation_token_flag_requires_scram_and_rejects_invalid_boolean_without_echoing_it() {
        for protocol in ["SSL", "PLAINTEXT", "SASL_SSL", "SASL_PLAINTEXT"] {
            let values = HashMap::from([
                ("security.protocol".into(), protocol.into()),
                ("sasl.mechanism".into(), "PLAIN".into()),
                ("sasl.token.auth".into(), "true".into()),
            ]);
            assert!(
                protocol_auth(&values)
                    .unwrap_err()
                    .to_string()
                    .contains("SCRAM")
            );
        }
        let values = HashMap::from([("sasl.token.auth".into(), "not-a-boolean-secret".into())]);
        let error = protocol_auth(&values).unwrap_err().to_string();
        assert!(error.contains("true or false"));
        assert!(!error.contains("not-a-boolean-secret"));
    }

    #[test]
    fn token_extension_is_signed_without_disclosing_the_hmac_in_client_first_message() {
        use krafka::auth::{ChannelBinding, ScramClient, ScramMechanism};
        for mechanism in [ScramMechanism::Sha256, ScramMechanism::Sha512] {
            let mut client =
                ScramClient::new("token-id", "hmac-secret", mechanism, ChannelBinding::None)
                    .with_token_auth(true);
            let first = String::from_utf8(client.client_first_message()).unwrap();
            assert!(first.starts_with("n,,n=token-id,r="));
            assert!(first.ends_with(",tokenauth=true"));
            assert!(!first.contains("hmac-secret"));
        }
    }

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
