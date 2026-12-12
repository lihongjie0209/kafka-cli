//! Owned RFC4752 context jobs on a fixed executor.
//!
//! The executor owns all C work, including deletion. An async timeout abandons
//! the result, not the C call. At most 64 live contexts and 16 queued jobs are
//! admitted. Cleanup has a separate channel bounded by those live-context
//! permits, so dropping a conversation never needs a replacement worker thread.
use super::{Error, Lease, Name, Result, Session, check, ffi, gss, no_layer_response};
use std::ffi::CString;
use std::fmt;
use std::ptr;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use zeroize::{Zeroize, Zeroizing};

const MAX_TOKEN: usize = 8 * 1024 * 1024;
type Job = Box<dyn FnOnce() + Send>;

struct Permit(Arc<AtomicUsize>);
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Shared by all clients of one factory, rather than newly made per connection.
pub struct Executor {
    jobs: mpsc::SyncSender<Job>,
    cleanup: mpsc::Sender<Box<OwnedContext>>,
    live: Arc<AtomicUsize>,
    max_contexts: usize,
}
impl Executor {
    pub fn new(workers: usize, queued: usize, max_contexts: usize) -> Result<Arc<Self>> {
        if !(1..=4).contains(&workers) || queued > 16 || !(1..=64).contains(&max_contexts) {
            return Err(Error::InvalidInput);
        }
        let (jobs, receiver) = mpsc::sync_channel::<Job>(queued);
        let (cleanup, retired) = mpsc::channel::<Box<OwnedContext>>();
        let receiver = Arc::new(Mutex::new(receiver));
        let retired = Arc::new(Mutex::new(retired));
        for _ in 0..workers {
            let receiver = Arc::clone(&receiver);
            let retired = Arc::clone(&retired);
            std::thread::Builder::new()
                .name("gss-context".into())
                .spawn(move || {
                    loop {
                        // Never hold channel locks during C work or context destruction.
                        let old = retired
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .try_recv();
                        if let Ok(old) = old {
                            drop(old);
                            continue;
                        }
                        let next = receiver
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .recv_timeout(Duration::from_millis(25));
                        match next {
                            Ok(job) => {
                                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => (),
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                let old = retired
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .try_recv();
                                match old {
                                    Ok(old) => drop(old),
                                    Err(_) => break,
                                }
                            }
                        }
                    }
                })
                .map_err(|_| Error::WorkerStopped)?;
        }
        Ok(Arc::new(Self {
            jobs,
            cleanup,
            live: Arc::new(AtomicUsize::new(0)),
            max_contexts,
        }))
    }
    fn permit(&self) -> Result<Permit> {
        self.live
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < self.max_contexts).then_some(count + 1)
            })
            .map_err(|_| Error::Busy)?;
        Ok(Permit(Arc::clone(&self.live)))
    }
    fn submit(&self, job: Job) -> Result<()> {
        self.jobs.try_send(job).map_err(|e| match e {
            mpsc::TrySendError::Full(_) => Error::Busy,
            mpsc::TrySendError::Disconnected(_) => Error::WorkerStopped,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Context,
    LayerOffer,
    AwaitBroker,
}

struct OwnedContext {
    raw: ffi::Handle,
    target: Name,
    lease: Lease,
    _permit: Permit,
    stage: Stage,
}
// SAFETY: thread-enabled MIT context is moved between workers, never accessed
// concurrently. Each job owns the entire object; no pointers escape a job.
unsafe impl Send for OwnedContext {}
impl Drop for OwnedContext {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            let mut minor = 0;
            // SAFETY: unique context, no in-flight operation; lease/target are
            // still live and are released only AFTER this destructor returns.
            unsafe {
                ffi::gss_delete_sec_context(&raw mut minor, &raw mut self.raw, ptr::null_mut());
            }
        }
    }
}

/// Delivers ownership back to workers even if an async receiver is dropped.
struct Owner {
    context: Option<Box<OwnedContext>>,
    cleanup: mpsc::Sender<Box<OwnedContext>>,
}
impl Drop for Owner {
    fn drop(&mut self) {
        if let Some(context) = self.context.take() {
            // A live Owner keeps a cleanup sender alive. Normal executor
            // workers cannot exit while that channel/jobs still have senders.
            // If every worker has catastrophically exited, safe local deletion
            // is preferable to leaking a credential/context indefinitely.
            let _ = self.cleanup.send(context);
        }
    }
}

