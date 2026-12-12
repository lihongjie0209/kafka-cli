//! Native MIT credentials shared with Cyrus through generation leases.
//!
//! No environment mutation, external kinit, default credential selection, or
//! second GSS library instance. Static MIT linkage is supplied by the parent
//! build. Blocking MIT calls have NO generic interruption guarantee; deadlines
//! only bound caller waiting and discard late results. Workers remain occupied
//! until C returns, and retain every input/owner for that entire interval.
#![expect(
    unsafe_code,
    reason = "Audited same-instance MIT FFI ownership boundary; callers use safe generation leases"
)]
#[path = "gssapi/context.rs"]
pub mod context;
#[path = "gssapi/ffi.rs"]
mod ffi;
#[path = "gssapi/renew.rs"]
mod renew;

use std::ffi::{CStr, CString, c_void};
use std::fmt;
use std::ptr;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidInput,
    Gss {
        operation: &'static str,
        major: u32,
        minor: u32,
    },
    Kerberos {
        operation: &'static str,
        code: i32,
    },
    Busy,
    Cancelled,
    Deadline,
    WorkerStopped,
    InvalidOffer,
    NoSupportedLayer,
    CacheNotRenewable,
    RenewalWindowClosed,
    RenewedTicketExpired,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GSSAPI {self:?}")
    }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;

/// Cache inputs are copied into a unique owned MEMORY cache BEFORE GSS use.
/// No source cache is initialized, destroyed or used by a security context.
#[derive(Clone)]
pub enum Source {
    Keytab(String),
    Cache(String),
}
#[derive(Clone)]
pub struct AcquireRequest {
    principal: CString,
    source: Source,
    target: Option<CString>,
    reuse: Option<Credentials>,
    cache_renewal: bool,
    renew_from: Option<Credentials>,
    budget: Option<Budget>,
}
#[derive(Clone)]
struct Budget {
    deadline: Instant,
    cancel: Arc<AtomicBool>,
}
impl fmt::Debug for AcquireRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AcquireRequest([redacted])")
    }
}
impl AcquireRequest {
    pub fn new(principal: &str, source: Source) -> Result<Self> {
        if principal.is_empty() || !principal.contains('@') {
            return Err(Error::InvalidInput);
        }
        let value = match &source {
            Source::Keytab(v) | Source::Cache(v) => v,
        };
        if value.is_empty() || value.as_bytes().contains(&0) {
            return Err(Error::InvalidInput);
        }
        // Reject implicit default-cache lookup. Bare absolute paths are FILE.
        if matches!(&source, Source::Cache(v) if !v.starts_with("FILE:") && !v.starts_with("MEMORY:"))
        {
            return Err(Error::InvalidInput);
        }
        Ok(Self {
            principal: CString::new(principal).map_err(|_| Error::InvalidInput)?,
            source,
            target: None,
            reuse: None,
            cache_renewal: false,
            renew_from: None,
            budget: None,
        })
    }
    /// Explicit opt-in, valid ONLY for cache sources (even false is validated).
    pub fn with_cache_renewal(mut self, enabled: bool) -> Result<Self> {
        if !matches!(self.source, Source::Cache(_)) {
            return Err(Error::InvalidInput);
        }
        self.cache_renewal = enabled;
        Ok(self)
    }
    fn check_budget(&self) -> Result<()> {
        self.budget
            .as_ref()
            .map_or(Ok(()), |budget| check(budget.deadline, &budget.cancel))
    }
}

