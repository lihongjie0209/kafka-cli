//! Test-only acceptance driver for the actual root library (namespace aliased by its harness).
//! Reads fixture config privately; never emits identity/path/ticket/JAAS data.
use controller_gss_context_prototype::gssapi::{AcquireRequest, Acquirer, Session, Source};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, atomic::AtomicBool};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;
#[path = "gssapi_probe_ffi.rs"]
mod credential_ffi;
#[path = "gssapi_probe_lifecycle.rs"]
mod lifecycle;
#[path = "gssapi_probe_renew.rs"]
mod renew_probe;
#[path = "gssapi_probe_slow.rs"]
mod slow_probe;

enum ProbeError {
    Wire,
    Broker(i16),
    Gss(controller_gss_context_prototype::gssapi::Error),
}
impl std::fmt::Debug for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Wire => f.write_str("Wire"),
            Self::Broker(code) => write!(f, "Broker({code})"),
            Self::Gss(error) => write!(f, "Gss({error:?})"),
        }
    }
}
impl From<controller_gss_context_prototype::gssapi::Error> for ProbeError {
    fn from(error: controller_gss_context_prototype::gssapi::Error) -> Self {
        Self::Gss(error)
    }
}
fn exchange(
    stream: &mut TcpStream,
    api: i16,
    body: &[u8],
    deadline: Instant,
) -> Result<Zeroizing<Vec<u8>>, ProbeError> {
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or(ProbeError::Wire)?;
    stream
        .set_read_timeout(Some(remaining))
        .map_err(|_| ProbeError::Wire)?;
    stream
        .set_write_timeout(Some(remaining))
        .map_err(|_| ProbeError::Wire)?;
    let mut request = Zeroizing::new(Vec::new());
    request.extend(api.to_be_bytes());
    request.extend(1_i16.to_be_bytes());
    request.extend(1_i32.to_be_bytes());
    request.extend(9_i16.to_be_bytes());
    request.extend(b"gss-probe");
    request.extend(body);
    stream
        .write_all(
            &i32::try_from(request.len())
                .map_err(|_| ProbeError::Wire)?
                .to_be_bytes(),
        )
        .map_err(|_| ProbeError::Wire)?;
    stream.write_all(&request).map_err(|_| ProbeError::Wire)?;
    let mut length = [0; 4];
    stream
        .read_exact(&mut length)
        .map_err(|_| ProbeError::Wire)?;
    let length = usize::try_from(i32::from_be_bytes(length)).map_err(|_| ProbeError::Wire)?;
    if !(6..=8 * 1024 * 1024).contains(&length) {
        return Err(ProbeError::Wire);
    }
    let mut response = Zeroizing::new(vec![0; length]);
    stream
        .read_exact(&mut response)
        .map_err(|_| ProbeError::Wire)?;
    if response[..4] != 1_i32.to_be_bytes() {
        return Err(ProbeError::Wire);
    }
    let error = i16::from_be_bytes([response[4], response[5]]);
    if error != 0 {
        return Err(ProbeError::Broker(error));
    }
    Ok(response)
}
async fn protocol(
    session: Arc<Session>,
    service: String,
    port: u16,
    deadline: Instant,
) -> Result<(), ProbeError> {
    use controller_gss_context_prototype::gssapi::context::{Conversation, Executor};
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_secs(2),
    )
    .map_err(|_| ProbeError::Wire)?;
    exchange(
        &mut stream,
        17,
        &[0, 6, b'G', b'S', b'S', b'A', b'P', b'I'],
        deadline,
    )?;
    let (mut conversation, mut step) = Conversation::start(
        Executor::new(1, 4, 4)?,
        session,
        service,
        "localhost".into(),
        deadline,
        Arc::new(AtomicBool::new(false)),
    )
    .await?;
    for _ in 0..10 {
        let mut body = Zeroizing::new(Vec::new());
        body.extend(
            i32::try_from(step.token.len())
                .map_err(|_| ProbeError::Wire)?
                .to_be_bytes(),
        );
        body.extend_from_slice(&step.token);
        let response = exchange(&mut stream, 36, &body, deadline)?;
        let message_bytes = response.get(6..8).ok_or(ProbeError::Wire)?;
        let message_len = i16::from_be_bytes([message_bytes[0], message_bytes[1]]);
        let position = if message_len == -1 {
            8
        } else {
            8 + usize::try_from(message_len).map_err(|_| ProbeError::Wire)?
        };
        let count = response
            .get(position..position + 4)
            .ok_or(ProbeError::Wire)?;
        let count = usize::try_from(i32::from_be_bytes(
            count.try_into().map_err(|_| ProbeError::Wire)?,
        ))
        .map_err(|_| ProbeError::Wire)?;
        let token = response
            .get(position + 4..position + 4 + count)
            .ok_or(ProbeError::Wire)?;
        if step.final_client_response {
            if !token.is_empty() {
                return Err(ProbeError::Wire);
            }
            conversation.confirm_broker_success()?;
            return if conversation.is_complete() {
                Ok(())
            } else {
                Err(ProbeError::Wire)
            };
        }
        step = conversation.step(Zeroizing::new(token.to_vec())).await?;
    }
    Err(ProbeError::Wire)
}