struct Output(ffi::Buffer);
impl Output {
    const fn new() -> Self {
        Self(ffi::Buffer {
            length: 0,
            value: ptr::null_mut(),
        })
    }
    fn copy(&self) -> Result<Zeroizing<Vec<u8>>> {
        if self.0.length > MAX_TOKEN || (self.0.length > 0 && self.0.value.is_null()) {
            return Err(Error::InvalidInput);
        }
        if self.0.length == 0 {
            return Ok(Zeroizing::new(Vec::new()));
        }
        // SAFETY: MIT owns a readable buffer of the reported length until Drop.
        Ok(Zeroizing::new(
            unsafe { std::slice::from_raw_parts(self.0.value.cast::<u8>(), self.0.length) }
                .to_vec(),
        ))
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        if !self.0.value.is_null() {
            // SAFETY: MIT allocated this writable output buffer. The cap avoids
            // unbounded extra work; oversized buffers are freed without copying.
            if self.0.length <= MAX_TOKEN {
                unsafe { std::slice::from_raw_parts_mut(self.0.value.cast::<u8>(), self.0.length) }
                    .zeroize();
            }
            let mut minor = 0;
            unsafe {
                ffi::gss_release_buffer(&raw mut minor, &raw mut self.0);
            }
        }
    }
}

impl OwnedContext {
    fn new(lease: Lease, target: &CString, permit: Permit) -> Result<Self> {
        let mut bytes: [u8; 10] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 1, 2, 1, 4];
        let kind = ffi::Oid {
            length: 10,
            elements: bytes.as_mut_ptr().cast(),
        };
        let input = ffi::Buffer {
            length: target.as_bytes().len(),
            value: target.as_ptr().cast_mut().cast(),
        };
        let mut name = Name(ptr::null_mut());
        let mut minor = 0;
        // SAFETY: target/kind/input live through synchronous import. Name owns
        // partial output on failure; the context retains its credential Lease.
        let major = unsafe {
            ffi::gss_import_name(
                &raw mut minor,
                &raw const input,
                &raw const kind,
                &raw mut name.0,
            )
        };
        gss("import_service", major, minor)?;
        Ok(Self {
            raw: ptr::null_mut(),
            target: name,
            lease,
            _permit: permit,
            stage: Stage::Context,
        })
    }
    fn next(&mut self, challenge: &[u8]) -> Result<Step> {
        if challenge.len() > MAX_TOKEN {
            return Err(Error::InvalidInput);
        }
        match self.stage {
            Stage::Context => self.context_step(challenge),
            Stage::LayerOffer => self.layer_step(challenge),
            Stage::AwaitBroker => Err(Error::InvalidInput),
        }
    }
    fn context_step(&mut self, challenge: &[u8]) -> Result<Step> {
        let mut bytes: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 1, 2, 2];
        let mech = ffi::Oid {
            length: 9,
            elements: bytes.as_mut_ptr().cast(),
        };
        let input = ffi::Buffer {
            length: challenge.len(),
            value: challenge.as_ptr().cast_mut().cast(),
        };
        let mut output = Output::new();
        let mut minor = 0;
        let mut flags = 0;
        let mut actual = ptr::null_mut();
        // SAFETY: exclusive context ownership; input is owned by this job and
        // all owners stay live until C returns. Always request MUTUAL+INTEG.
        let major = unsafe {
            ffi::gss_init_sec_context(
                &raw mut minor,
                self.lease.as_raw(),
                &raw mut self.raw,
                self.target.0,
                &raw const mech,
                2 | 32,
                0,
                ptr::null_mut(),
                &raw const input,
                &raw mut actual,
                &raw mut output.0,
                &raw mut flags,
                ptr::null_mut(),
            )
        };
        if major != 0 && major != 1 {
            return Err(Error::Gss {
                operation: "init_context",
                major,
                minor,
            });
        }
        if major == 0 {
            if flags & (2 | 32) != 2 | 32 || actual.is_null() {
                return Err(Error::InvalidInput);
            }
            // SAFETY: actual mechanism is MIT-owned and valid for this context.
            let actual = unsafe { &*actual };
            if actual.length != 9 || actual.elements.is_null() {
                return Err(Error::InvalidInput);
            }
            let actual_bytes =
                unsafe { std::slice::from_raw_parts(actual.elements.cast::<u8>(), 9) };
            if actual_bytes != bytes {
                return Err(Error::InvalidInput);
            }
            self.stage = Stage::LayerOffer;
        }
        Ok(Step {
            token: output.copy()?,
            final_client_response: false,
        })
    }
    fn layer_step(&mut self, challenge: &[u8]) -> Result<Step> {
        let input = ffi::Buffer {
            length: challenge.len(),
            value: challenge.as_ptr().cast_mut().cast(),
        };
        let mut plain = Output::new();
        let mut minor = 0;
        let mut confidential = 0;
        let mut qop = 0;
        // SAFETY: live exclusive context; authenticated plaintext belongs to MIT.
        let major = unsafe {
            ffi::gss_unwrap(
                &raw mut minor,
                self.raw,
                &raw const input,
                &raw mut plain.0,
                &raw mut confidential,
                &raw mut qop,
            )
        };
        gss("unwrap_offer", major, minor)?; // exact COMPLETE, no supplementary bits
        if confidential != 0 || qop != 0 {
            return Err(Error::InvalidOffer);
        }
        let plaintext = plain.copy()?;
        let response = Zeroizing::new(kafka_no_layer_response(&plaintext)?);
        let input = ffi::Buffer {
            length: response.len(),
            value: response.as_ptr().cast_mut().cast(),
        };
        let mut output = Output::new();
        // SAFETY: no handwritten crypto: MIT wraps the RFC4752 selection using
        // default QOP and conf_req=false. Response buffer lives through this call.
        let major = unsafe {
            ffi::gss_wrap(
                &raw mut minor,
                self.raw,
                0,
                0,
                &raw const input,
                &raw mut confidential,
                &raw mut output.0,
            )
        };
        gss("wrap_selection", major, minor)?;
        if confidential != 0 {
            return Err(Error::InvalidOffer);
        }
        self.stage = Stage::AwaitBroker;
        Ok(Step {
            token: output.copy()?,
            final_client_response: true,
        })
    }
}

