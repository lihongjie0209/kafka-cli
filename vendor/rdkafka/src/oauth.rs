//! Configured OAuth providers shared by producers, consumers and admin clients.
//!
//! This additive API leaves ClientContext and public configuration getters
//! unchanged. Providers run on librdkafka's dedicated SASL callback queue.

use libc::{c_char, c_void};
use rdkafka_sys as sys;
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use zeroize::{Zeroize, Zeroizing};

/// A bearer credential returned by a configured provider.
/// Owned bearer/extension values are cleared on drop; caller-created copies
/// and values already copied into other libraries retain their own ownership.
#[derive(Clone)]
pub struct OAuthBearerToken {
    value: Zeroizing<String>,
    principal: String,
    expires_ms: i64,
    extensions: Vec<(String, String)>,
}

impl OAuthBearerToken {
    /// Construct a token with its principal and absolute Unix expiry in ms.
    pub fn new(value: impl Into<String>, principal: impl Into<String>, expires_ms: i64) -> Self {
        Self {
            value: Zeroizing::new(value.into()),
            principal: principal.into(),
            expires_ms,
            extensions: Vec::new(),
        }
    }

    /// Add a SASL extension. Names follow RFC7628's ALPHA-only key syntax.
    /// Metadata is validated before passing any pointers to the native API.
    pub fn with_extension(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.extensions.push((name.into(), value.into()));
        self
    }

    fn valid(&self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok());
        now.is_some_and(|now| self.expires_ms > now)
            && self.expires_ms <= i64::MAX / 1000
            && !self.value.is_empty()
            && self.value.len() <= 1024 * 1024
            && self
                .value
                .bytes()
                .all(|b| b.is_ascii_graphic() || b == b' ')
            && !self.principal.is_empty()
            && self.principal.len() <= 8192
            && !self.principal.as_bytes().contains(&0)
            && self.extensions.len() <= 64
            && self.extensions.iter().all(|(key, value)| {
                !key.is_empty()
                    && key.len() <= 256
                    && key != "auth"
                    && key.bytes().all(|b| b.is_ascii_alphabetic())
                    && value.len() <= 8192
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_graphic() || matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            })
    }
}

impl fmt::Debug for OAuthBearerToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthBearerToken")
            .field("value", &"[redacted]")
            .field("expires_ms", &self.expires_ms)
            .field("extension_count", &self.extensions.len())
            .finish_non_exhaustive()
    }
}

impl Drop for OAuthBearerToken {
    fn drop(&mut self) {
        for (_, value) in &mut self.extensions {
            value.zeroize();
        }
    }
}

/// Per-client cancellation shared with in-flight token requests.
#[derive(Clone, Debug, Default)]
pub struct OAuthTokenRequest(Arc<AtomicBool>);

impl OAuthTokenRequest {
    /// Whether client shutdown or the requesting task cancelled this request.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    /// Cancel a standalone request. Providers should check this while waiting.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    /// Share cancellation with a blocking HTTP transport or a standalone task.
    pub fn cancellation_flag(&self) -> Arc<AtomicBool> {
        self.0.clone()
    }
}

/// Supplies a fresh bearer credential. Implementations must enforce finite
/// network timeouts and can coalesce/cache requests per credential set.
/// Error strings are cleared and replaced by a generic native failure message.
/// External providers must avoid printing secrets or panicking with them:
/// catch_unwind cannot suppress a caller-installed/default panic hook.
pub trait OAuthTokenProvider: Send + Sync {
    /// Return a current token or an error. No token is installed on failure.
    fn token(&self, request: &OAuthTokenRequest) -> Result<OAuthBearerToken, String>;
}

impl<F> OAuthTokenProvider for F
where
    F: Fn(&OAuthTokenRequest) -> Result<OAuthBearerToken, String> + Send + Sync,
{
    fn token(&self, request: &OAuthTokenRequest) -> Result<OAuthBearerToken, String> {
        self(request)
    }
}

pub(crate) struct ProviderState {
    provider: Arc<dyn OAuthTokenProvider>,
    request: OAuthTokenRequest,
}

impl ProviderState {
    pub(crate) fn new(provider: impl OAuthTokenProvider + 'static) -> Arc<Self> {
        Arc::new(Self {
            provider: Arc::new(provider),
            request: OAuthTokenRequest::default(),
        })
    }

    pub(crate) fn fork(&self) -> Arc<Self> {
        Arc::new(Self {
            provider: self.provider.clone(),
            request: OAuthTokenRequest::default(),
        })
    }

    pub(crate) fn cancel(&self) {
        self.request.cancel();
    }
}

