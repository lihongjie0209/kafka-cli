//! Bounded native OAuth HTTP token retrieval without subprocesses or environment mutation.
//! Callers own token caching, JWT claims, refresh scheduling and SDK callbacks.

use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

#[path = "oauth_http_transport.rs"]
mod transport;

#[cfg(test)]
#[path = "oauth_http_tests.rs"]
mod tests;

/// Token-endpoint authentication; assertion strings must be refreshed by the caller.
#[derive(Default)]
pub enum AuthMethod {
    /// Kafka-compatible UTF-8 HTTP Basic credentials, without URL encoding.
    #[default]
    Basic,
    /// RFC6749 HTTP Basic credentials with individual form encoding first.
    BasicUrlEncoded,
    /// Client credentials in the request body.
    Post,
    /// Private-key JWT client authentication, with an already-created assertion.
    ClientAssertion(Zeroizing<String>),
    /// RFC7523 JWT bearer grant, with an already-created assertion.
    JwtBearer(Zeroizing<String>),
}

/// Owned input material. Explicit HTTP URLs select plaintext; HTTPS never downgrades.
/// Private buffers remain owned until every native easy handle has been cleaned up.
pub struct HttpConfig {
    /// HTTP(S) token endpoint without userinfo, fragments or control characters.
    pub endpoint: String,
    /// OAuth client identifier.
    pub client_id: String,
    /// OAuth client secret; not required by assertion grants.
    pub client_secret: Zeroizing<String>,
    /// Optional requested scope.
    pub scope: Option<String>,
    /// Client authentication or assertion grant selection.
    pub auth_method: AuthMethod,
    /// Total request budget, including native setup.
    pub timeout: Duration,
    /// Connection budget, capped inside the total budget.
    pub connect_timeout: Duration,
    /// Explicit issuer CA bundle; empty bundles are rejected.
    pub ca_pem: Option<Vec<u8>>,
    /// In-memory client certificate chain, paired with the key.
    pub client_certificate_pem: Option<Vec<u8>>,
    /// In-memory unencrypted client private key; passed with `CURL_BLOB_NOCOPY`.
    pub client_key_pem: Option<Zeroizing<Vec<u8>>>,
    /// Optional OpenSSL TLS1.2 cipher list; verification and minimum TLS stay enabled.
    pub cipher_list: Option<String>,
}

impl fmt::Debug for HttpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthHttpConfig")
            .field("timeout", &self.timeout)
            .field("explicit_ca", &self.ca_pem.is_some())
            .field("client_identity", &self.client_key_pem.is_some())
            .finish_non_exhaustive()
    }
}
impl Drop for HttpConfig {
    fn drop(&mut self) {
        self.endpoint.zeroize();
        self.client_id.zeroize();
        if let Some(scope) = &mut self.scope {
            scope.zeroize();
        }
    }
}

/// Validated bearer response. Unknown response fields, including refresh tokens, are cleared.
pub struct HttpToken {
    /// Access credential; never included in Debug output.
    pub access_token: Zeroizing<String>,
    /// Optional positive server expiry in seconds; callers must use checked clock arithmetic.
    pub expires_in: Option<u64>,
    /// Optional server-granted scope.
    pub scope: Option<String>,
}
impl fmt::Debug for HttpToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthHttpToken")
            .field("expires_in", &self.expires_in)
            .field("scope_present", &self.scope.is_some())
            .finish_non_exhaustive()
    }
}
impl Drop for HttpToken {
    fn drop(&mut self) {
        if let Some(scope) = &mut self.scope {
            scope.zeroize();
        }
    }
}

