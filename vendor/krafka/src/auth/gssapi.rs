//! Additive native GSSAPI provider contract; transport wiring is separate.
//!
//! Implementations own their MIT contexts and credentials. No native handle or
//! token is exposed through Debug. C work must run on a bounded executor, never
//! synchronously on the network runtime. A caller deadline does not interrupt C.
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock, atomic::AtomicBool};
use std::time::Instant;
use zeroize::Zeroizing;

/// Future returned by a GSS provider or conversation.
pub type GssapiFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, GssapiError>> + Send + 'a>>;
/// A newly created conversation and its explicit first client token.
pub type GssapiStart = (Box<dyn GssapiConversation>, GssapiStep);

/// Safe error categories; never wrap arbitrary C/provider error text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GssapiError {
    Authentication,
    Protocol,
    Cancelled,
    Deadline,
    Capacity,
    Unavailable,
}
impl fmt::Display for GssapiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Authentication => "GSSAPI authentication failed",
            Self::Protocol => "GSSAPI protocol state rejected",
            Self::Cancelled => "GSSAPI operation cancelled",
            Self::Deadline => "GSSAPI deadline exceeded",
            Self::Capacity => "GSSAPI executor capacity exhausted",
            Self::Unavailable => "GSSAPI provider unavailable",
        })
    }
}
impl std::error::Error for GssapiError {}

/// Immutable connection target and ONE absolute handshake budget.
#[derive(Clone)]
pub struct GssapiRequest {
    hostname: String,
    service: String,
    deadline: Instant,
    cancellation: Arc<AtomicBool>,
}
impl GssapiRequest {
    pub fn new(
        hostname: String,
        service: String,
        deadline: Instant,
        cancellation: Arc<AtomicBool>,
    ) -> Result<Self, GssapiError> {
        if hostname.is_empty()
            || service.is_empty()
            || hostname.contains(['@', '\0'])
            || service.contains(['@', '\0'])
        {
            return Err(GssapiError::Protocol);
        }
        Ok(Self {
            hostname,
            service,
            deadline,
            cancellation,
        })
    }
    #[must_use]
    pub fn hostname(&self) -> &str {
        &self.hostname
    }
    #[must_use]
    pub fn service_name(&self) -> &str {
        &self.service
    }
    #[must_use]
    pub const fn deadline(&self) -> Instant {
        self.deadline
    }
    #[must_use]
    pub fn cancellation_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancellation)
    }
}
impl fmt::Debug for GssapiRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GssapiRequest([redacted])")
    }
}

/// Client output that must be sent in `SaslAuthenticate`.
pub struct GssapiStep {
    pub token: Zeroizing<Vec<u8>>,
    /// Transport MUST still read and validate the final broker response.
    pub final_client_response: bool,
}
impl fmt::Debug for GssapiStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GssapiStep([redacted])")
    }
}

/// Fast factory: create isolated lazy session per logical client, no KDC IO.
pub trait GssapiClientFactory: Send + Sync {
    fn create_client(&self) -> Result<Arc<dyn GssapiClientProvider>, GssapiError>;
}
/// Shared within ONE client's connections, never across factory clients.
pub trait GssapiClientProvider: Send + Sync {
    fn start(&self, request: GssapiRequest) -> GssapiFuture<'static, GssapiStart>;
}
/// One connection/context; no concurrent step calls on the same context.
pub trait GssapiConversation: Send {
    fn step(&mut self, challenge: Zeroizing<Vec<u8>>) -> GssapiFuture<'_, GssapiStep>;
    /// Call ONLY after a successful broker reply to `final_client_response`.
    fn confirm_broker_success(&mut self) -> Result<(), GssapiError>;
    /// False until `confirm_broker_success` succeeds; context completion is not SASL completion.
    fn is_complete(&self) -> bool;
}

/// Clonable configuration owner. Cloning shares ONLY the factory.
#[derive(Clone)]
pub struct GssapiFactoryHandle(Arc<dyn GssapiClientFactory>);
impl GssapiFactoryHandle {
    #[must_use]
    pub fn new(factory: Arc<dyn GssapiClientFactory>) -> Self {
        Self(factory)
    }
    /// Create a separate lazy state for each logical client/pool/config duplicate.
    /// This method does not call the provider factory or contact a KDC.
    #[must_use]
    pub fn new_client(&self) -> GssapiClientHandle {
        GssapiClientHandle(Arc::new(ClientState {
            factory: Arc::clone(&self.0),
            provider: OnceLock::new(),
        }))
    }
}
impl fmt::Debug for GssapiFactoryHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GssapiFactoryHandle([redacted])")
    }
}
struct ClientState {
    factory: Arc<dyn GssapiClientFactory>,
    provider: OnceLock<Result<Arc<dyn GssapiClientProvider>, GssapiError>>,
}
/// Cloning shares one client's lazy session among its connections.
#[derive(Clone)]
pub struct GssapiClientHandle(Arc<ClientState>);
impl GssapiClientHandle {
    #[must_use]
    pub fn start(&self, request: GssapiRequest) -> GssapiFuture<'static, GssapiStart> {
        // Factory creation is contractually fast/no C IO. Creation errors are
        // cached as safe categories rather than retried in an unbounded loop.
        match self
            .0
            .provider
            .get_or_init(|| self.0.factory.create_client())
        {
            Ok(provider) => provider.start(request),
            Err(error) => {
                let error = *error;
                Box::pin(async move { Err(error) })
            }
        }
    }
}
impl fmt::Debug for GssapiClientHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GssapiClientHandle([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn factory_is_lazy_and_clients_are_isolated_while_connections_share() {
        struct Factory(Arc<AtomicUsize>);
        impl GssapiClientFactory for Factory {
            fn create_client(&self) -> Result<Arc<dyn GssapiClientProvider>, GssapiError> {
                self.0.fetch_add(1, Ordering::AcqRel);
                Err(GssapiError::Unavailable)
            }
        }
        let count = Arc::new(AtomicUsize::new(0));
        let factory = GssapiFactoryHandle::new(Arc::new(Factory(Arc::clone(&count))));
        let client = factory.new_client();
        let connection = client.clone();
        let other = factory.clone().new_client();
        assert_eq!(count.load(Ordering::Acquire), 0);
        let request = || {
            GssapiRequest::new(
                "localhost".into(),
                "kafka".into(),
                Instant::now(),
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap()
        };
        assert!(matches!(
            client.start(request()).await,
            Err(GssapiError::Unavailable)
        ));
        assert!(matches!(
            connection.start(request()).await,
            Err(GssapiError::Unavailable)
        ));
        assert_eq!(count.load(Ordering::Acquire), 1);
        assert!(matches!(
            other.start(request()).await,
            Err(GssapiError::Unavailable)
        ));
        assert_eq!(count.load(Ordering::Acquire), 2);
    }
    #[test]
    fn request_and_step_debug_are_redacted() {
        let request = GssapiRequest::new(
            "secret-host".into(),
            "secret-service".into(),
            Instant::now(),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        let step = GssapiStep {
            token: Zeroizing::new(b"unique-sensitive-token".to_vec()),
            final_client_response: true,
        };
        assert_eq!(format!("{request:?}"), "GssapiRequest([redacted])");
        assert_eq!(format!("{step:?}"), "GssapiStep([redacted])");
        assert!(
            GssapiRequest::new(
                "host@realm".into(),
                "kafka".into(),
                Instant::now(),
                request.cancellation_flag()
            )
            .is_err()
        );
        assert_eq!(
            GssapiError::Authentication.to_string(),
            "GSSAPI authentication failed"
        );
    }
}
