//! Shared native OAuth credentials. JWT claims are metadata, not verification:
//! the broker must validate the signature, issuer and audience.

use super::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rdkafka::oauth::{OAuthBearerToken, OAuthTokenRequest};
use serde::Deserialize;
use std::{
    borrow::Cow,
    collections::HashMap,
    fs::File,
    io::Read,
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;

mod assertion;
mod endpoint;
mod http;

const LIMIT: usize = 1024 * 1024;

enum Source {
    Static(Zeroizing<String>),
    File(PathBuf),
    Http(Arc<endpoint::Endpoint>, String),
}

pub(super) struct Provider {
    source: Source,
}

struct Token {
    value: Zeroizing<String>,
    principal: String,
    expires_ms: i64,
}

#[derive(Deserialize)]
struct Claims<'a> {
    exp: i64,
    #[serde(borrow)]
    sub: Cow<'a, str>,
}

fn failure() -> String {
    "OAuth credential could not be loaded or is invalid".into()
}

fn parse(value: Zeroizing<String>) -> std::result::Result<Token, String> {
    if value.is_empty() || value.len() > LIMIT || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(failure());
    }
    let mut parts = value.split('.');
    let header = parts.next().filter(|p| !p.is_empty());
    let payload = parts.next().filter(|p| !p.is_empty());
    let signature = parts.next().filter(|p| !p.is_empty());
    if header.is_none() || signature.is_none() || parts.next().is_some() {
        return Err(failure());
    }
    let decoded = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(payload.ok_or_else(failure)?)
            .map_err(|_| failure())?,
    );
    let claims: Claims<'_> = serde_json::from_slice(&decoded).map_err(|_| failure())?;
    let expires_ms = claims.exp.checked_mul(1000).ok_or_else(failure)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .ok_or_else(failure)?;
    if expires_ms <= now
        || expires_ms > i64::MAX / 1000
        || claims.sub.is_empty()
        || claims.sub.len() > 8192
        || claims.sub.as_bytes().contains(&0)
    {
        return Err(failure());
    }
    let principal = claims.sub.into_owned();
    Ok(Token {
        value,
        principal,
        expires_ms,
    })
}

impl Provider {
    fn fetch(&self, request: &OAuthTokenRequest) -> std::result::Result<Token, String> {
        if request.is_cancelled() {
            return Err(failure());
        }
        let value = match &self.source {
            Source::Http(client, principal) => {
                let mut response = client
                    .fetch_token(request.cancellation_flag())
                    .map_err(|_| failure())?;
                let value = std::mem::take(&mut response.access_token);
                if value.split('.').count() == 3 {
                    let mut token = parse(value)?;
                    if let Some(seconds) = response.expires_in {
                        token.expires_ms = token.expires_ms.min(expiry(seconds)?);
                    }
                    return Ok(token);
                }
                let expires_ms = expiry(response.expires_in.ok_or_else(failure)?)?;
                if principal.is_empty() || principal.len() > 8192 || principal.contains('\0') {
                    return Err(failure());
                }
                return Ok(Token {
                    value,
                    principal: principal.clone(),
                    expires_ms,
                });
            }
            Source::Static(value) => value.clone(),
            Source::File(path) => {
                if !std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file()) {
                    return Err(failure());
                }
                let mut bytes = Zeroizing::new(Vec::new());
                File::open(path)
                    .map_err(|_| failure())?
                    .take((LIMIT + 1) as u64)
                    .read_to_end(&mut bytes)
                    .map_err(|_| failure())?;
                if bytes.len() > LIMIT {
                    return Err(failure());
                }
                let value = std::str::from_utf8(&bytes).map_err(|_| failure())?;
                Zeroizing::new(value.trim_ascii().to_owned())
            }
        };
        if request.is_cancelled() {
            return Err(failure());
        }
        parse(value)
    }

    pub(super) fn native(self: &Arc<Self>) -> impl rdkafka::oauth::OAuthTokenProvider + use<> {
        let provider = self.clone();
        move |request: &OAuthTokenRequest| {
            let token = provider.fetch(request)?;
            Ok(OAuthBearerToken::new(
                token.value.to_string(),
                token.principal,
                token.expires_ms,
            ))
        }
    }

    pub(super) fn protocol(
        self: &Arc<Self>,
    ) -> impl krafka::auth::OAuthBearerTokenProvider + use<> {
        let provider = self.clone();
        move || {
            let provider = provider.clone();
            async move {
                struct CancelOnDrop(OAuthTokenRequest);
                impl Drop for CancelOnDrop {
                    fn drop(&mut self) {
                        self.0.cancel();
                    }
                }
                let request = OAuthTokenRequest::default();
                let _cancel = CancelOnDrop(request.clone());
                let token = tokio::task::spawn_blocking(move || provider.fetch(&request))
                    .await
                    .map_err(|_| krafka::error::KrafkaError::auth(failure()))?
                    .map_err(|_| krafka::error::KrafkaError::auth(failure()))?;
                Ok(krafka::auth::OAuthBearerToken::new(token.value.to_string())
                    .with_lifetime_ms(token.expires_ms))
            }
        }
    }
}