fn kafka_no_layer_response(offer: &[u8]) -> Result<Vec<u8>> {
    // OpenJDK GssKrb5Server.doHandshake1 advertises recvMaxBufSize even when
    // allQop is auth-only (1). The buffer is irrelevant when NO SASL security
    // layer is selected. Accept that established server behavior ONLY here;
    // keep strict RFC4752 codec validation for other callers. Exact length,
    // supported layer bits, authenticated GSS unwrap and protection checks stay.
    if offer.len() == 4 && offer[0] == 1 {
        no_layer_response(&[1, 0, 0, 0], "")
    } else {
        no_layer_response(offer, "")
    }
}

/// Sensitive output; Debug deliberately contains neither token nor handle.
pub struct Step {
    pub token: Zeroizing<Vec<u8>>,
    pub final_client_response: bool,
}
impl fmt::Debug for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GssapiStep([redacted])")
    }
}

/// One network connection. After any failed/cancelled step it cannot be reused.
pub struct Conversation {
    owner: Option<Owner>,
    executor: Arc<Executor>,
    deadline: Instant,
    cancel: Arc<AtomicBool>,
    awaiting_broker: bool,
    complete: bool,
}
impl Conversation {
    pub async fn start(
        executor: Arc<Executor>,
        session: Arc<Session>,
        service: String,
        hostname: String,
        deadline: Instant,
        cancel: Arc<AtomicBool>,
    ) -> Result<(Self, Step)> {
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
        let permit = executor.permit()?;
        let cleanup = executor.cleanup.clone();
        let worker_cancel = Arc::clone(&cancel);
        let (sender, receiver) = oneshot::channel();
        executor.submit(Box::new(move || {
            let result = (|| {
                check(deadline, &worker_cancel)?;
                let lease =
                    session.acquire(&service, &hostname, deadline, Arc::clone(&worker_cancel))?;
                check(deadline, &worker_cancel)?;
                let mut owner = Owner {
                    context: Some(Box::new(OwnedContext::new(lease, &target, permit)?)),
                    cleanup,
                };
                let step = owner
                    .context
                    .as_mut()
                    .ok_or(Error::WorkerStopped)?
                    .next(&[])?;
                check(deadline, &worker_cancel)?;
                Ok((owner, step))
            })();
            let _ = sender.send(result); // dropped receiver -> Owner cleanup on worker
        }))?;
        let (owner, step) = receive(receiver, deadline, &cancel).await?;
        Ok((
            Self {
                owner: Some(owner),
                executor,
                deadline,
                cancel,
                awaiting_broker: false,
                complete: false,
            },
            step,
        ))
    }
    pub async fn step(&mut self, challenge: Zeroizing<Vec<u8>>) -> Result<Step> {
        if let Err(error) = check(self.deadline, &self.cancel) {
            self.owner.take();
            return Err(error);
        }
        if self.awaiting_broker || self.complete || challenge.len() > MAX_TOKEN {
            self.owner.take();
            return Err(Error::InvalidInput);
        }
        let mut owner = self.owner.take().ok_or(Error::InvalidInput)?;
        let deadline = self.deadline;
        let cancel = Arc::clone(&self.cancel);
        let (sender, receiver) = oneshot::channel();
        self.executor.submit(Box::new(move || {
            let result = (|| {
                check(deadline, &cancel)?;
                let step = owner
                    .context
                    .as_mut()
                    .ok_or(Error::WorkerStopped)?
                    .next(&challenge)?;
                check(deadline, &cancel)?;
                Ok((owner, step))
            })();
            let _ = sender.send(result);
        }))?;
        let (owner, step) = receive(receiver, deadline, &self.cancel).await?;
        self.owner = Some(owner);
        self.awaiting_broker = step.final_client_response;
        Ok(step)
    }
    /// ONLY the Kafka transport may call this after validating final broker reply.
    pub fn confirm_broker_success(&mut self) -> Result<()> {
        check(self.deadline, &self.cancel)?;
        if !self.awaiting_broker || self.complete || self.owner.is_none() {
            return Err(Error::InvalidInput);
        }
        self.complete = true;
        Ok(())
    }
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.complete
    }
}