/// Sanitized transport failures contain no response body, URL or credential strings.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum HttpError {
    /// Static configuration diagnosis, without the invalid value.
    #[error("OAuth HTTP configuration: {0}")]
    Configuration(&'static str),
    /// Cancellation was requested by the owning SDK client/future.
    #[error("OAuth HTTP request cancelled")]
    Cancelled,
    /// The original total budget was exhausted.
    #[error("OAuth HTTP total deadline exhausted")]
    Timeout,
    /// A native transport failure; only its numeric code is exposed.
    #[error("OAuth HTTP transport failed (curl code {0})")]
    Transport(u32),
    /// A native multi failure; only its numeric code is exposed.
    #[error("OAuth HTTP scheduler failed (curl multi code {0})")]
    Multi(i32),
    /// Non-success status, including redirects that were not followed.
    #[error("OAuth token endpoint returned HTTP {0}")]
    Status(u32),
    /// Bounded response or header size was exceeded.
    #[error("OAuth HTTP {0} exceeds size limit")]
    Limit(&'static str),
    /// Invalid JSON, token type, expiry or access token.
    #[error("OAuth token endpoint returned an invalid bearer response")]
    InvalidResponse,
}
impl From<curl::Error> for HttpError {
    fn from(error: curl::Error) -> Self {
        if error.is_operation_timedout() {
            Self::Timeout
        } else {
            Self::Transport(error.code())
        }
    }
}
impl From<curl::MultiError> for HttpError {
    fn from(error: curl::MultiError) -> Self {
        Self::Multi(error.code())
    }
}

/// Reusable credential owner. Each fetch gets an independent easy/multi transfer.
#[derive(Debug)]
pub struct HttpClient {
    config: HttpConfig,
}
impl HttpClient {
    /// Validate bounded inputs before creating a client; does not contact the endpoint.
    pub fn new(config: HttpConfig) -> Result<Self, HttpError> {
        validate(&config)?;
        if !curl::Version::get().feature_async_dns() {
            return Err(HttpError::Configuration(
                "cancellable HTTP requires asynchronous DNS",
            ));
        }
        Ok(Self { config })
    }

    /// Fetch one bearer credential with a shared cancellation flag and no automatic retry.
    /// Multi polling is at most 25ms; callbacks check cancellation as well.
    pub fn fetch_token(&self, cancelled: Arc<AtomicBool>) -> Result<HttpToken, HttpError> {
        let started = Instant::now();
        let observer = Arc::clone(&cancelled);
        let bytes = transport::perform(&self.config, cancelled, started)?;
        let token = parse_response(&bytes)?;
        if observer.load(Ordering::Acquire) {
            return Err(HttpError::Cancelled);
        }
        if started.elapsed() >= self.config.timeout {
            return Err(HttpError::Timeout);
        }
        Ok(token)
    }
}

fn validate(config: &HttpConfig) -> Result<(), HttpError> {
    let invalid = HttpError::Configuration;
    let https = config
        .endpoint
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"));
    let http = config
        .endpoint
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"));
    if (!https && !http)
        || config.endpoint.len() > 16384
        || config
            .endpoint
            .bytes()
            .any(|b| b.is_ascii_control() || matches!(b, b'\\' | b'#' | b' '))
    {
        return Err(invalid("endpoint must be an explicit HTTP(S) URL"));
    }
    let authority = config
        .endpoint
        .split_once("://")
        .map_or("", |(_, tail)| tail)
        .split(['/', '?'])
        .next()
        .unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(invalid("endpoint userinfo is forbidden"));
    }
    if config.timeout.is_zero() || config.connect_timeout.is_zero() {
        return Err(invalid("timeouts must be positive"));
    }
    if config.client_id.len() > 8192
        || config.client_secret.len() > 1024 * 1024
        || config.client_id.contains('\0')
        || config.client_secret.contains('\0')
        || config
            .scope
            .as_ref()
            .is_some_and(|scope| scope.len() > 65536 || scope.contains('\0'))
    {
        return Err(invalid("credential or scope exceeds valid bounds"));
    }
    if matches!(
        config.auth_method,
        AuthMethod::Basic | AuthMethod::BasicUrlEncoded | AuthMethod::Post
    ) && (config.client_id.is_empty() || config.client_secret.is_empty())
    {
        return Err(invalid("client id and secret are required"));
    }
    if config.client_key_pem.is_some() != config.client_certificate_pem.is_some() {
        return Err(invalid("client certificate and key must be paired"));
    }
    for blob in [
        config.ca_pem.as_deref(),
        config.client_certificate_pem.as_deref(),
        config.client_key_pem.as_deref().map(Vec::as_slice),
    ]
    .into_iter()
    .flatten()
    {
        if blob.is_empty() || blob.len() > 16 * 1024 * 1024 {
            return Err(invalid("TLS material is empty or oversized"));
        }
    }
    if !https
        && (config.ca_pem.is_some()
            || config.client_certificate_pem.is_some()
            || config.cipher_list.is_some())
    {
        return Err(invalid("TLS settings cannot be silently ignored on HTTP"));
    }
    if let AuthMethod::ClientAssertion(value) | AuthMethod::JwtBearer(value) = &config.auth_method
        && (value.is_empty() || value.len() > 1024 * 1024 || value.contains('\0'))
    {
        return Err(invalid("assertion is empty or oversized"));
    }
    Ok(())
}

