//! Real MIT blocking-call budget proof; the outer TCP gate controls progress.
use super::{ProbeError, credential_ffi};
use controller_gss_context_prototype::gssapi::{AcquireRequest, Acquirer, Error};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

fn await_file(path: &std::path::Path, deadline: Instant) -> Result<(), ProbeError> {
    while !path.is_file() {
        if Instant::now() >= deadline {
            return Err(ProbeError::Wire);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

pub fn execute(request: &AcquireRequest, principal: &str, action: &str) -> Result<(), ProbeError> {
    let control = PathBuf::from(std::env::args_os().nth(3).ok_or(ProbeError::Wire)?);
    let pool = Acquirer::new(1, 1)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let deadline = start + Duration::from_millis(1500);
    let pending = pool.submit(request.clone(), deadline, Arc::clone(&cancel))?;
    // The outer gate signals only after a complete real TCP KDC request arrived.
    await_file(&control.with_extension("entered"), deadline)?;
    let queued_cancel = Arc::new(AtomicBool::new(false));
    let queued = pool.submit(
        request.clone(),
        start + Duration::from_secs(8),
        Arc::clone(&queued_cancel),
    )?;
    if !matches!(
        pool.submit(request.clone(), deadline, Arc::clone(&cancel)),
        Err(Error::Busy)
    ) {
        return Err(ProbeError::Wire);
    }
    let waiting = Instant::now();
    let cancelling = action == "--slow-kdc-cancel";
    if cancelling {
        cancel.store(true, Ordering::Release);
    } else if action != "--slow-kdc-deadline" {
        return Err(ProbeError::Wire);
    }
    let result = pending.wait();
    let expected = if cancelling {
        Error::Cancelled
    } else {
        Error::Deadline
    };
    if !matches!(result, Err(error) if error == expected)
        || start.elapsed() > Duration::from_secs(3)
        || (cancelling && waiting.elapsed() > Duration::from_millis(500))
    {
        return Err(ProbeError::Wire);
    }
    queued_cancel.store(true, Ordering::Release);
    if !matches!(queued.wait(), Err(Error::Cancelled)) {
        return Err(ProbeError::Wire);
    }
    // Caller returned while C remains held at the gate; only now permit IO.
    println!(
        "GSS_SLOW_CALLER_RETURNED cancel={} elapsed_ms={}",
        cancelling,
        start.elapsed().as_millis()
    );
    std::fs::write(control.with_extension("release"), b"release").map_err(|_| ProbeError::Wire)?;
    await_file(
        &control.with_extension("forwarded"),
        start + Duration::from_secs(8),
    )?;
    // A fresh queued job must eventually execute on the SAME sole worker.
    let fresh_deadline = Instant::now() + Duration::from_secs(8);
    let fresh = loop {
        match pool.submit(
            request.clone(),
            fresh_deadline,
            Arc::new(AtomicBool::new(false)),
        ) {
            Ok(job) => break job.wait()?,
            Err(Error::Busy) if Instant::now() < fresh_deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(error.into()),
        }
    };
    credential_ffi::identity_lifetime(&fresh.lease(), principal)?;
    drop(fresh);
    drop(pool);
    // Linux fixture: prove owned worker has exited after all C operations finish.
    let exit_deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let workers = std::fs::read_dir("/proc/self/task")
            .map_err(|_| ProbeError::Wire)?
            .filter_map(Result::ok)
            .filter(|entry| {
                std::fs::read_to_string(entry.path().join("comm"))
                    .is_ok_and(|v| v.trim() == "gss-acquire")
            })
            .count();
        if workers == 0 {
            break;
        }
        if Instant::now() >= exit_deadline {
            return Err(ProbeError::Wire);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("GSS_SLOW_WORKER_RECOVERED_AND_EXITED");
    Ok(())
}