struct MemoryCache {
    context: ffi::Handle,
    cache: ffi::Handle,
    name: CString,
    access: Mutex<()>,
}
// SAFETY: each generation/job owns its private ordinary krb5_context. Direct
// context operations use access, or exclusive construction/Drop. GSS handles
// use their OWN MIT contexts; their thread safety does not justify context
// sharing. Renewal never calls APIs with the old generation's context pointer.
unsafe impl Send for MemoryCache {}
unsafe impl Sync for MemoryCache {}
impl MemoryCache {
    fn new() -> Result<Self> {
        let mut context = ptr::null_mut();
        // SAFETY: valid output pointer; MIT owns the returned opaque context.
        krb("init_context", unsafe {
            ffi::krb5_init_context(&raw mut context)
        })?;
        let mut cache = ptr::null_mut();
        // SAFETY: context valid, MEMORY and null hint have static lifetimes.
        let code = unsafe {
            ffi::krb5_cc_new_unique(context, c"MEMORY".as_ptr(), ptr::null(), &raw mut cache)
        };
        if code != 0 {
            // SAFETY: context was successfully initialized above.
            unsafe { ffi::krb5_free_context(context) };
            return Err(Error::Kerberos {
                operation: "new_unique",
                code,
            });
        }
        // SAFETY: name belongs to live cache and is NUL terminated per MIT ABI.
        let residual = unsafe { CStr::from_ptr(ffi::krb5_cc_get_name(context, cache)) };
        let mut name = b"MEMORY:".to_vec();
        name.extend_from_slice(residual.to_bytes());
        Ok(Self {
            context,
            cache,
            name: CString::new(name).map_err(|_| Error::InvalidInput)?,
            access: Mutex::new(()),
        })
    }
    fn copy_from(&self, name: &str, budget: Option<&Budget>) -> Result<()> {
        let name = CString::new(name).map_err(|_| Error::InvalidInput)?;
        let guard = self.context_guard(budget)?;
        let result = copy_named_cache(self.context, self.cache, &name);
        drop(guard);
        result
    }
}
// Caller holds this ordinary context's access guard; native handles remain
// borrowed until return. This never initializes/stores the source cache.
fn copy_named_cache(context: ffi::Handle, destination: ffi::Handle, name: &CStr) -> Result<()> {
    let mut source = ptr::null_mut();
    // SAFETY: context and output storage valid; source handle is closed below.
    krb("cc_resolve", unsafe {
        ffi::krb5_cc_resolve(context, name.as_ptr(), &raw mut source)
    })?;
    let mut principal = ptr::null_mut();
    // SAFETY: live source/cache/context; no source mutation calls are made.
    let result = unsafe {
        krb(
            "cc_principal",
            ffi::krb5_cc_get_principal(context, source, &raw mut principal),
        )
        .and_then(|()| {
            krb(
                "cc_initialize_owned",
                ffi::krb5_cc_initialize(context, destination, principal),
            )
        })
        .and_then(|()| {
            krb(
                "cc_copy_creds",
                ffi::krb5_cc_copy_creds(context, source, destination),
            )
        })
    };
    // SAFETY: MIT principal/handle are released exactly once on every path.
    unsafe {
        if !principal.is_null() {
            ffi::krb5_free_principal(context, principal);
        }
        ffi::krb5_cc_close(context, source);
    }
    result
}
impl Drop for MemoryCache {
    fn drop(&mut self) {
        // Exclusive &mut self and no shared Context Arc: there can be no live
        // context guard or direct API user. get_mut does not wait on a mutex.
        let _exclusive = self
            .access
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: this uniquely owns this cache and context. Generation drops
        // its credential BEFORE this field and no lease can outlive Generation.
        unsafe {
            ffi::krb5_cc_destroy(self.context, self.cache);
            ffi::krb5_free_context(self.context);
        }
    }
}
struct Credential(ffi::Handle);
// SAFETY: thread-enabled MIT credentials have internal locking. Rust never
// frees a credential while any connection lease remains outstanding.
unsafe impl Send for Credential {}
unsafe impl Sync for Credential {}
impl Drop for Credential {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let mut minor = 0;
            // SAFETY: uniquely owned GSS credential; Cyrus leases keep owner live.
            unsafe {
                ffi::gss_release_cred(&raw mut minor, &raw mut self.0);
            }
        }
    }
}
struct Name(ffi::Handle);
// SAFETY: MIT names may move between threads. They are owned by exactly one
// context/job and never mutated concurrently; only that owner releases them.
unsafe impl Send for Name {}
impl Drop for Name {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let mut minor = 0;
            // SAFETY: uniquely owned GSS name from import_name.
            unsafe {
                ffi::gss_release_name(&raw mut minor, &raw mut self.0);
            }
        }
    }
}
struct Generation {
    credential: Credential,
    cache: MemoryCache,
    lifetime: Duration,
    acquired_at: Instant,
}