fn encoded(value: &str) -> Zeroizing<String> {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut out = Zeroizing::new(String::new());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._*".contains(&byte) {
            out.push(char::from(byte));
        } else if byte == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    out
}

fn form(config: &HttpConfig) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::from("grant_type="));
    let grant = if matches!(config.auth_method, AuthMethod::JwtBearer(_)) {
        "urn:ietf:params:oauth:grant-type:jwt-bearer"
    } else {
        "client_credentials"
    };
    out.push_str(&encoded(grant));
    let mut append = |key: &str, value: &str| {
        out.push('&');
        out.push_str(key);
        out.push('=');
        out.push_str(&encoded(value));
    };
    match &config.auth_method {
        AuthMethod::Post => {
            append("client_id", &config.client_id);
            append("client_secret", &config.client_secret);
        }
        AuthMethod::ClientAssertion(value) => {
            append(
                "client_assertion_type",
                "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
            );
            append("client_assertion", value);
            if !config.client_id.is_empty() {
                append("client_id", &config.client_id);
            }
        }
        AuthMethod::JwtBearer(value) => append("assertion", value),
        AuthMethod::Basic | AuthMethod::BasicUrlEncoded => {}
    }
    if let Some(scope) = &config.scope {
        append("scope", scope);
    }
    out
}

struct ResponseJson(Value);
impl Drop for ResponseJson {
    fn drop(&mut self) {
        wipe_json(&mut self.0);
    }
}
fn wipe_json(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(values) => values.iter_mut().for_each(wipe_json),
        Value::Object(values) => {
            for (mut key, mut value) in std::mem::take(values) {
                key.zeroize();
                wipe_json(&mut value);
            }
        }
        _ => {}
    }
}

fn parse_response(bytes: &[u8]) -> Result<HttpToken, HttpError> {
    let mut value =
        ResponseJson(serde_json::from_slice(bytes).map_err(|_| HttpError::InvalidResponse)?);
    if !value.0.is_object() {
        return Err(HttpError::InvalidResponse);
    }
    if let Some(kind) = value.0.get("token_type")
        && !kind
            .as_str()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("bearer"))
    {
        return Err(HttpError::InvalidResponse);
    }
    let expires_in = match value.0.get("expires_in") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_u64()
                .filter(|value| *value > 0)
                .ok_or(HttpError::InvalidResponse)?,
        ),
    };
    if value.0.get("scope").is_some_and(|value| {
        !value.is_null() && value.as_str().is_none_or(|value| value.len() > 65536)
    }) {
        return Err(HttpError::InvalidResponse);
    }
    let access_token = match value.0.get_mut("access_token") {
        Some(Value::String(token))
            if !token.is_empty()
                && token.len() <= 1024 * 1024
                && token.bytes().all(|byte| byte.is_ascii_graphic()) =>
        {
            Zeroizing::new(std::mem::take(token))
        }
        _ => return Err(HttpError::InvalidResponse),
    };
    let scope = if let Some(Value::String(scope)) = value.0.get_mut("scope") {
        Some(std::mem::take(scope))
    } else {
        None
    };
    Ok(HttpToken {
        access_token,
        expires_in,
        scope,
    })
}
