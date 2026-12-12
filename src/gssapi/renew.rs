//! Opt-in renewal on worker-owned contexts; no old-generation context is used.
use super::{
    AcquireRequest, Budget, Error, MemoryCache, Result, check, copy_named_cache, ffi, krb,
};
use std::{
    ffi::{CStr, CString},
    ptr,
    sync::{MutexGuard, TryLockError, atomic::AtomicBool},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
struct Times {
    now: u32,
    end: u32,
    renew_till: u32,
    renewable: bool,
}
impl Times {
    const fn due(self) -> bool {
        self.end.saturating_sub(self.now) <= 30
    }
    const fn renewable_window(self) -> Result<()> {
        if !self.renewable {
            Err(Error::CacheNotRenewable)
        } else if self.renew_till <= self.now {
            Err(Error::RenewalWindowClosed)
        } else {
            Ok(())
        }
    }
    const fn valid(self) -> Result<()> {
        if self.end <= self.now {
            Err(Error::RenewedTicketExpired)
        } else {
            Ok(())
        }
    }
}

// Caller holds the SAME context's access guard. Both cache handles belong to
// this fresh worker context; returned data contains no owner or native handle.
fn times(context: ffi::Handle, cache: ffi::Handle, principal: &CStr) -> Result<Times> {
    let mut result = Times {
        now: 0,
        end: 0,
        renew_till: 0,
        renewable: false,
    };
    let mut renewable = 0;
    // SAFETY: same-instance bridge, borrowed live handles/terminated principal,
    // all output storage valid until this synchronous call returns.
    krb("cache_tgt_times", unsafe {
        ffi::kafka_cli_krb5_cache_tgt_times(
            context,
            cache,
            principal.as_ptr(),
            &raw mut result.now,
            &raw mut result.end,
            &raw mut result.renew_till,
            &raw mut renewable,
        )
    })?;
    result.renewable = renewable != 0;
    Ok(result)
}

impl MemoryCache {
    pub(super) fn context_guard(&self, budget: Option<&Budget>) -> Result<MutexGuard<'_, ()>> {
        let fallback_deadline = Instant::now()
            .checked_add(Duration::from_secs(8))
            .ok_or(Error::Deadline)?;
        let fallback_cancel = AtomicBool::new(false);
        let (deadline, cancel) = budget.map_or((fallback_deadline, &fallback_cancel), |b| {
            (b.deadline, b.cancel.as_ref())
        });
        loop {
            check(deadline, cancel)?;
            match self.access.try_lock() {
                Ok(guard) => return Ok(guard),
                Err(TryLockError::Poisoned(_)) => return Err(Error::WorkerStopped),
                Err(TryLockError::WouldBlock) => std::thread::sleep(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(5)),
                ),
            }
        }
    }

    pub(super) fn prepare_renewal(
        &mut self,
        source_name: &CStr,
        request: &AcquireRequest,
    ) -> Result<()> {
        request.check_budget()?;
        // A new generation/job owns this context exclusively. The temporary
        // source snapshot and fresh destination share it only on THIS worker;
        // they never share a context with the retained old generation.
        let guard = self.context_guard(request.budget.as_ref())?;
        let mut snapshot = ptr::null_mut();
        // SAFETY: guard serializes every direct context operation. Destination
        // remains fresh/uninitialized while the separate snapshot is prepared.
        krb("renew_snapshot_new", unsafe {
            ffi::krb5_cc_new_unique(
                self.context,
                c"MEMORY".as_ptr(),
                ptr::null(),
                &raw mut snapshot,
            )
        })?;
        // Raw snapshot is cleaned up below on EVERY result. No Rust owner that
        // may acquire this guard is constructed/dropped inside the guard scope.
        let result = (|| {
            copy_named_cache(self.context, snapshot, source_name)?;
            let before = times(self.context, snapshot, &request.principal)?;
            request.check_budget()?;
            if before.due() {
                before.renewable_window()?;
                // SAFETY: distinct, live, private MEMORY caches, one context
                // guard and fixed principal; request retains old generation.
                krb("renew_cache", unsafe {
                    ffi::kafka_cli_krb5_renew_cache(
                        self.context,
                        snapshot,
                        self.cache,
                        request.principal.as_ptr(),
                    )
                })?;
            } else {
                // Not due: preserve ordinary cache authentication, without a
                // KDC renewal or touching the original FILE/old generation.
                let residual =
                    unsafe { CStr::from_ptr(ffi::krb5_cc_get_name(self.context, snapshot)) };
                let mut bytes = b"MEMORY:".to_vec();
                bytes.extend_from_slice(residual.to_bytes());
                let name = CString::new(bytes).map_err(|_| Error::InvalidInput)?;
                copy_named_cache(self.context, self.cache, &name)?;
            }
            request.check_budget()?;
            times(self.context, self.cache, &request.principal)?.valid()
        })();
        // SAFETY: raw snapshot uniquely owned here; source generation remains
        // owned by the request. Direct destroy is serialized by the SAME guard.
        let cleanup = krb("renew_snapshot_destroy", unsafe {
            ffi::krb5_cc_destroy(self.context, snapshot)
        });
        drop(guard); // before caller can drop fresh cache or any old owner
        result.and(cleanup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, atomic::Ordering};
    #[test]
    fn cache_opt_in_validates_source_and_default_stays_off() {
        let request = AcquireRequest::new(
            "a@TEST",
            super::super::Source::Cache("FILE:/private".into()),
        )
        .unwrap();
        assert!(!request.cache_renewal);
        assert!(request.with_cache_renewal(true).unwrap().cache_renewal);
        for value in [false, true] {
            assert!(
                AcquireRequest::new("a@TEST", super::super::Source::Keytab("/private".into()))
                    .unwrap()
                    .with_cache_renewal(value)
                    .is_err()
            );
        }
    }
    #[test]
    fn policy_needs_real_renewable_window_and_valid_result() {
        let base = Times {
            now: 100,
            end: 120,
            renew_till: 200,
            renewable: true,
        };
        assert!(base.due());
        assert!(base.renewable_window().is_ok());
        assert!(base.valid().is_ok());
        assert!(!Times { end: 131, ..base }.due());
        assert_eq!(
            Times {
                renewable: false,
                ..base
            }
            .renewable_window(),
            Err(Error::CacheNotRenewable)
        );
        assert_eq!(
            Times {
                renew_till: 100,
                ..base
            }
            .renewable_window(),
            Err(Error::RenewalWindowClosed)
        );
        // Expired but still renewable is sent to MIT/KDC; never published as-is.
        assert!(Times { end: 99, ..base }.renewable_window().is_ok());
        assert_eq!(
            Times { end: 99, ..base }.valid(),
            Err(Error::RenewedTicketExpired)
        );
    }
    #[test]
    fn actual_bridge_null_inputs_reset_outputs_and_link() {
        let (mut now, mut end, mut until, mut renewable) = (99, 99, 99, 99);
        let code = unsafe {
            ffi::kafka_cli_krb5_cache_tgt_times(
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
                &raw mut now,
                &raw mut end,
                &raw mut until,
                &raw mut renewable,
            )
        };
        assert_ne!(code, 0);
        assert_eq!((now, end, until, renewable), (0, 0, 0, 0));
        assert_ne!(
            unsafe {
                ffi::kafka_cli_krb5_renew_cache(
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                )
            },
            0
        );
    }
    #[test]
    fn context_lock_wait_has_deadline_and_cancellation() {
        let cache = Arc::new(MemoryCache::new().unwrap());
        let held = cache.access.try_lock().unwrap();
        let other = Arc::clone(&cache);
        let worker = std::thread::spawn(move || {
            let budget = Budget {
                deadline: Instant::now() + Duration::from_millis(30),
                cancel: Arc::new(AtomicBool::new(false)),
            };
            assert!(matches!(
                other.context_guard(Some(&budget)),
                Err(Error::Deadline)
            ));
            budget.cancel.store(true, Ordering::Release);
            assert!(matches!(
                other.context_guard(Some(&budget)),
                Err(Error::Cancelled)
            ));
        });
        worker.join().unwrap();
        drop(held);
    }
}