pub(crate) unsafe extern "C" fn clone_state(opaque: *mut c_void) -> *mut c_void {
    let state = unsafe { &*opaque.cast::<ProviderState>() };
    Arc::into_raw(state.fork()).cast_mut().cast()
}

pub(crate) unsafe extern "C" fn destroy_state(opaque: *mut c_void) {
    if opaque.is_null() {
        return;
    }
    // Do not unwind into C if an external provider's Drop panics. Such a
    // provider's panic-hook output is outside this API's redaction guarantee.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        drop(unsafe { Arc::from_raw(opaque.cast::<ProviderState>()) });
    }));
    if let Err(payload) = result {
        std::mem::forget(payload);
    }
}

pub(crate) unsafe fn recover(conf: *const sys::rd_kafka_conf_t) -> Option<Arc<ProviderState>> {
    let opaque = unsafe {
        sys::rd_kafka_conf_get_oauthbearer_token_refresh_cb_opaque(
            conf,
            Some(refresh_callback),
            Some(clone_state),
            Some(destroy_state),
        )
    };
    if opaque.is_null() {
        return None;
    }
    let state = opaque.cast::<ProviderState>();
    // The C getter verifies all three hook identities before we interpret the
    // pointer. This configuration already owns one live Arc reference.
    unsafe {
        Arc::increment_strong_count(state);
    }
    Some(unsafe { Arc::from_raw(state) })
}

fn c_buffer(value: &str) -> Zeroizing<Vec<u8>> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(value.len() + 1));
    bytes.extend_from_slice(value.as_bytes());
    bytes.push(0);
    bytes
}

unsafe fn failure(client: *mut sys::rd_kafka_t) {
    unsafe {
        sys::rd_kafka_oauthbearer_set_token_failure(client, c"OAuth token refresh failed".as_ptr());
    }
}

fn install(client: *mut sys::rd_kafka_t, token: &OAuthBearerToken) -> bool {
    if !token.valid() {
        return false;
    }
    let value = c_buffer(&token.value);
    let principal = c_buffer(&token.principal);
    let extensions: Vec<_> = token
        .extensions
        .iter()
        .flat_map(|(key, value)| [c_buffer(key), c_buffer(value)])
        .collect();
    let pointers: Vec<_> = extensions
        .iter()
        .map(|value| value.as_ptr().cast::<c_char>())
        .collect();
    let mut error = Zeroizing::new([0u8; 512]);
    // All native input pointers stay live for this synchronous copying call.
    // Validation excludes NUL and bounds the lifetime multiplication in C.
    let result = unsafe {
        sys::rd_kafka_oauthbearer_set_token(
            client,
            value.as_ptr().cast(),
            token.expires_ms,
            principal.as_ptr().cast(),
            pointers.as_ptr().cast_mut(),
            pointers.len(),
            error.as_mut_ptr().cast(),
            error.len(),
        )
    };
    result == sys::rd_kafka_resp_err_t::RD_KAFKA_RESP_ERR_NO_ERROR
}

pub(crate) unsafe extern "C" fn refresh_callback(
    client: *mut sys::rd_kafka_t,
    _config: *const c_char,
    opaque: *mut c_void,
) {
    if opaque.is_null() {
        unsafe {
            failure(client);
        }
        return;
    }
    // The owning Client holds this Arc until rd_kafka_destroy finishes joining
    // native callback workers. Configuration clones share the same provider.
    let state = unsafe { &*opaque.cast::<ProviderState>() };
    if state.request.is_cancelled() {
        return;
    }
    let installed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        match state.provider.token(&state.request) {
            Ok(token) => !state.request.is_cancelled() && install(client, &token),
            Err(error) => {
                let _error = Zeroizing::new(error);
                false
            }
        }
    }))
    .unwrap_or(false);
    if !installed && !state.request.is_cancelled() {
        unsafe {
            failure(client);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_token_debug_and_metadata_validation_do_not_expose_secrets() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let token = OAuthBearerToken::new(
            "PRIVATE-TOKEN",
            "principal",
            i64::try_from(now).unwrap() + 60000,
        )
        .with_extension("scope", "PRIVATE-EXTENSION");
        assert!(token.valid());
        let debug = format!("{token:?}");
        assert!(!debug.contains("PRIVATE-TOKEN"));
        assert!(!debug.contains("PRIVATE-EXTENSION"));
        assert!(!OAuthBearerToken::new("bad\0token", "p", i64::MAX).valid());
        assert!(!OAuthBearerToken::new("bad\x01token", "p", token.expires_ms).valid());
        assert!(
            !OAuthBearerToken::new("token", "p", token.expires_ms)
                .with_extension("auth", "value")
                .valid()
        );
    }
}