async fn receive<T>(
    mut receiver: oneshot::Receiver<Result<T>>,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<T> {
    loop {
        check(deadline, cancel)?;
        let interval = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(25));
        tokio::select! {
            value = &mut receiver => { check(deadline, cancel)?; return value.map_err(|_| Error::WorkerStopped)?; }
            () = tokio::time::sleep(interval) => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Credential, Credentials, Generation, MemoryCache};
    use super::*;
    #[test]
    fn jdk_auth_only_unused_server_buffer_does_not_enable_a_layer() {
        assert_eq!(
            kafka_no_layer_response(&[1, 1, 0, 0]).unwrap(),
            [1, 0, 0, 0]
        );
        assert_eq!(
            kafka_no_layer_response(&[1, 0xff, 0xff, 0xff]).unwrap(),
            [1, 0, 0, 0]
        );
        assert_eq!(
            kafka_no_layer_response(&[7, 1, 0, 0]).unwrap(),
            [1, 0, 0, 0]
        );
        assert_eq!(
            no_layer_response(&[1, 1, 0, 0], ""),
            Err(Error::InvalidOffer)
        );
        for invalid in [
            &[1, 1, 0][..],
            &[1, 1, 0, 0, 0],
            &[9, 1, 0, 0],
            &[0, 1, 0, 0],
        ] {
            assert_eq!(kafka_no_layer_response(invalid), Err(Error::InvalidOffer));
        }
        assert_eq!(
            kafka_no_layer_response(&[2, 1, 0, 0]),
            Err(Error::NoSupportedLayer)
        );
    }

    fn sentinel_owner(pool: &Executor) -> Owner {
        // Test-only null credential/context: verifies Rust lease/queue/state
        // ownership, NEVER represents authentication or usable GSS context.
        let credentials = Credentials(Arc::new(Generation {
            credential: Credential(ptr::null_mut()),
            _cache: MemoryCache::new().unwrap(),
            lifetime: Duration::from_secs(61),
            acquired_at: Instant::now(),
        }));
        Owner {
            context: Some(Box::new(OwnedContext {
                raw: ptr::null_mut(),
                target: Name(ptr::null_mut()),
                lease: credentials.lease(),
                _permit: pool.permit().unwrap(),
                stage: Stage::AwaitBroker,
            })),
            cleanup: pool.cleanup.clone(),
        }
    }

    async fn drained(pool: &Executor) {
        let limit = Instant::now() + Duration::from_secs(2);
        while pool.live.load(Ordering::Acquire) != 0 {
            assert!(
                Instant::now() < limit,
                "owned context permit was not released"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn cleanup_survives_full_job_queue_without_new_worker() {
        let pool = Executor::new(1, 1, 1).unwrap();
        let (release, wait) = mpsc::channel();
        let (started, ready) = mpsc::channel();
        pool.submit(Box::new(move || {
            started.send(()).unwrap();
            wait.recv().unwrap();
        }))
        .unwrap();
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        pool.submit(Box::new(|| {})).unwrap();
        assert_eq!(pool.submit(Box::new(|| {})), Err(Error::Busy));
        let owner = sentinel_owner(&pool);
        let before = Instant::now();
        drop(owner);
        assert!(before.elapsed() < Duration::from_millis(100));
        assert_eq!(pool.live.load(Ordering::Acquire), 1);
        release.send(()).unwrap();
        drained(&pool).await;
    }

    #[tokio::test]
    async fn final_client_response_is_not_broker_confirmation() {
        let pool = Executor::new(1, 1, 1).unwrap();
        let mut conversation = Conversation {
            owner: Some(sentinel_owner(&pool)),
            executor: Arc::clone(&pool),
            deadline: Instant::now() + Duration::from_secs(2),
            cancel: Arc::new(AtomicBool::new(false)),
            awaiting_broker: false,
            complete: false,
        };
        assert!(!conversation.is_complete());
        assert_eq!(
            conversation.confirm_broker_success(),
            Err(Error::InvalidInput)
        );
        conversation.awaiting_broker = true; // test-only final-token state
        assert!(!conversation.is_complete());
        conversation.confirm_broker_success().unwrap();
        assert!(conversation.is_complete());
        assert_eq!(
            conversation.confirm_broker_success(),
            Err(Error::InvalidInput)
        );
        assert!(matches!(
            conversation.step(Zeroizing::new(Vec::new())).await,
            Err(Error::InvalidInput)
        ));
        drop(conversation);
        drained(&pool).await;
    }

    #[tokio::test]
    async fn late_result_owner_is_deleted_after_receiver_expiry() {
        let pool = Executor::new(1, 1, 1).unwrap();
        let owner = sentinel_owner(&pool);
        let (release, wait) = mpsc::channel();
        let (started, ready) = mpsc::channel();
        let (sender, receiver) = oneshot::channel();
        pool.submit(Box::new(move || {
            started.send(()).unwrap();
            wait.recv().unwrap();
            let _ = sender.send(Ok(owner));
        }))
        .unwrap();
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(matches!(
            receive(
                receiver,
                Instant::now() + Duration::from_millis(50),
                &AtomicBool::new(false)
            )
            .await,
            Err(Error::Deadline)
        ));
        assert_eq!(pool.live.load(Ordering::Acquire), 1);
        release.send(()).unwrap();
        drained(&pool).await;
    }
    #[test]
    fn context_permits_bound_cleanup_and_debug_redacts_token() {
        let pool = Executor::new(1, 1, 1).unwrap();
        let permit = pool.permit().unwrap();
        assert!(matches!(pool.permit(), Err(Error::Busy)));
        drop(permit);
        assert!(pool.permit().is_ok());
        let step = Step {
            token: Zeroizing::new(b"private-context-token".to_vec()),
            final_client_response: true,
        };
        assert_eq!(format!("{step:?}"), "GssapiStep([redacted])");
    }
    #[tokio::test]
    async fn deadline_receiver_does_not_claim_to_cancel_blocked_job() {
        let pool = Executor::new(1, 1, 1).unwrap();
        let (release, wait) = mpsc::channel();
        let (began, ready) = mpsc::channel();
        let (sender, receiver) = oneshot::channel::<Result<()>>();
        pool.submit(Box::new(move || {
            began.send(()).unwrap();
            wait.recv().unwrap();
            let _ = sender.send(Ok(()));
        }))
        .unwrap();
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            receive(
                receiver,
                Instant::now() + Duration::from_millis(50),
                &cancel
            )
            .await,
            Err(Error::Deadline)
        );
        release.send(()).unwrap();
    }
}