/// Immutable generation. Reacquisition returns a NEW Credentials; old leases
/// retain their own tickets/cache. This is not a claim of renewable-TGT support.
#[derive(Clone)]
pub struct Credentials(Arc<Generation>);
#[derive(Clone)]
pub struct Lease(Arc<Generation>);
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credentials([redacted])")
    }
}
impl fmt::Debug for Lease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Lease([redacted])")
    }
}
impl Credentials {
    #[must_use]
    pub fn lease(&self) -> Lease {
        Lease(Arc::clone(&self.0))
    }
    /// Lifetime observed at acquisition, not an expiry check at call time.
    #[must_use]
    pub fn acquired_lifetime(&self) -> Duration {
        self.0.lifetime
    }
}
impl Lease {
    /// Borrowed raw `gss_cred_id_t`, NOT &`gss_cred_id_t`. Caller must retain this
    /// Lease until AFTER sasl_dispose/security-context deletion. Never release
    /// this raw handle or use a second GSS library against it.
    #[must_use]
    pub fn as_raw(&self) -> *mut c_void {
        self.0.credential.0
    }
}
const fn krb(operation: &'static str, code: i32) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::Kerberos { operation, code })
    }
}
const fn gss(operation: &'static str, major: u32, minor: u32) -> Result<()> {
    if major == 0 {
        Ok(())
    } else {
        Err(Error::Gss {
            operation,
            major,
            minor,
        })
    }
}

fn acquire(request: &AcquireRequest) -> Result<Credentials> {
    let credentials = match &request.reuse {
        Some(credentials) => credentials.clone(),
        None => acquire_generation(request)?,
    };
    if let Some(target) = &request.target {
        prewarm(&credentials, target)?;
    }
    Ok(credentials)
}

fn prepare_cache(request: &AcquireRequest) -> Result<MemoryCache> {
    request.check_budget()?;
    let mut cache = MemoryCache::new()?;
    if let Source::Cache(name) = &request.source {
        if request.cache_renewal {
            let source = request.renew_from.as_ref().map_or_else(
                || CString::new(name.as_str()).map_err(|_| Error::InvalidInput),
                |old| Ok(old.0.cache.name.clone()),
            )?;
            cache.prepare_renewal(&source, request)?;
        } else {
            cache.copy_from(name, request.budget.as_ref())?;
        }
    }
    Ok(cache)
}