pub(super) fn is_property(key: &str) -> bool {
    key.starts_with("sasl.oauthbearer.")
        || matches!(
            key,
            "sasl.login.connect.timeout.ms" | "sasl.login.read.timeout.ms"
        )
}

pub(super) fn configured(values: &HashMap<String, String>) -> Result<Option<Arc<Provider>>> {
    let token = values.get("sasl.oauthbearer.token");
    let file = values.get("sasl.oauthbearer.token.file");
    let endpoint = values.get("sasl.oauthbearer.token.endpoint.url");
    let oauth = values
        .get("sasl.mechanism")
        .or_else(|| values.get("sasl.mechanisms"))
        .is_some_and(|value| value.eq_ignore_ascii_case("OAUTHBEARER"));
    if token.is_none() && file.is_none() && endpoint.is_none() && !oauth {
        return Ok(None);
    }
    validate_keys(values, endpoint.is_some())?;
    if !oauth
        || !values.get("security.protocol").is_some_and(|value| {
            value.eq_ignore_ascii_case("SASL_SSL") || value.eq_ignore_ascii_case("SASL_PLAINTEXT")
        })
    {
        return Err(Error::Config(
            "OAuth credentials require a SASL security protocol and OAUTHBEARER".into(),
        ));
    }
    let source = match (token, file, endpoint) {
        (Some(token), None, None) => Source::Static(Zeroizing::new(token.clone())),
        (None, Some(file), None) if !file.is_empty() => Source::File(PathBuf::from(file)),
        (None, None, Some(endpoint)) => {
            if let Some(path) = file_url(endpoint)? {
                Source::File(path)
            } else {
                let (client, principal) = http::configured(values, endpoint)?;
                Source::Http(Arc::new(client), principal)
            }
        }
        _ => {
            return Err(Error::Config(
                "configure exactly one OAuth token source".into(),
            ));
        }
    };
    let selected = retriever(values)?;
    let compatible = match &source {
        Source::Static(_) => selected == Retriever::Default && !jwt_bearer(values)?,
        Source::File(_) => {
            matches!(selected, Retriever::Default | Retriever::File) && !jwt_bearer(values)?
        }
        Source::Http(_, _) => selected != Retriever::File,
    };
    if !compatible {
        return Err(Error::Config(
            "OAuth retriever does not match the token source".into(),
        ));
    }
    Ok(Some(Arc::new(Provider { source })))
}

fn file_url(value: &str) -> Result<Option<PathBuf>> {
    let Some((scheme, path)) = value.split_once(':') else {
        return Ok(None);
    };
    if !scheme.eq_ignore_ascii_case("file") {
        return Ok(None);
    }
    let invalid =
        || Error::Config("OAuth token file URL must contain an absolute local UTF-8 path".into());
    let path = path.strip_prefix("//").unwrap_or(path);
    if !path.starts_with('/') || path.contains(['?', '#']) {
        return Err(invalid());
    }
    let mut decoded = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        let byte = if byte == b'%' {
            let high = bytes
                .next()
                .and_then(|b| char::from(b).to_digit(16))
                .ok_or_else(invalid)?;
            let low = bytes
                .next()
                .and_then(|b| char::from(b).to_digit(16))
                .ok_or_else(invalid)?;
            u8::try_from(high * 16 + low).map_err(|_| invalid())?
        } else {
            byte
        };
        if byte == 0 {
            return Err(invalid());
        }
        decoded.push(byte);
    }
    Ok(Some(PathBuf::from(
        String::from_utf8(decoded).map_err(|_| invalid())?,
    )))
}

