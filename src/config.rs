//! Kafka client property loading and normalization.

mod gssapi;
mod oauth;
mod pem;

use std::{
    collections::HashMap,
    fs::File,
    ops::{Deref, DerefMut},
    path::Path,
};
use zeroize::Zeroize;

use krafka::{
    admin::{AdminClient, AdminClientBuilder},
    auth::{AuthConfig, TlsConfig},
};
use rdkafka::ClientConfig;

use crate::error::{Error, Result};

/// Loads a Kafka properties file.
pub fn load_properties(path: &Path) -> Result<HashMap<String, String>> {
    let mut values = AuthProperties::load(Some(path))?;
    Ok(std::mem::take(&mut values.0))
}

// Public load_properties keeps its owned HashMap API. Internal auth loading
// additionally clears owned credential strings on success and every error path.
#[derive(Default)]
struct AuthProperties(HashMap<String, String>);
fn secret_property(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.ends_with(".password")
        || key.ends_with(".secret")
        || key.ends_with(".passphrase")
        || matches!(
            key.as_str(),
            "ssl.key.pem"
                | "sasl.oauthbearer.config"
                | "sasl.oauthbearer.token"
                | "sasl.oauthbearer.token.endpoint.url"
                | "sasl.oauthbearer.assertion.private.key.pem"
                | "sasl.oauthbearer.ssl.key.pem"
                | "sasl.jaas.config"
        )
}
impl AuthProperties {
    fn clear_secrets(&mut self) {
        for (key, value) in &mut self.0 {
            if secret_property(key) {
                value.zeroize();
            }
        }
    }
    fn load(path: Option<&Path>) -> Result<Self> {
        let mut values = Self::default();
        if let Some(path) = path {
            java_properties::PropertiesIter::new(File::open(path)?)
                .read_into(|key, value| {
                    let secret = secret_property(&key);
                    if let Some(mut previous) = values.0.insert(key, value)
                        && secret
                    {
                        previous.zeroize();
                    }
                })
                .map_err(|error| Error::Config(error.to_string()))?;
        }
        Ok(values)
    }
}
impl Deref for AuthProperties {
    type Target = HashMap<String, String>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for AuthProperties {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl Drop for AuthProperties {
    fn drop(&mut self) {
        self.clear_secrets();
    }
}

/// Builds an rdkafka configuration from Java-compatible properties.
pub fn client_config(bootstrap: &str, path: Option<&Path>) -> Result<ClientConfig> {
    let mut values = AuthProperties::load(path)?;
    values.insert("bootstrap.servers".into(), bootstrap.into());
    build_client_config(&values)
}

pub(crate) fn client_config_with_defaults(
    bootstrap: &str,
    path: Option<&Path>,
    defaults: &[(&str, String)],
) -> Result<ClientConfig> {
    let mut values = AuthProperties::load(path)?;
    values
        .entry("bootstrap.servers".into())
        .or_insert_with(|| bootstrap.into());
    for (key, value) in defaults {
        values.entry((*key).into()).or_insert_with(|| value.clone());
    }
    build_client_config(&values)
}

fn build_client_config(values: &HashMap<String, String>) -> Result<ClientConfig> {
    token_auth(values)?;
    validate_auth_selection(values)?;
    let oauth = oauth::configured(values)?;
    let material = store_material(values)?;
    // Validate the same inline/encrypted material used by the protocol path.
    // Keep native public configuration getters unchanged.
    let _ = pem::material(values)?;

    let mut config = ClientConfig::new();
    let gssapi = gssapi::configure(values, &mut config)?;
    for (key, value) in values {
        if is_store_property(key, &material)
            || (oauth.is_some() && oauth::is_property(key))
            || (gssapi && gssapi::is_property(key))
        {
            continue;
        }
        if matches!(key.as_str(), "ssl.truststore.type" | "ssl.keystore.type")
            && value.eq_ignore_ascii_case("PEM")
        {
            continue;
        }
        if matches!(key.as_str(), "sasl.mechanism" | "sasl.mechanisms") {
            config.set("sasl.mechanisms", value.to_ascii_uppercase());
        } else {
            config.set(normalize_key(key), value);
        }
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
    if let Some(provider) = oauth {
        config.set_oauth_token_provider(provider.native());
    }
    Ok(config)
}

/// Builds the Rust protocol admin client used for APIs absent from librdkafka.
pub async fn protocol_admin(
    bootstrap: &str,
    timeout: std::time::Duration,
    path: Option<&Path>,
) -> Result<AdminClient> {
    let values = AuthProperties::load(path)?;
    let connect_timeout = timeout.min(std::time::Duration::from_secs(10));
    let mut builder = AdminClientBuilder::default()
        .bootstrap_servers(bootstrap)
        .client_id("kafka-cli-admin")
        .connect_timeout(connect_timeout)
        .request_timeout(timeout);
    let auth = protocol_auth(&values)?;
    drop(values);
    if let Some(auth) = auth {
        builder = builder.auth(auth);
    }
    Ok(builder.build().await?)
}

pub(crate) fn protocol_auth(values: &HashMap<String, String>) -> Result<Option<AuthConfig>> {
    let token_auth = token_auth(values)?;
    validate_auth_selection(values)?;
    if gssapi::selected(values) {
        let material = store_material(values)?;
        let tls = if values
            .get("security.protocol")
            .is_some_and(|value| value.eq_ignore_ascii_case("SASL_SSL"))
        {
            Some(protocol_tls(values, &material)?)
        } else {
            None
        };
        return gssapi::protocol_auth(values, tls).map(Some);
    }
    let oauth = oauth::configured(values)?;
    let material = store_material(values)?;
    let security = values
        .get("security.protocol")
        .map_or("PLAINTEXT", String::as_str)
        .to_ascii_uppercase();
    let tls = || protocol_tls(values, &material);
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
        ("SASL_PLAINTEXT", "OAUTHBEARER") => Some(AuthConfig::sasl_oauthbearer_provider(
            oauth
                .as_ref()
                .ok_or_else(|| Error::Config("OAuth provider is required".into()))?
                .protocol(),
        )),
        ("SASL_SSL", "OAUTHBEARER") => Some(AuthConfig::sasl_oauthbearer_provider_ssl(
            oauth
                .as_ref()
                .ok_or_else(|| Error::Config("OAuth provider is required".into()))?
                .protocol(),
            tls()?,
        )),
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

fn native_store_type(kind: &str) -> bool {
    ["JKS", "JCEKS", "PKCS12"]
        .iter()
        .any(|supported| kind.eq_ignore_ascii_case(supported))
}

fn validate_auth_selection(values: &HashMap<String, String>) -> Result<()> {
    if values
        .keys()
        .any(|key| key.eq_ignore_ascii_case("sasl.jaas.config"))
    {
        return Err(Error::Config(
            "sasl.jaas.config is a Java login-module setting; configure native credentials explicitly".into(),
        ));
    }
    if values.contains_key("ssl.keystore.alias")
        && !values
            .get("ssl.keystore.type")
            .is_some_and(|kind| native_store_type(kind))
    {
        return Err(Error::Config(
            "ssl.keystore.alias requires an explicit JKS/JCEKS/PKCS12 keystore".into(),
        ));
    }
    for prefix in ["ssl.truststore", "ssl.keystore"] {
        if values.contains_key(&format!("{prefix}.password"))
            && !values
                .get(&format!("{prefix}.type"))
                .is_some_and(|kind| native_store_type(kind))
        {
            return Err(Error::Config(
                "store passwords require an explicit JKS/JCEKS/PKCS12 type".into(),
            ));
        }
    }
    for keys in [
        &["ssl.ca.location", "ssl.truststore.location", "ssl.ca.pem"][..],
        &[
            "ssl.certificate.location",
            "ssl.keystore.location",
            "ssl.certificate.pem",
        ],
        &["ssl.key.location", "ssl.key.pem"],
    ] {
        let selected = keys
            .iter()
            .filter_map(|key| values.get(*key))
            .collect::<Vec<_>>();
        let file_aliases_only = !values.contains_key(keys[keys.len() - 1]);
        let jks_store = match keys[0] {
            "ssl.ca.location" => values.get("ssl.truststore.type"),
            "ssl.certificate.location" => values.get("ssl.keystore.type"),
            _ => None,
        }
        .is_some_and(|kind| native_store_type(kind));
        if selected.len() > 1
            && !(file_aliases_only
                && !jks_store
                && selected.windows(2).all(|pair| pair[0] == pair[1]))
        {
            return Err(Error::Config(format!(
                "conflicting authentication properties: {}",
                keys.join(", ")
            )));
        }
    }
    if let (Some(one), Some(many)) = (values.get("sasl.mechanism"), values.get("sasl.mechanisms"))
        && !one.eq_ignore_ascii_case(many)
    {
        return Err(Error::Config(
            "conflicting authentication properties: sasl.mechanism, sasl.mechanisms".into(),
        ));
    }
    Ok(())
}

fn protocol_tls(values: &HashMap<String, String>, material: &StoreMaterial) -> Result<TlsConfig> {
    let converted = pem::material(values)?;
    let material = &StoreMaterial {
        ca: material.ca.clone().or(converted.ca),
        identity: material.identity.clone().or(converted.identity),
    };
    let ca_path = values
        .get("ssl.ca.location")
        .or_else(|| values.get("ssl.truststore.location"));
    let mut tls = material.ca.as_ref().map_or_else(
        || {
            if ca_path.is_some() {
                TlsConfig::new()
            } else {
                TlsConfig::new().with_native_roots()
            }
        },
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
            values
                .get("ssl.certificate.location")
                .or_else(|| values.get("ssl.keystore.location")),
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
    if let Some(cipher_list) = values.get("ssl.cipher.suites") {
        tls = tls.with_native_cipher_list(cipher_list);
    }
    // The server signing key can also exceed rustls's algorithm set, even
    // without a client identity. Keep one application TLS policy for both.
    Ok(tls.with_native_openssl())
}

#[derive(Default)]
struct StoreMaterial {
    ca: Option<Vec<Vec<u8>>>,
    identity: Option<crate::jks::Identity>,
}

fn is_store_property(key: &str, material: &StoreMaterial) -> bool {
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
                    | "ssl.keystore.alias"
                    | "ssl.key.password"
            ))
}

fn store_material(values: &HashMap<String, String>) -> Result<StoreMaterial> {
    let mut material = StoreMaterial::default();
    for (prefix, identity) in [("ssl.truststore", false), ("ssl.keystore", true)] {
        let Some(kind) = values.get(&format!("{prefix}.type")) else {
            continue;
        };
        if kind.eq_ignore_ascii_case("PEM") {
            continue;
        }
        if !native_store_type(kind) {
            return Err(Error::Config(
                "unsupported TLS store type; supported types are JKS, JCEKS, PKCS12 and PEM".into(),
            ));
        }
        let path = values.get(&format!("{prefix}.location")).ok_or_else(|| {
            Error::Config(format!("{prefix}.location is required for a TLS store"))
        })?;
        let password = values.get(&format!("{prefix}.password")).ok_or_else(|| {
            Error::Config(format!(
                "{prefix}.password is required for store integrity validation"
            ))
        })?;
        let store = if kind.eq_ignore_ascii_case("JKS") {
            crate::jks::Store::load(Path::new(path), password)?
        } else {
            crate::jks::Store::load_format(Path::new(path), kind, password)?
        };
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
                    "TLS keystore conflicts with explicit PEM identity".into(),
                ));
            }
            let key_password = values.get("ssl.key.password").unwrap_or(password);
            material.identity = Some(match values.get("ssl.keystore.alias") {
                Some(alias) => store.identity_with_alias(key_password, Some(alias))?,
                None => store.identity(key_password)?,
            });
        } else {
            if values.contains_key("ssl.ca.location") || values.contains_key("ssl.ca.pem") {
                return Err(Error::Config(
                    "TLS truststore conflicts with explicit PEM CA".into(),
                ));
            }
            if store.certs.is_empty() {
                return Err(Error::Config(
                    "TLS truststore contains no certificates".into(),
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
    fn equivalent_aliases_are_deterministic_but_different_representations_conflict() {
        let mut values = HashMap::from([
            ("security.protocol".into(), "SASL_SSL".into()),
            ("ssl.ca.location".into(), "/same/ca.pem".into()),
            ("ssl.truststore.location".into(), "/same/ca.pem".into()),
            ("ssl.truststore.type".into(), "PEM".into()),
            ("sasl.mechanism".into(), "plain".into()),
            ("sasl.mechanisms".into(), "PLAIN".into()),
            ("sasl.username".into(), "alice".into()),
            ("sasl.password".into(), "SECRET-MARKER".into()),
        ]);
        let native = build_client_config(&values).unwrap();
        assert_eq!(native.get("ssl.ca.location"), Some("/same/ca.pem"));
        assert_eq!(native.get("sasl.mechanisms"), Some("PLAIN"));
        assert_eq!(native.get("sasl.mechanism"), None);
        let auth = protocol_auth(&values).unwrap().unwrap();
        assert!(!auth.tls_config().unwrap().use_native_roots());
        values.insert("ssl.ca.pem".into(), "/same/ca.pem".into());
        assert!(build_client_config(&values).is_err());
        values.remove("ssl.ca.pem");
        values.insert("ssl.truststore.type".into(), "JKS".into());
        assert!(
            build_client_config(&values)
                .unwrap_err()
                .to_string()
                .contains("conflicting")
        );
    }

    #[test]
    fn auth_alias_conflicts_are_rejected_before_any_backend_or_store_io() {
        for pair in [
            ["ssl.ca.location", "ssl.truststore.location"],
            ["ssl.ca.location", "ssl.ca.pem"],
            ["ssl.certificate.location", "ssl.keystore.location"],
            ["ssl.key.location", "ssl.key.pem"],
            ["sasl.mechanism", "sasl.mechanisms"],
        ] {
            let values = HashMap::from([
                (pair[0].into(), "SECRET-A".into()),
                (pair[1].into(), "SECRET-B".into()),
            ]);
            for error in [
                build_client_config(&values).unwrap_err(),
                protocol_auth(&values).unwrap_err(),
            ] {
                let error = error.to_string();
                assert!(error.contains("conflicting authentication"));
                assert!(!error.contains("SECRET-A") && !error.contains("SECRET-B"));
            }
        }
    }

    #[tokio::test]
    async fn explicit_pem_aliases_pin_roots_and_binary_or_empty_files_cannot_fall_back() {
        for payload in [
            &b""[..],
            &b"\xce\xce\xce\xce\0\0\0\x02"[..],
            &b"\x30\x82\0\x10"[..],
        ] {
            let mut file = tempfile::NamedTempFile::new().unwrap();
            file.write_all(payload).unwrap();
            let values = HashMap::from([
                ("security.protocol".into(), "SSL".into()),
                ("ssl.truststore.type".into(), "PEM".into()),
                (
                    "ssl.truststore.location".into(),
                    file.path().to_str().unwrap().into(),
                ),
            ]);
            let native = build_client_config(&values).unwrap();
            assert!(native.get("ssl.truststore.type").is_none());
            assert!(native.create::<rdkafka::producer::BaseProducer>().is_err());
            let auth = protocol_auth(&values).unwrap().unwrap();
            let tls = auth.tls_config().unwrap();
            assert!(!tls.use_native_roots());
            assert!(tls.verify_server_cert());
            assert!(krafka::auth::build_tls_config(tls).await.is_err());
        }
        let values = HashMap::from([
            ("security.protocol".into(), "SSL".into()),
            ("ssl.keystore.type".into(), "PEM".into()),
            ("ssl.keystore.location".into(), "/fixture/cert.pem".into()),
            ("ssl.key.location".into(), "/fixture/key.pem".into()),
        ]);
        // PEM identities are converted before either transport connects; a
        // missing file must not defer into an interactive native key loader.
        assert!(protocol_auth(&values).is_err());
        assert!(build_client_config(&values).is_err());
        for key in [
            "ssl.ca.pem",
            "ssl.certificate.pem",
            "ssl.key.pem",
            "ssl.key.password",
        ] {
            let mut values = HashMap::from([("security.protocol".into(), "SSL".into())]);
            values.insert(key.into(), "PRIVATE-SECRET-MARKER".into());
            let error = protocol_auth(&values).unwrap_err().to_string();
            let expected = if matches!(key, "ssl.certificate.pem" | "ssl.key.pem") {
                "configured together"
            } else {
                "invalid PEM"
            };
            assert!(error.contains(expected), "{key}: {error}");
            assert!(!error.contains("PRIVATE-SECRET-MARKER"));
        }
    }

    #[test]
    fn owned_auth_properties_cleanup_covers_skipped_store_passwords_and_secret_strings() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(file, "sasl.password=first\nsasl.password=last\n").unwrap();
        let loaded = AuthProperties::load(Some(file.path())).unwrap();
        assert_eq!(loaded["sasl.password"], "last");
        let mut values = AuthProperties::default();
        for key in [
            "ssl.truststore.password",
            "ssl.keystore.password",
            "ssl.key.password",
            "ssl.key.pem",
            "sasl.password",
            "sasl.oauthbearer.config",
            "sasl.oauthbearer.token",
            "sasl.oauthbearer.ssl.key.pem",
            "sasl.oauthbearer.assertion.private.key.pem",
            "sasl.oauthbearer.assertion.private.key.passphrase",
            "sasl.oauthbearer.token.endpoint.url",
            "sasl.jaas.config",
            "SASL.JAAS.CONFIG",
            "SASL.PASSWORD",
            "SSL.KEY.PEM",
            "SASL.OAUTHBEARER.CONFIG",
            "SSL.TRUSTSTORE.PASSWORD",
            "VENDOR.SECRET",
            "vendor.secret",
        ] {
            values.insert(key.into(), "SECRET-MARKER".into());
        }
        values.insert("ssl.certificate.pem".into(), "PUBLIC-CERT".into());
        values.insert("SSL.CERTIFICATE.PEM".into(), "PUBLIC-CERT".into());
        values.clear_secrets();
        assert!(values["sasl.jaas.config"].is_empty());
        assert!(values["SASL.JAAS.CONFIG"].is_empty());
        for key in [
            "SASL.PASSWORD",
            "SSL.KEY.PEM",
            "SASL.OAUTHBEARER.CONFIG",
            "SSL.TRUSTSTORE.PASSWORD",
            "VENDOR.SECRET",
        ] {
            assert!(values[key].is_empty(), "uppercase secret was not cleared");
        }
        for (key, value) in values.iter() {
            if secret_property(key) {
                assert!(value.is_empty());
            }
        }
        assert_eq!(values["ssl.certificate.pem"], "PUBLIC-CERT");
        assert_eq!(values["SSL.CERTIFICATE.PEM"], "PUBLIC-CERT");
        drop(values);
    }

    #[test]
    fn delegation_token_and_jks_remain_independent_auth_layers() {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(
                include_str!("../tests/fixtures/kafka-jks/server-ca.b64")
                    .lines()
                    .collect::<String>(),
            )
            .unwrap();
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(&bytes).unwrap();
        let values = HashMap::from([
            ("security.protocol".into(), "SASL_SSL".into()),
            ("sasl.mechanism".into(), "SCRAM-SHA-512".into()),
            ("sasl.token.auth".into(), "true".into()),
            ("sasl.username".into(), "token-id".into()),
            ("sasl.password".into(), "TOKEN-HMAC-MARKER".into()),
            ("ssl.truststore.type".into(), "JKS".into()),
            (
                "ssl.truststore.location".into(),
                file.path().to_str().unwrap().into(),
            ),
            (
                "ssl.truststore.password".into(),
                "jks-store-password".into(),
            ),
        ]);
        let native = build_client_config(&values).unwrap();
        assert!(
            native
                .get("ssl.ca.pem")
                .unwrap()
                .contains("BEGIN CERTIFICATE")
        );
        assert_eq!(native.get("sasl.password"), Some("TOKEN-HMAC-MARKER"));
        let auth = protocol_auth(&values).unwrap().unwrap();
        assert!(auth.scram_token_auth());
        assert!(!auth.tls_config().unwrap().use_native_roots());
        assert!(!format!("{native:?} {auth:?}").contains("TOKEN-HMAC-MARKER"));
    }

    #[test]
    fn explicit_jks_alias_selects_only_requested_key_in_both_transports() {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(
                include_str!("../tests/fixtures/kafka-jks/multi-key.b64")
                    .lines()
                    .collect::<String>(),
            )
            .unwrap();
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(&bytes).unwrap();
        let mut values = HashMap::from([
            ("security.protocol".into(), "SSL".into()),
            ("ssl.keystore.type".into(), "JKS".into()),
            (
                "ssl.keystore.location".into(),
                file.path().to_str().unwrap().into(),
            ),
            (
                "ssl.keystore.password".into(),
                "alias-store-password".into(),
            ),
            ("ssl.key.password".into(), "rsa-key-password".into()),
            ("ssl.keystore.alias".into(), "RSA-CLIENT".into()),
        ]);
        let native = build_client_config(&values).unwrap();
        assert!(native.get("ssl.keystore.alias").is_none());
        assert!(native.get("ssl.key.pem").unwrap().contains("PRIVATE KEY"));
        let auth = protocol_auth(&values).unwrap().unwrap();
        assert!(!format!("{native:?} {auth:?}").contains("rsa-key-password"));
        for alias in ["missing", "cert-only", "EC-CLIENT"] {
            values.insert("ssl.keystore.alias".into(), alias.into());
            assert!(build_client_config(&values).is_err());
            assert!(protocol_auth(&values).is_err());
        }
        values.remove("ssl.keystore.alias");
        assert!(build_client_config(&values).is_err());
        assert!(protocol_auth(&values).is_err());
        values.insert("ssl.keystore.alias".into(), "RSA-CLIENT".into());
        values.insert("ssl.keystore.type".into(), "PEM".into());
        assert!(build_client_config(&values).is_err());
        assert!(protocol_auth(&values).is_err());
    }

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

    #[tokio::test]
    async fn protocol_auth_tls_scram_preserves_ca_identity_and_redacts_password() {
        use base64::Engine;
        use krafka::auth::{SaslMechanism, SecurityProtocol};
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(
                include_str!("../tests/fixtures/kafka-jks/client-unicode.b64")
                    .lines()
                    .collect::<String>(),
            )
            .unwrap();
        let mut store_file = tempfile::NamedTempFile::new().unwrap();
        store_file.write_all(&bytes).unwrap();
        let (chain, key) = crate::jks::Store::load(store_file.path(), "密碼🔑")
            .unwrap()
            .identity("鍵🔐")
            .unwrap();
        let mut cert_file = tempfile::NamedTempFile::new().unwrap();
        cert_file
            .write_all(crate::jks::pem("CERTIFICATE", &chain[0]).as_bytes())
            .unwrap();
        let mut key_file = tempfile::NamedTempFile::new().unwrap();
        key_file
            .write_all(crate::jks::pem("PRIVATE KEY", &key).as_bytes())
            .unwrap();
        let mut ca_file = tempfile::NamedTempFile::new().unwrap();
        ca_file
            .write_all(crate::jks::pem("CERTIFICATE", chain.last().unwrap()).as_bytes())
            .unwrap();
        for (name, mechanism) in [
            ("SCRAM-SHA-256", SaslMechanism::ScramSha256),
            ("SCRAM-SHA-512", SaslMechanism::ScramSha512),
        ] {
            let values = HashMap::from([
                ("security.protocol".into(), "SASL_SSL".into()),
                ("sasl.mechanism".into(), name.into()),
                ("sasl.username".into(), "alice".into()),
                ("sasl.password".into(), "test-secret-marker".into()),
                (
                    "ssl.ca.location".into(),
                    ca_file.path().to_str().unwrap().into(),
                ),
                (
                    "ssl.certificate.location".into(),
                    cert_file.path().to_str().unwrap().into(),
                ),
                (
                    "ssl.key.location".into(),
                    key_file.path().to_str().unwrap().into(),
                ),
            ]);
            let auth = protocol_auth(&values).expect("valid config").expect("auth");
            assert_eq!(auth.security_protocol(), &SecurityProtocol::SaslSsl);
            assert_eq!(auth.sasl_mechanism(), Some(&mechanism));
            assert!(!auth.scram_channel_binding());
            let tls = auth.tls_config().expect("TLS configured");
            assert!(tls.verify_server_cert());
            assert_eq!(tls.ca_cert_path(), ca_file.path().to_str());
            assert!(tls.client_cert_path().is_none());
            assert!(tls.client_key_path().is_none());
            krafka::auth::tls::build_transport_connector(tls)
                .await
                .unwrap();
            let native = build_client_config(&values).unwrap();
            assert_eq!(native.get("ssl.key.location"), key_file.path().to_str());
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
