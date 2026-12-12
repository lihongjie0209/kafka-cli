//! Explicit native GSS credentials, without a process-global credential registry.
//!
//! Providers must use the same GSS library instance as the native SASL backend.
//! A lease keeps its credential generation alive until SASL disposal completes.

use std::{
    any::Any,
    ffi::c_void,
    fmt,
    ptr::NonNull,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

/// A credential handle pinned to its owning generation.
#[derive(Clone)]
pub struct GssapiCredentialLease {
    raw: NonNull<c_void>,
    _owner: Arc<dyn Any + Send + Sync>,
}

// SAFETY: construction requires a thread-safe native handle whose owner keeps
// it valid across concurrent SASL connections; this type never dereferences it.
unsafe impl Send for GssapiCredentialLease {}
// SAFETY: the same construction contract applies to shared leases.
unsafe impl Sync for GssapiCredentialLease {}

impl GssapiCredentialLease {
    /// Borrow a native credential from a retained owner.
    ///
    /// # Safety
    /// `raw` must be a valid initiator `gss_cred_id_t` from the exact GSS library
    /// linked to Cyrus. It must support concurrent use and remain valid until
    /// the last clone of `owner` is dropped. The owner must release it exactly
    /// once, after all native contexts using the credential have been disposed.
    pub unsafe fn from_owned<T: Any + Send + Sync>(
        raw: *mut c_void,
        owner: Arc<T>,
    ) -> Result<Self, &'static str> {
        let raw = NonNull::new(raw).ok_or("GSS credential handle is null")?;
        Ok(Self { raw, _owner: owner })
    }

    /// Borrow the credential handle, not the address of the handle.
    ///
    /// Native consumers must retain a lease until their context is disposed.
    pub fn as_raw(&self) -> *mut c_void {
        self.raw.as_ptr()
    }
}

impl fmt::Debug for GssapiCredentialLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GssapiCredentialLease([redacted])")
    }
}

/// Immutable inputs to a single native SASL connection's acquisition.
pub struct GssapiCredentialRequest<'a> {
    hostname: &'a str,
    service_name: &'a str,
    deadline: Instant,
    cancelled: Arc<AtomicBool>,
}

impl<'a> GssapiCredentialRequest<'a> {
    /// Construct a request with a single absolute acquisition deadline.
    pub fn new(
        hostname: &'a str,
        service_name: &'a str,
        deadline: Instant,
        cancelled: Arc<AtomicBool>,
    ) -> Self {
        Self {
            hostname,
            service_name,
            deadline,
            cancelled,
        }
    }

    /// Broker hostname used to construct the service principal.
    pub fn hostname(&self) -> &str {
        self.hostname
    }
    /// Explicit Kerberos service name.
    pub fn service_name(&self) -> &str {
        self.service_name
    }
    /// Absolute deadline, shared across acquisition attempts.
    pub fn deadline(&self) -> Instant {
        self.deadline
    }
    /// Per-client cancellation, never shared with independent native clients.
    pub fn cancellation_flag(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }
}

/// A per-client lazy credential session.
///
/// Blocking native GSS calls cannot generally be interrupted. Implementations
/// must bound queued work and retain its inputs through native completion even
/// when the waiting caller cancels or its deadline expires.
pub trait GssapiCredentialProvider: Send + Sync {
    /// Acquire a generation lease for one SASL connection.
    fn acquire(
        &self,
        request: GssapiCredentialRequest<'_>,
    ) -> Result<GssapiCredentialLease, String>;
}

/// Creates independent client sessions while sharing a bounded acquisition pool.
pub trait GssapiCredentialFactory: Send + Sync {
    /// Create a lightweight session without contacting the KDC.
    fn create_client(&self) -> Result<Arc<dyn GssapiCredentialProvider>, String>;
}

pub(crate) struct ProviderState {
    factory: Arc<dyn GssapiCredentialFactory>,
    session: std::sync::Mutex<Option<Arc<dyn GssapiCredentialProvider>>>,
    cancelled: Arc<AtomicBool>,
    max_wait: std::time::Duration,
}

