//! Actual renewal generation/old-owner proof; metadata only, no token logging.
use super::{ProbeError, credential_ffi, lifecycle::Client};
use controller_gss_context_prototype::gssapi::Lease;
use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

pub fn generation(client: Client, old: &Lease) -> Result<(), ProbeError> {
    let prefix = PathBuf::from(std::env::args_os().nth(3).ok_or(ProbeError::Wire)?);
    let before_path = prefix.with_extension("before.ccache");
    let after_path = prefix.with_extension("after.ccache");
    credential_ffi::export_file(old, &before_path)?;
    let before = credential_ffi::read_file_times(&before_path, &client.principal)?;
    println!(
        "GSS_RENEW_STAGE before now={} end={}",
        before.now, before.end
    );
    if before.renewable != 1 || before.end <= before.now || before.end - before.now > 30 {
        return Err(ProbeError::Wire);
    }
    // MIT ticket times have one-second precision: wait for the actual clock
    // predicate, not a guessed delay, so a same-second rc0 cannot fake extension.
    loop {
        if Instant::now() >= client.deadline {
            return Err(ProbeError::Wire);
        }
        let observed = credential_ffi::read_file_times(&before_path, &client.principal)?;
        if observed.now > before.now {
            println!(
                "GSS_RENEW_STAGE tick now={} end={}",
                observed.now, observed.end
            );
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let source = client.source_file.ok_or(ProbeError::Wire)?;
    let held = source.with_extension("temporarily-unavailable");
    if held.exists() {
        return Err(ProbeError::Wire);
    }
    // Only this dedicated fixture input is renamed. Restore on every Result;
    // product must use its current owned generation while the source is absent.
    std::fs::rename(&source, &held).map_err(|_| ProbeError::Wire)?;
    println!("GSS_RENEW_STAGE source_absent");
    let result = (|| {
        let fresh = client.session.acquire(
            &client.service,
            "localhost",
            client.deadline,
            Arc::new(AtomicBool::new(false)),
        )?;
        if fresh.as_raw() == old.as_raw() {
            return Err(ProbeError::Wire);
        }
        println!("GSS_RENEW_STAGE fresh_distinct");
        credential_ffi::identity_lifetime(old, &client.principal)?;
        credential_ffi::identity_lifetime(&fresh, &client.principal)?;
        println!("GSS_RENEW_STAGE both_identities_valid");
        credential_ffi::export_file(&fresh, &after_path)?;
        let after = credential_ffi::read_file_times(&after_path, &client.principal)?;
        println!(
            "GSS_RENEW_STAGE after before_now={} before_end={} after_now={} after_end={}",
            before.now, before.end, after.now, after.end
        );
        if after.end <= before.end || after.end <= after.now || after.renew_till > before.renew_till
        {
            return Err(ProbeError::Wire);
        }
        drop(client.session);
        credential_ffi::identity_lifetime(old, &client.principal)?;
        println!("GSS_RENEW_STAGE old_valid_after_owner_drops");
        drop(fresh);
        credential_ffi::identity_lifetime(old, &client.principal)?;
        println!(
            "GSS_RENEW_GENERATION_TIMES {{\"before_end\":{},\"after_end\":{},\"renew_till\":{}}}",
            before.end, after.end, after.renew_till
        );
        Ok(())
    })();
    let restore = std::fs::rename(&held, &source).map_err(|_| ProbeError::Wire);
    if restore.is_ok() {
        println!("GSS_RENEW_STAGE source_restored");
    }
    result.and(restore)
}