fn validate_keys(values: &HashMap<String, String>, endpoint: bool) -> Result<()> {
    const KEYS: &[&str] = &[
        "token",
        "token.file",
        "token.endpoint.url",
        "client.id",
        "client.secret",
        "client.credentials.client.id",
        "client.credentials.client.secret",
        "scope",
        "credentials.location",
        "header.urlencode",
        "method",
        "grant.type",
        "jwt.retriever.class",
        "assertion.file",
        "assertion.algorithm",
        "assertion.private.key.file",
        "assertion.private.key.pem",
        "assertion.private.key.passphrase",
        "assertion.template.file",
        "assertion.jwt.template.file",
        "assertion.claim.aud",
        "assertion.claim.iss",
        "assertion.claim.sub",
        "assertion.claim.exp.seconds",
        "assertion.claim.nbf.seconds",
        "assertion.claim.jti.include",
    ];
    const TLS_KEYS: &[&str] = &[
        "ca.pem",
        "ca.location",
        "truststore.location",
        "truststore.type",
        "truststore.password",
        "certificate.pem",
        "certificate.location",
        "key.pem",
        "key.location",
        "key.password",
        "keystore.location",
        "keystore.type",
        "keystore.password",
        "keystore.alias",
        "cipher.suites",
    ];
    for key in values.keys() {
        if let Some(key) = key.strip_prefix("sasl.oauthbearer.") {
            let supported = key
                .strip_prefix("ssl.")
                .map_or_else(|| KEYS.contains(&key), |key| TLS_KEYS.contains(&key));
            if !supported {
                return Err(Error::Config("unsupported OAuth setting".into()));
            }
            if !endpoint
                && !matches!(
                    key,
                    "token" | "token.file" | "method" | "jwt.retriever.class"
                )
            {
                return Err(Error::Config(
                    "OAuth endpoint settings require a token endpoint".into(),
                ));
            }
        }
    }
    if values
        .get("sasl.oauthbearer.method")
        .is_some_and(|value| !matches!(value.as_str(), "default" | "oidc"))
    {
        return Err(Error::Config("unsupported OAuth login method".into()));
    }
    jwt_bearer(values)?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Retriever {
    Default,
    File,
    ClientCredentials,
    JwtBearer,
}

fn retriever(values: &HashMap<String, String>) -> Result<Retriever> {
    match values
        .get("sasl.oauthbearer.jwt.retriever.class")
        .map(String::as_str)
    {
        None | Some("org.apache.kafka.common.security.oauthbearer.DefaultJwtRetriever") => {
            Ok(Retriever::Default)
        }
        Some("org.apache.kafka.common.security.oauthbearer.FileJwtRetriever") => {
            Ok(Retriever::File)
        }
        Some("org.apache.kafka.common.security.oauthbearer.ClientCredentialsJwtRetriever") => {
            Ok(Retriever::ClientCredentials)
        }
        Some("org.apache.kafka.common.security.oauthbearer.JwtBearerJwtRetriever") => {
            Ok(Retriever::JwtBearer)
        }
        _ => Err(Error::Config(
            "unsupported OAuth JWT retriever class".into(),
        )),
    }
}

fn jwt_bearer(values: &HashMap<String, String>) -> Result<bool> {
    let retriever = retriever(values)?;
    let grant = match values
        .get("sasl.oauthbearer.grant.type")
        .map(String::as_str)
    {
        None => None,
        Some("client_credentials") => Some(false),
        Some("urn:ietf:params:oauth:grant-type:jwt-bearer") => Some(true),
        _ => return Err(Error::Config("unsupported OAuth grant type".into())),
    };
    if grant.is_some_and(|grant| match retriever {
        Retriever::Default => false,
        Retriever::JwtBearer => !grant,
        Retriever::File | Retriever::ClientCredentials => grant,
    }) {
        return Err(Error::Config(
            "conflicting OAuth retriever and grant type".into(),
        ));
    }
    Ok(grant.unwrap_or(retriever == Retriever::JwtBearer))
}

fn expiry(seconds: u64) -> std::result::Result<i64, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| failure())?;
    let expiry = now
        .as_millis()
        .checked_add(u128::from(seconds) * 1000)
        .ok_or_else(failure)?;
    let expiry = i64::try_from(expiry).map_err(|_| failure())?;
    if seconds == 0 || expiry > i64::MAX / 1000 {
        return Err(failure());
    }
    Ok(expiry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn jwt(payload: &str) -> String {
        format!("e30.{}.c2ln", URL_SAFE_NO_PAD.encode(payload))
    }

    fn valid() -> String {
        jwt(r#"{"sub":"synthetic-principal","exp":4102444800}"#)
    }

    #[test]
    fn jwt_metadata_is_bounded_checked_and_never_echoed_as_diagnostics() {
        let token = parse(Zeroizing::new(valid())).unwrap();
        assert_eq!(token.principal, "synthetic-principal");
        assert_eq!(token.expires_ms, 4_102_444_800_000);
        for value in [
            "PRIVATE-INVALID-TOKEN".into(),
            jwt(r#"{"sub":"PRIVATE","exp":0}"#),
            jwt(r#"{"sub":"PRIVATE","exp":9223372036854775807}"#),
            jwt(r#"{"sub":"PRIVATE","exp":1,"exp":4102444800}"#),
            jwt(r#"{"sub":"","exp":4102444800}"#),
            jwt(r#"{"sub":"a\u0000b","exp":4102444800}"#),
        ] {
            let error = parse(Zeroizing::new(value)).err().unwrap();
            assert_eq!(error, failure());
        }
        assert!(expiry(0).is_err());
        assert!(expiry(u64::MAX).is_err());
    }

    #[test]
    fn file_provider_reloads_rotations_and_observes_cancellation() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(file, "{}", valid()).unwrap();
        let provider = Provider {
            source: Source::File(file.path().to_owned()),
        };
        let request = OAuthTokenRequest::default();
        assert!(provider.fetch(&request).is_ok());
        file.as_file_mut().set_len(0).unwrap();
        assert!(provider.fetch(&request).is_err());
        request.cancel();
        assert!(provider.fetch(&request).is_err());
    }

    #[test]
    fn oauth_sources_require_explicit_protocol_and_never_silently_override() {
        let mut values = HashMap::from([
            ("security.protocol".into(), "SASL_SSL".into()),
            ("sasl.mechanism".into(), "OAUTHBEARER".into()),
            ("sasl.oauthbearer.token".into(), valid()),
        ]);
        assert!(configured(&values).unwrap().is_some());
        values.insert("sasl.oauthbearer.token.file".into(), "/some/file".into());
        assert!(configured(&values).is_err());
        values.remove("sasl.oauthbearer.token.file");
        values.insert("security.protocol".into(), "SSL".into());
        assert!(configured(&values).is_err());
    }

    #[test]
    fn unsupported_or_misplaced_settings_are_not_silently_ignored() {
        for key in [
            "sasl.oauthbearer.unknown",
            "sasl.oauthbearer.ssl.endpoint.identification.algorithm",
        ] {
            assert!(
                validate_keys(&HashMap::from([(key.into(), "PRIVATE-VALUE".into())]), true)
                    .is_err()
            );
        }
        assert!(
            validate_keys(
                &HashMap::from([(
                    "sasl.oauthbearer.client.secret".into(),
                    "PRIVATE-VALUE".into()
                )]),
                false
            )
            .is_err()
        );
    }

    #[test]
    fn file_url_decodes_local_utf8_paths_and_rejects_authorities_and_malformed_escapes() {
        for url in ["file:///tmp/a%20b", "FILE:/tmp/a%20b"] {
            assert_eq!(file_url(url).unwrap(), Some(PathBuf::from("/tmp/a b")));
        }
        for url in [
            "file://remote/tmp/token",
            "file:relative",
            "file:///tmp/%",
            "file:///tmp/%00",
            "file:///tmp/%ff",
            "file:///tmp/token?query",
        ] {
            assert!(file_url(url).is_err());
        }
        assert!(file_url("https://localhost/token").unwrap().is_none());
    }

    #[test]
    fn other_mechanisms_keep_existing_native_property_value_semantics() {
        let values = HashMap::from([
            ("security.protocol".into(), "SASL_PLAINTEXT".into()),
            ("sasl.mechanism".into(), "PLAIN".into()),
            (
                "sasl.oauthbearer.config".into(),
                "upstream-owned-setting".into(),
            ),
        ]);
        let native = super::super::build_client_config(&values).unwrap();
        assert_eq!(
            native.get("sasl.oauthbearer.config"),
            Some("upstream-owned-setting")
        );
    }

    #[test]
    fn finite_retriever_selection_rejects_conflicts_and_arbitrary_java_classes() {
        let mut values = HashMap::from([(
            "sasl.oauthbearer.jwt.retriever.class".into(),
            "org.apache.kafka.common.security.oauthbearer.JwtBearerJwtRetriever".into(),
        )]);
        assert!(jwt_bearer(&values).unwrap());
        values.insert(
            "sasl.oauthbearer.grant.type".into(),
            "client_credentials".into(),
        );
        assert!(jwt_bearer(&values).is_err());
        values.remove("sasl.oauthbearer.jwt.retriever.class");
        assert!(!jwt_bearer(&values).unwrap());
        values.insert(
            "sasl.oauthbearer.grant.type".into(),
            "urn:ietf:params:oauth:grant-type:jwt-bearer".into(),
        );
        assert!(jwt_bearer(&values).unwrap());
        values.insert(
            "sasl.oauthbearer.jwt.retriever.class".into(),
            "PRIVATE-UNSUPPORTED-CLASS".into(),
        );
        let error = jwt_bearer(&values).unwrap_err().to_string();
        assert!(!error.contains("PRIVATE-UNSUPPORTED-CLASS"));
    }
}