impl ProviderState {
    pub(crate) fn new(
        factory: Arc<dyn GssapiCredentialFactory>,
        max_wait: std::time::Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            factory,
            session: std::sync::Mutex::new(None),
            cancelled: Arc::new(AtomicBool::new(false)),
            max_wait,
        })
    }
    pub(crate) fn fork(&self) -> Arc<Self> {
        Self::new(self.factory.clone(), self.max_wait)
    }
    pub(crate) fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
    }
    fn acquire(&self, hostname: &str, service: &str) -> Result<GssapiCredentialLease, ()> {
        use std::sync::atomic::Ordering;
        if self.max_wait.is_zero() || self.cancelled.load(Ordering::Acquire) {
            return Err(());
        }
        let deadline = Instant::now().checked_add(self.max_wait).ok_or(())?;
        // Factories only construct a lightweight session; KDC work belongs to
        // acquire() after this lock has been released.
        let session = {
            let mut slot = self.session.lock().map_err(|_| ())?;
            if slot.is_none() {
                *slot = Some(self.factory.create_client().map_err(clear_error)?);
            }
            slot.as_ref().cloned().ok_or(())?
        };
        let lease = session
            .acquire(GssapiCredentialRequest::new(
                hostname,
                service,
                deadline,
                self.cancelled.clone(),
            ))
            .map_err(clear_error)?;
        if self.cancelled.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Err(());
        }
        Ok(lease)
    }
}

fn clear_error(mut error: String) {
    use zeroize::Zeroize;
    error.zeroize();
}

pub(crate) unsafe extern "C" fn clone_state(opaque: *mut c_void) -> *mut c_void {
    let state = unsafe { &*opaque.cast::<ProviderState>() };
    Arc::into_raw(state.fork()).cast_mut().cast()
}

pub(crate) unsafe extern "C" fn destroy_state(opaque: *mut c_void) {
    if !opaque.is_null() {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drop(unsafe { Arc::from_raw(opaque.cast::<ProviderState>()) });
        }));
        if let Err(payload) = result {
            std::mem::forget(payload);
        }
    }
}

pub(crate) unsafe extern "C" fn release_lease(lease: *mut c_void) {
    if !lease.is_null() {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drop(unsafe { Box::from_raw(lease.cast::<GssapiCredentialLease>()) });
        }));
        if let Err(payload) = result {
            std::mem::forget(payload);
        }
    }
}

pub(crate) unsafe extern "C" fn acquire_callback(
    _rk: *mut rdkafka_sys::rd_kafka_t,
    hostname: *const libc::c_char,
    service: *const libc::c_char,
    opaque: *mut c_void,
    lease: *mut *mut c_void,
    _errstr: *mut libc::c_char,
    _errstr_size: usize,
) -> *mut c_void {
    if opaque.is_null() || lease.is_null() || hostname.is_null() || service.is_null() {
        return std::ptr::null_mut();
    }
    unsafe {
        *lease = std::ptr::null_mut();
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let hostname = unsafe { std::ffi::CStr::from_ptr(hostname) }
            .to_str()
            .map_err(|_| ())?;
        let service = unsafe { std::ffi::CStr::from_ptr(service) }
            .to_str()
            .map_err(|_| ())?;
        unsafe { &*opaque.cast::<ProviderState>() }.acquire(hostname, service)
    }));
    match result {
        Ok(Ok(value)) => {
            let raw = value.as_raw();
            unsafe {
                *lease = Box::into_raw(Box::new(value)).cast();
            }
            raw
        }
        Ok(Err(())) => std::ptr::null_mut(),
        Err(payload) => {
            std::mem::forget(payload);
            std::ptr::null_mut()
        }
    }
}

pub(crate) unsafe fn recover(
    conf: *const rdkafka_sys::rd_kafka_conf_t,
) -> Option<Arc<ProviderState>> {
    let opaque = unsafe {
        rdkafka_sys::rd_kafka_conf_get_gssapi_credential_provider_opaque(
            conf,
            Some(acquire_callback),
            Some(release_lease),
            Some(clone_state),
            Some(destroy_state),
        )
    };
    if opaque.is_null() {
        return None;
    }
    let ptr = opaque.cast::<ProviderState>();
    unsafe {
        Arc::increment_strong_count(ptr);
        Some(Arc::from_raw(ptr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_handle_is_rejected_without_retaining_owner() {
        let owner = Arc::new(());
        // SAFETY: null is rejected before a native handle can be used.
        let result =
            unsafe { GssapiCredentialLease::from_owned(std::ptr::null_mut(), owner.clone()) };
        assert!(result.is_err());
        assert_eq!(Arc::strong_count(&owner), 1);
    }

    #[test]
    fn request_preserves_absolute_deadline_and_cancellation_identity() {
        let cancel = Arc::new(AtomicBool::new(false));
        let deadline = Instant::now();
        let request = GssapiCredentialRequest::new("broker", "kafka", deadline, cancel.clone());
        assert_eq!(request.hostname(), "broker");
        assert_eq!(request.service_name(), "kafka");
        assert_eq!(request.deadline(), deadline);
        assert!(Arc::ptr_eq(&request.cancellation_flag(), &cancel));
    }
}