fn acquire_generation(request: &AcquireRequest) -> Result<Credentials> {
    let cache = prepare_cache(request)?;
    request.check_budget()?;
    let mut principal_type: [u8; 10] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02, 0x01];
    let name_type = ffi::Oid {
        length: 10,
        elements: principal_type.as_mut_ptr().cast(),
    };
    let input = ffi::Buffer {
        length: request.principal.as_bytes().len(),
        value: request.principal.as_ptr().cast_mut().cast(),
    };
    let mut name = Name(ptr::null_mut());
    let mut minor = 0;
    // SAFETY: all buffers live through synchronous call; Name owns even a
    // partially initialized output on error. Explicit Kerberos principal type.
    let major = unsafe {
        ffi::gss_import_name(
            &raw mut minor,
            &raw const input,
            &raw const name_type,
            &raw mut name.0,
        )
    };
    gss("import_name", major, minor)?;
    let mut kerberos: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02];
    let mut oid = ffi::Oid {
        length: 9,
        elements: kerberos.as_mut_ptr().cast(),
    };
    let mechs = ffi::OidSet {
        count: 1,
        elements: &raw mut oid,
    };
    let keytab = match &request.source {
        Source::Keytab(path) => CString::new(path.as_str()).map_err(|_| Error::InvalidInput)?,
        // MIT otherwise resolves the default client keytab even with explicit
        // ccache. Pin an empty private MEMORY keytab to disable that fallback.
        // MEMORY keytab and cache namespaces are separate in MIT.
        Source::Cache(_) => cache.name.clone(),
    };
    let mut pairs = vec![ffi::Pair {
        key: c"ccache".as_ptr(),
        value: cache.name.as_ptr(),
    }];
    pairs.push(ffi::Pair {
        key: c"client_keytab".as_ptr(),
        value: keytab.as_ptr(),
    });
    let store = ffi::Store {
        count: 2,
        elements: pairs.as_mut_ptr(),
    };
    let mut credential = Credential(ptr::null_mut());
    let mut lifetime = 0;
    // SAFETY: all input storage retained until synchronous C returns. INITIATE=1,
    // only Kerberos mech, explicit principal and explicit owned cache.
    let major = unsafe {
        ffi::gss_acquire_cred_from(
            &raw mut minor,
            name.0,
            u32::MAX,
            &raw const mechs,
            1,
            &raw const store,
            &raw mut credential.0,
            ptr::null_mut(),
            &raw mut lifetime,
        )
    };
    gss("acquire_cred_from", major, minor)?;
    // Force validation of acquired credentials rather than advertising a lazy
    // no-name/default-cache handle. This may itself block inside MIT.
    let mut actual_name = Name(ptr::null_mut());
    // SAFETY: Name owns output storage; credential remains live.
    let major = unsafe {
        ffi::gss_inquire_cred(
            &raw mut minor,
            credential.0,
            &raw mut actual_name.0,
            &raw mut lifetime,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    gss("inquire_cred", major, minor)?;
    let mut equal = 0;
    // SAFETY: both imported/acquired names belong to this MIT instance.
    let major =
        unsafe { ffi::gss_compare_name(&raw mut minor, name.0, actual_name.0, &raw mut equal) };
    gss("compare_principal", major, minor)?;
    if equal == 0 {
        return Err(Error::InvalidInput);
    }
    if credential.0.is_null() || lifetime == 0 {
        return Err(Error::InvalidInput);
    }
    Ok(Credentials(Arc::new(Generation {
        credential,
        cache,
        lifetime: Duration::from_secs(u64::from(lifetime)),
        acquired_at: Instant::now(),
    })))
}

// Obtain/cache the service ticket in the bounded worker, before Cyrus starts on
// its IO thread. This only performs the first GSS context step; no server reply
// is fabricated and no authentication success is claimed. Cyrus still creates
// its own context and may perform KDC IO (expiry, referral, policy, or eviction).
fn prewarm(credentials: &Credentials, target: &CStr) -> Result<()> {
    let mut bytes: [u8; 10] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 1, 2, 1, 4];
    let kind = ffi::Oid {
        length: 10,
        elements: bytes.as_mut_ptr().cast(),
    };
    let input = ffi::Buffer {
        length: target.to_bytes().len(),
        value: target.as_ptr().cast_mut().cast(),
    };
    let mut name = Name(ptr::null_mut());
    let mut minor = 0;
    // SAFETY: explicit service@hostname and hostbased-service OID; inputs live.
    let major = unsafe {
        ffi::gss_import_name(
            &raw mut minor,
            &raw const input,
            &raw const kind,
            &raw mut name.0,
        )
    };
    gss("import_service", major, minor)?;
    let mut bytes: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 1, 2, 2];
    let mech = ffi::Oid {
        length: 9,
        elements: bytes.as_mut_ptr().cast(),
    };
    let mut context = ptr::null_mut();
    let mut output = ffi::Buffer {
        length: 0,
        value: ptr::null_mut(),
    };
    // SAFETY: same MIT instance and live immutable credential owner. MUTUAL=2
    // and INTEG=32. This synchronous call is NOT generally interruptible.
    let major = unsafe {
        ffi::gss_init_sec_context(
            &raw mut minor,
            credentials.0.credential.0,
            &raw mut context,
            name.0,
            &raw const mech,
            2 | 32,
            0,
            ptr::null_mut(),
            ptr::null(),
            ptr::null_mut(),
            &raw mut output,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    let status_minor = minor;
    // SAFETY: output/context are MIT outputs even on partial failure; deletion
    // precedes dropping credential/name and no wire token is logged or sent.
    unsafe {
        if !output.value.is_null() {
            ffi::gss_release_buffer(&raw mut minor, &raw mut output);
        }
        if !context.is_null() {
            ffi::gss_delete_sec_context(&raw mut minor, &raw mut context, ptr::null_mut());
        }
    }
    if major == 0 || major == 1 {
        Ok(())
    } else {
        gss("prewarm_service", major, status_minor)
    }
}

/// One lazy session per SDK `NativeClient` (also a new session on `conf_dup`).
/// The factory shares only its bounded worker pool, never a client cache.
pub struct Session {
    template: AcquireRequest,
    pool: Arc<Acquirer>,
    current: Mutex<Option<Credentials>>,
}
impl Session {
    #[must_use]
    pub const fn new(template: AcquireRequest, pool: Arc<Acquirer>) -> Self {
        Self {
            template,
            pool,
            current: Mutex::new(None),
        }
    }
    pub fn acquire(
        &self,
        service: &str,
        hostname: &str,
        deadline: Instant,
        cancel: Arc<AtomicBool>,
    ) -> Result<Lease> {
        check(deadline, &cancel)?;
        if service.is_empty()
            || hostname.is_empty()
            || service.contains('@')
            || hostname.contains('@')
        {
            return Err(Error::InvalidInput);
        }
        let target =
            CString::new(format!("{service}@{hostname}")).map_err(|_| Error::InvalidInput)?;
        let mut request = self.template.clone();
        request.target = Some(target);
        {
            let cached = self.current.lock().map_err(|_| Error::WorkerStopped)?;
            request.reuse = cached
                .as_ref()
                .filter(|c| {
                    c.0.lifetime.saturating_sub(c.0.acquired_at.elapsed()) > Duration::from_secs(30)
                })
                .cloned();
            if self.template.cache_renewal && request.reuse.is_none() {
                request.renew_from.clone_from(&cached);
            }
            drop(cached);
        }
        let credentials = self.pool.submit(request, deadline, cancel)?.wait()?;
        let lease = credentials.lease();
        let mut current = self.current.lock().map_err(|_| Error::WorkerStopped)?;
        let retired = if current
            .as_ref()
            .is_none_or(|old| old.0.acquired_at <= credentials.0.acquired_at)
        {
            current.replace(credentials)
        } else {
            Some(credentials)
        };
        drop(current);
        // No third-party destructor runs under the session mutex.
        drop(retired);
        Ok(lease)
    }
}

struct Job {
    request: AcquireRequest,
    deadline: Instant,
    cancel: Arc<AtomicBool>,
    result: mpsc::SyncSender<Result<Credentials>>,
}
/// Fixed worker and queue bounds.
///
/// Dropping a pool does NOT wait for an
/// uninterruptible C call. Detached workers own their inputs and drain/exit when
/// C returns; a full pool rejects work instead of spawning replacement threads.
pub struct Acquirer {
    sender: mpsc::SyncSender<Job>,
}
pub struct Pending {
    result: mpsc::Receiver<Result<Credentials>>,
    deadline: Instant,
    cancel: Arc<AtomicBool>,
}
impl Acquirer {
    pub fn new(workers: usize, queued: usize) -> Result<Self> {
        Self::with_backend(workers, queued, acquire)
    }
    fn with_backend<F>(workers: usize, queued: usize, backend: F) -> Result<Self>
    where
        F: Fn(&AcquireRequest) -> Result<Credentials> + Send + Sync + 'static,
    {
        if workers == 0 || workers > 4 || queued > 16 {
            return Err(Error::InvalidInput);
        }
        let (sender, receiver) = mpsc::sync_channel::<Job>(queued);
        let receiver = Arc::new(Mutex::new(receiver));
        let backend = Arc::new(backend);
        for _ in 0..workers {
            let receiver = Arc::clone(&receiver);
            let backend = Arc::clone(&backend);
            std::thread::Builder::new()
                .name("gss-acquire".into())
                .spawn(move || {
                    loop {
                        let job = match receiver.lock() {
                            Ok(receiver) => receiver.recv(),
                            Err(_) => return,
                        };
                        let Ok(job) = job else { return };
                        let result =
                            check(job.deadline, &job.cancel).and_then(|()| backend(&job.request));
                        let result = check(job.deadline, &job.cancel).and(result);
                        // A dropped caller/late result releases credentials here.
                        let _ = job.result.send(result);
                    }
                })
                .map_err(|_| Error::WorkerStopped)?;
        }
        Ok(Self { sender })
    }
    pub fn submit(
        &self,
        mut request: AcquireRequest,
        deadline: Instant,
        cancel: Arc<AtomicBool>,
    ) -> Result<Pending> {
        check(deadline, &cancel)?;
        request.budget = Some(Budget {
            deadline,
            cancel: Arc::clone(&cancel),
        });
        let (sender, result) = mpsc::sync_channel(1);
        let job = Job {
            request,
            deadline,
            cancel: Arc::clone(&cancel),
            result: sender,
        };
        self.sender.try_send(job).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => Error::Busy,
            mpsc::TrySendError::Disconnected(_) => Error::WorkerStopped,
        })?;
        Ok(Pending {
            result,
            deadline,
            cancel,
        })
    }
}
impl Pending {
    pub fn wait(self) -> Result<Credentials> {
        loop {
            check(self.deadline, &self.cancel)?;
            let interval = self
                .deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(25));
            match self.result.recv_timeout(interval) {
                Ok(result) => {
                    check(self.deadline, &self.cancel)?;
                    return result;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::WorkerStopped),
            }
        }
    }
}
fn check(deadline: Instant, cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else if Instant::now() >= deadline {
        Err(Error::Deadline)
    } else {
        Ok(())
    }
}

