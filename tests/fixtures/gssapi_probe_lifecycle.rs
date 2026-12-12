//! Finite real credential ownership scenarios; never print identities/handles.
use super::{ProbeError, credential_ffi};
use controller_gss_context_prototype::gssapi::{AcquireRequest, Acquirer, Lease, Session, Source};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

pub struct Client {
    pub session: Arc<Session>,
    pub pool: Arc<Acquirer>,
    pub principal: String,
    pub service: String,
    pub deadline: Instant,
    pub source_file: Option<std::path::PathBuf>,
}
pub fn execute(action: &str, lease: &Lease, client: Client) -> Result<&'static str, ProbeError> {
    match action {
        "--renew-generation" => {
            super::renew_probe::generation(client, lease)?;
            Ok("GSS_RENEW_OLD_LEASE_SOURCE_UNAVAILABLE_OK")
        }
        "--export-file" => {
            let path = std::env::args_os().nth(3).ok_or(ProbeError::Wire)?;
            credential_ffi::export_file(lease, std::path::Path::new(&path))?;
            Ok("GSS_FILE_EXPORTED")
        }
        "--generation" => {
            let initial = credential_ffi::identity_lifetime(lease, &client.principal)?;
            if initial > 30 {
                return Err(ProbeError::Wire);
            }
            let fresh = client.session.acquire(
                &client.service,
                "localhost",
                client.deadline,
                Arc::new(AtomicBool::new(false)),
            )?;
            if fresh.as_raw() == lease.as_raw() {
                return Err(ProbeError::Wire);
            }
            credential_ffi::identity_lifetime(&fresh, &client.principal)?;
            drop(client.session);
            // Session and its new cached generation owner are gone, but both
            // independently retained leases still query successfully in MIT.
            credential_ffi::identity_lifetime(lease, &client.principal)?;
            drop(fresh);
            credential_ffi::identity_lifetime(lease, &client.principal)?;
            Ok("GSS_REACQUIRE_OLD_LEASE_OK")
        }
        "--isolation" => {
            let path = std::env::args_os().nth(3).ok_or(ProbeError::Wire)?;
            let text = std::fs::read_to_string(path).map_err(|_| ProbeError::Wire)?;
            let values = text
                .lines()
                .filter_map(|l| l.split_once('='))
                .collect::<std::collections::HashMap<_, _>>();
            let principal = values
                .get("sasl.kerberos.principal")
                .ok_or(ProbeError::Wire)?;
            let keytab = values.get("sasl.kerberos.keytab").ok_or(ProbeError::Wire)?;
            let request = AcquireRequest::new(principal, Source::Keytab((*keytab).into()))?;
            let other = Session::new(request, Arc::clone(&client.pool));
            let (first, second) = std::thread::scope(|scope| -> Result<_, ProbeError> {
                let first = scope.spawn(|| {
                    client.session.acquire(
                        &client.service,
                        "localhost",
                        client.deadline,
                        Arc::new(AtomicBool::new(false)),
                    )
                });
                let second = scope.spawn(|| {
                    other.acquire(
                        &client.service,
                        "localhost",
                        client.deadline,
                        Arc::new(AtomicBool::new(false)),
                    )
                });
                Ok((
                    first.join().map_err(|_| ProbeError::Wire)??,
                    second.join().map_err(|_| ProbeError::Wire)??,
                ))
            })?;
            if first.as_raw() == second.as_raw() || *principal == client.principal {
                return Err(ProbeError::Wire);
            }
            credential_ffi::identity_lifetime(&first, &client.principal)?;
            credential_ffi::identity_lifetime(&second, principal)?;
            credential_ffi::identity_lifetime(lease, &client.principal)?;
            drop(client.session);
            drop(other);
            credential_ffi::identity_lifetime(&first, &client.principal)?;
            credential_ffi::identity_lifetime(&second, principal)?;
            Ok("GSS_TWO_CLIENT_IDENTITY_ISOLATION_OK")
        }
        _ => Err(ProbeError::Wire),
    }
}