fn read_times_if_requested(principal: &str) -> bool {
    if std::env::args().nth(2).as_deref() != Some("--cache-times") {
        return false;
    }
    let path = std::env::args_os()
        .nth(3)
        .expect("owned FILE argument required");
    if let Err(error) = credential_ffi::print_file_times(std::path::Path::new(&path), principal) {
        eprintln!("GSS_TIMES_FAILED {error:?}");
        std::process::exit(1);
    }
    true
}

fn request_from_properties(
    values: &std::collections::HashMap<&str, &str>,
    principal: &str,
) -> AcquireRequest {
    let source = values.get("sasl.kerberos.ccache").map_or_else(
        || {
            Source::Keytab(
                values
                    .get("sasl.kerberos.keytab")
                    .expect("required fixture property missing")
                    .to_string(),
            )
        },
        |cache| Source::Cache((*cache).into()),
    );
    let request = AcquireRequest::new(principal, source).expect("invalid fixture input");
    match values.get("sasl.kerberos.ccache.renew") {
        Some(value) => request
            .with_cache_renewal(
                value
                    .parse::<bool>()
                    .expect("invalid fixture renew boolean"),
            )
            .expect("invalid fixture renew source"),
        None => request,
    }
}

pub fn main() {
    let path = std::env::args_os()
        .nth(1)
        .expect("fixture config argument required");
    let text = std::fs::read_to_string(path).expect("private fixture config unreadable");
    let values = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .collect::<std::collections::HashMap<_, _>>();
    let get = |name| {
        values
            .get(name)
            .copied()
            .expect("required fixture property missing")
    };
    if read_times_if_requested(get("sasl.kerberos.principal")) {
        return;
    }
    let request = request_from_properties(&values, get("sasl.kerberos.principal"));
    if let Some(action) = std::env::args()
        .nth(2)
        .filter(|v| v.starts_with("--slow-kdc-"))
    {
        if let Err(error) = slow_probe::execute(&request, get("sasl.kerberos.principal"), &action) {
            eprintln!("GSS_SLOW_FAILED {error:?}");
            std::process::exit(1);
        }
        return;
    }
    let pool = Arc::new(Acquirer::new(2, 4).expect("worker setup failed"));
    let session = Arc::new(Session::new(request, Arc::clone(&pool)));
    let deadline = Instant::now() + Duration::from_secs(8);
    match session.acquire(
        get("sasl.kerberos.service.name"),
        "localhost",
        deadline,
        Arc::new(AtomicBool::new(false)),
    ) {
        Ok(lease) => {
            assert!(!lease.as_raw().is_null());
            println!("GSS_ACQUIRE_PREWARM_OK");
            if let Some(port) = std::env::args().nth(2) {
                if port.starts_with("--") {
                    let client = lifecycle::Client {
                        session,
                        pool,
                        principal: get("sasl.kerberos.principal").into(),
                        service: get("sasl.kerberos.service.name").into(),
                        deadline,
                        source_file: values
                            .get("sasl.kerberos.ccache")
                            .and_then(|v| v.strip_prefix("FILE:"))
                            .map(std::path::PathBuf::from),
                    };
                    match lifecycle::execute(&port, &lease, client) {
                        Ok(marker) => {
                            println!("{marker}");
                            return;
                        }
                        Err(error) => {
                            eprintln!("GSS_LIFECYCLE_FAILED {error:?}");
                            std::process::exit(1);
                        }
                    }
                }
                let port = port.parse().expect("fixture port invalid");
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("test runtime failed")
                    .block_on(protocol(
                        session,
                        get("sasl.kerberos.service.name").into(),
                        port,
                        deadline,
                    ));
                match result {
                    Ok(()) => println!("GSS_RFC4752_BROKER_OK"),
                    Err(error) => {
                        eprintln!("GSS_RFC4752_FAILED {error:?}");
                        std::process::exit(1);
                    }
                }
            }
        }
        Err(error) => {
            eprintln!("GSS_ACQUIRE_PREWARM_FAILED {error:?}");
            std::process::exit(1);
        }
    }
}