/// Decode authenticated RFC4752 plaintext after `GSS_Unwrap`.
///
/// Requires exact `GSS_S_COMPLETE`. Kafka uses no SASL security layer; integrity/privacy-only
/// offers are rejected. GSS wrapping/integrity is always delegated to MIT.
pub fn no_layer_response(offer: &[u8], authorization_id: &str) -> Result<Vec<u8>> {
    if offer.len() != 4 || offer[0] == 0 || offer[0] & !7 != 0 {
        return Err(Error::InvalidOffer);
    }
    if offer[0] == 1 && offer[1..] != [0, 0, 0] {
        return Err(Error::InvalidOffer);
    }
    if offer[0] & 1 == 0 {
        return Err(Error::NoSupportedLayer);
    }
    if authorization_id.as_bytes().contains(&0) || authorization_id.len() > 16 * 1024 {
        return Err(Error::InvalidInput);
    }
    let mut response = vec![1, 0, 0, 0];
    response.extend_from_slice(authorization_id.as_bytes());
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mit_abi_layouts_match_c_header_probe() {
        use std::mem::{offset_of, size_of};
        let layouts = format!(
            "buffer={}/{} oid={}/{} oidset={}/{} pair={}/{} store={}/{}",
            size_of::<ffi::Buffer>(),
            offset_of!(ffi::Buffer, value),
            size_of::<ffi::Oid>(),
            offset_of!(ffi::Oid, elements),
            size_of::<ffi::OidSet>(),
            offset_of!(ffi::OidSet, elements),
            size_of::<ffi::Pair>(),
            offset_of!(ffi::Pair, value),
            size_of::<ffi::Store>(),
            offset_of!(ffi::Store, elements)
        );
        println!("{layouts}");
        // An external C probe can be supplied by the standalone test command.
        if let Some(expected) = option_env!("KAFKA_GSS_ABI_LAYOUT") {
            assert_eq!(layouts, expected);
        }
    }
    #[test]
    fn rfc4752_exact_frames_and_no_layer_buffer() {
        assert_eq!(no_layer_response(&[1, 0, 0, 0], "").unwrap(), [1, 0, 0, 0]);
        assert_eq!(
            no_layer_response(&[7, 0xff, 0xff, 0xff], "用户").unwrap(),
            [vec![1, 0, 0, 0], "用户".as_bytes().to_vec()].concat()
        );
        for length in 0..4 {
            assert_eq!(
                no_layer_response(&[1, 0, 0, 0][..length], ""),
                Err(Error::InvalidOffer)
            );
        }
        for offer in [
            &[1, 0, 0, 0, 0][..],
            &[1, 0, 0, 1],
            &[0, 0, 0, 0],
            &[8, 0, 0, 0],
        ] {
            assert_eq!(no_layer_response(offer, ""), Err(Error::InvalidOffer));
        }
        for mask in [2, 4, 6] {
            assert_eq!(
                no_layer_response(&[mask, 0, 1, 0], ""),
                Err(Error::NoSupportedLayer)
            );
        }
        assert_eq!(
            no_layer_response(&[1, 0, 0, 0], "a\0b"),
            Err(Error::InvalidInput)
        );
    }
    #[test]
    fn explicit_inputs_and_redacted_errors() {
        let secret = "unique-sensitive-principal@REALM";
        let request =
            AcquireRequest::new(secret, Source::Keytab("/private/keytab".into())).unwrap();
        assert!(!format!("{request:?}").contains(secret));
        for source in ["", "default", "/tmp/cache", "FILE:a\0b"] {
            assert!(AcquireRequest::new(secret, Source::Cache(source.into())).is_err());
        }
        assert!(AcquireRequest::new("", Source::Keytab("x".into())).is_err());
        assert!(AcquireRequest::new("x@Y\0", Source::Keytab("x".into())).is_err());
    }
    #[test]
    fn cancellation_and_expiry_are_distinct() {
        let cancel = AtomicBool::new(false);
        assert_eq!(check(Instant::now(), &cancel), Err(Error::Deadline));
        cancel.store(true, Ordering::Release);
        assert_eq!(
            check(Instant::now() + Duration::from_secs(1), &cancel),
            Err(Error::Cancelled)
        );
    }

    #[test]
    fn real_mit_memory_cache_is_unique_and_drop_destroys_only_owned_cache() {
        let first = MemoryCache::new().unwrap();
        let second = MemoryCache::new().unwrap();
        assert_ne!(first.name, second.name);
        assert!(first.name.to_bytes().starts_with(b"MEMORY:"));
        let name = first.name.clone();
        drop(first);
        // Resolving destroyed MEMORY names creates an empty cache; querying its
        // principal fails. The other owned cache is still usable and distinct.
        let mut reopened = ptr::null_mut();
        unsafe {
            assert_eq!(
                ffi::krb5_cc_resolve(second.context, name.as_ptr(), &raw mut reopened),
                0
            );
            let mut principal = ptr::null_mut();
            assert_ne!(
                ffi::krb5_cc_get_principal(second.context, reopened, &raw mut principal),
                0
            );
            assert!(principal.is_null());
            assert_eq!(ffi::krb5_cc_destroy(second.context, reopened), 0);
        }
    }

    #[test]
    fn real_mit_empty_cache_and_keytab_fail_without_default_identity() {
        let source = MemoryCache::new().unwrap();
        let mut principal = ptr::null_mut();
        // Only a principal is stored: no password, key, TGT or network service.
        unsafe {
            assert_eq!(
                ffi::krb5_parse_name(
                    source.context,
                    c"alice@INVALID".as_ptr(),
                    &raw mut principal
                ),
                0
            );
            assert_eq!(
                ffi::krb5_cc_initialize(source.context, source.cache, principal),
                0
            );
            ffi::krb5_free_principal(source.context, principal);
        }
        for input in [
            Source::Cache(source.name.to_str().unwrap().into()),
            Source::Keytab(source.name.to_str().unwrap().into()),
        ] {
            let request = AcquireRequest::new("alice@INVALID", input).unwrap();
            let error = acquire(&request).unwrap_err();
            assert!(matches!(
                error,
                Error::Gss {
                    operation: "acquire_cred_from",
                    ..
                }
            ));
        }
        // Import/compare are exercised on valid principal names without any KDC.
        let mut oid_bytes: [u8; 10] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 1, 2, 2, 1];
        let kind = ffi::Oid {
            length: 10,
            elements: oid_bytes.as_mut_ptr().cast(),
        };
        let input = ffi::Buffer {
            length: 13,
            value: c"alice@INVALID".as_ptr().cast_mut().cast(),
        };
        let mut first = Name(ptr::null_mut());
        let mut second = Name(ptr::null_mut());
        let mut minor = 0;
        let mut equal = 0;
        unsafe {
            assert_eq!(
                ffi::gss_import_name(
                    &raw mut minor,
                    &raw const input,
                    &raw const kind,
                    &raw mut first.0
                ),
                0
            );
            assert_eq!(
                ffi::gss_import_name(
                    &raw mut minor,
                    &raw const input,
                    &raw const kind,
                    &raw mut second.0
                ),
                0
            );
            assert_eq!(
                ffi::gss_compare_name(&raw mut minor, first.0, second.0, &raw mut equal),
                0
            );
        }
        assert_eq!(equal, 1);
    }

    #[test]
    fn real_mit_missing_file_source_fails_without_creation_or_secret_diagnostic() {
        let path = std::env::temp_dir().join(format!(
            "gss-missing-{}-{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        assert!(!path.exists());
        let source = format!("FILE:{}", path.display());
        let request = AcquireRequest::new(
            "private-test-principal@INVALID",
            Source::Cache(source.clone()),
        )
        .unwrap();
        let error = acquire(&request).unwrap_err();
        assert!(matches!(
            error,
            Error::Kerberos {
                operation: "cc_principal",
                ..
            }
        ));
        assert!(!format!("{error:?}").contains(&source));
        assert!(!path.exists());
    }

    #[test]
    fn lease_freezes_generation_until_last_owner_is_dropped() {
        // No authentication is claimed: null credential is a test-only sentinel.
        // The REAL owned MIT cache still exercises destruction/lifetime order.
        let credentials = Credentials(Arc::new(Generation {
            credential: Credential(ptr::null_mut()),
            cache: MemoryCache::new().unwrap(),
            lifetime: Duration::from_secs(61),
            acquired_at: Instant::now(),
        }));
        let weak = Arc::downgrade(&credentials.0);
        let lease = credentials.lease();
        let connection_owner = lease.clone();
        drop(credentials);
        drop(lease);
        assert!(weak.upgrade().is_some());
        assert!(connection_owner.as_raw().is_null());
        drop(connection_owner);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn bounded_queue_retains_running_input_after_caller_deadline() {
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let release_rx = Mutex::new(release_rx);
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        let pool = Acquirer::with_backend(1, 1, move |request| {
            started_tx.send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
            // The job still owns its input after the caller timed out.
            assert_eq!(request.principal.as_bytes(), b"alice@TEST");
            done_tx.send(()).unwrap();
            Err(Error::InvalidInput)
        })
        .unwrap();
        let input = || AcquireRequest::new("alice@TEST", Source::Keytab("/test".into())).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let deadline = Instant::now() + Duration::from_millis(100);
        let first = pool.submit(input(), deadline, Arc::clone(&cancel)).unwrap();
        started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        let queued_cancel = Arc::new(AtomicBool::new(false));
        let queued = pool
            .submit(
                input(),
                Instant::now() + Duration::from_secs(2),
                Arc::clone(&queued_cancel),
            )
            .unwrap();
        assert!(matches!(
            pool.submit(
                input(),
                Instant::now() + Duration::from_secs(2),
                Arc::clone(&cancel)
            ),
            Err(Error::Busy)
        ));
        assert!(matches!(first.wait(), Err(Error::Deadline)));
        queued_cancel.store(true, Ordering::Release);
        assert!(matches!(queued.wait(), Err(Error::Cancelled)));
        let before = Instant::now();
        drop(pool); // Explicitly does not join a blocked third-party call.
        assert!(before.elapsed() < Duration::from_millis(100));
        release_tx.send(()).unwrap();
        done_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        // Cancelled queued job must never enter backend.
        assert!(started_rx.recv_timeout(Duration::from_secs(1)).is_err());
    }
}
