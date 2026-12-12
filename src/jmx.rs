//! Native JRMP/JMX one-shot scalar attribute queries.

use std::{io::Write, path::PathBuf, time::Duration};

use serde::Serialize;

use crate::{
    error::{Error, Result},
    output::{self, OutputFormat},
};

#[path = "jmx_dgc.rs"]
mod dgc;
#[path = "jmx_queries.rs"]
mod queries;
#[path = "jmx_serial.rs"]
mod serial;
#[path = "jmx_transport.rs"]
mod transport;

/// Native JMX arguments for standard plaintext/TLS JRMP queries.
#[derive(Clone, clap::Args)]
pub struct Args {
    /// RMI registry JMX service URL.
    #[arg(
        long,
        default_value = "service:jmx:rmi:///jndi/rmi://localhost:9999/jmxrmi"
    )]
    pub jmx_url: String,
    /// `MBean` name or wildcard pattern (repeatable; absent means discover all).
    #[arg(long)]
    pub object_name: Vec<String>,
    /// Comma-separated attributes; absent means all attributes from real metadata.
    #[arg(long)]
    pub attributes: Option<String>,
    /// Run once instead of polling with live remote-reference leases.
    #[arg(long, num_args = 0..=1, default_missing_value = "true", default_value = "false")]
    pub one_time: bool,
    /// -1 selects a single sample, matching the original tool.
    #[arg(long, default_value = "2000", allow_hyphen_values = true)]
    pub reporting_interval: i64,
    /// Username=password for standard JMX password authentication.
    #[arg(long)]
    pub jmx_auth_prop: Option<String>,
    /// Use TLS for the RMI registry (remote stubs select their own standard socket type).
    #[arg(long, default_value = "false", num_args = 0..=1, default_missing_value = "true")]
    pub jmx_ssl_enable: bool,
    /// Native SSL properties, including CA/truststore and optional client identity.
    #[arg(long)]
    pub jmx_config: Option<PathBuf>,
    /// Timeout for each transport operation, milliseconds.
    #[arg(long, default_value = "10000")]
    pub request_timeout_ms: u64,
}

impl std::fmt::Debug for Args {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Args")
            .field("jmx_url", &self.jmx_url)
            .field("object_name", &self.object_name)
            .field("attributes", &self.attributes)
            .field("one_time", &self.one_time)
            .field(
                "jmx_auth_prop",
                &self.jmx_auth_prop.as_ref().map(|_| "[REDACTED]"),
            )
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
struct Remote {
    host: String,
    port: u16,
    object_id: [u8; 22],
    tls: bool,
}

fn registry(url: &str) -> Result<(Remote, String)> {
    let location = url
        .strip_prefix("service:jmx:rmi:///jndi/rmi://")
        .ok_or_else(|| {
            Error::Unsupported(
                "native JMX currently requires service:jmx:rmi:///jndi/rmi://host:port/name".into(),
            )
        })?;
    let (authority, name) = location
        .split_once('/')
        .ok_or_else(|| Error::Usage("JMX URL requires a registry binding name".into()))?;
    let (host, port) = authority
        .rsplit_once(':')
        .ok_or_else(|| Error::Usage("JMX URL requires a registry port".into()))?;
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    let port = port
        .parse::<u16>()
        .map_err(|_| Error::Usage("invalid JMX registry port".into()))?;
    if port == 0 || name.is_empty() {
        return Err(Error::Usage(
            "invalid JMX registry port or binding name".into(),
        ));
    }
    Ok((
        Remote {
            host: if host.is_empty() {
                "localhost".into()
            } else {
                host.into()
            },
            port,
            object_id: [0; 22],
            tls: false,
        },
        name.into(),
    ))
}

fn invoke(
    transport: &transport::Transport,
    remote: &Remote,
    operation: i32,
    hash: i64,
    arguments: &[u8],
    timeout: Duration,
    void: bool,
) -> Result<std::rc::Rc<serial::Value>> {
    invoke_reply(transport, remote, operation, hash, arguments, timeout, void).map(|reply| reply.0)
}

fn invoke_reply(
    transport: &transport::Transport,
    remote: &Remote,
    operation: i32,
    hash: i64,
    arguments: &[u8],
    timeout: Duration,
    void: bool,
) -> Result<(std::rc::Rc<serial::Value>, [u8; 14])> {
    let mut socket = transport.connect(&remote.host, remote.port, timeout, remote.tls)?;
    // JRMP v2 SingleOpProtocol; each request owns and closes its socket.
    let mut request = b"JRMI\0\x02\x4c\x50\xac\xed\0\x05\x77\x22".to_vec();
    request.extend_from_slice(&remote.object_id);
    request.extend_from_slice(&operation.to_be_bytes());
    request.extend_from_slice(&hash.to_be_bytes());
    request.extend_from_slice(arguments);
    socket.write_all(&request)?;
    socket.flush()?;
    let mut input = serial::Decoder::new(socket);
    if input.bytes(5)? != b"\x51\xac\xed\0\x05" {
        return Err(serial::invalid("JRMP return header"));
    }
    let header = input.value(0)?;
    let serial::Value::Block(bytes) = header.as_ref() else {
        return Err(serial::invalid("JRMP return block"));
    };
    if bytes.len() != 15 {
        return Err(serial::invalid("JRMP return UID length"));
    }
    if bytes[0] != 1 && bytes[0] != 2 {
        return Err(serial::invalid("JRMP return status"));
    }
    let ack = bytes[1..]
        .try_into()
        .map_err(|_| serial::invalid("JRMP return UID"))?;
    if void && bytes[0] == 1 {
        return Ok((std::rc::Rc::new(serial::Value::Null), ack));
    }
    let value = input.value(0)?;
    if bytes[0] == 2 {
        let class = value.class();
        if class == "java.lang.SecurityException" {
            return Err(Error::Usage(
                "JMX authentication or authorization failed (java.lang.SecurityException)".into(),
            ));
        }
        return Err(Error::Usage(format!("JMX remote call failed: {class}")));
    }
    Ok((value, ack))
}

fn acknowledge(
    transport: &transport::Transport,
    remote: &Remote,
    uid: &[u8; 14],
    timeout: Duration,
) -> Result<()> {
    let mut socket = transport.connect(&remote.host, remote.port, timeout, remote.tls)?;
    socket.write_all(b"JRMI\0\x02\x4c\x54")?;
    socket.write_all(uid)?;
    socket.flush()?;
    Ok(())
}

fn remote(value: &serial::Value) -> Result<Remote> {
    let mut data = Vec::new();
    value.blocks(&mut data)?;
    let mut at = 0usize;
    let mut take = |length: usize| -> Result<&[u8]> {
        let end = at
            .checked_add(length)
            .ok_or_else(|| serial::invalid("remote reference length"))?;
        let value = data
            .get(at..end)
            .ok_or_else(|| serial::invalid("remote reference truncation"))?;
        at = end;
        Ok(value)
    };
    let length = usize::from(u16::from_be_bytes(
        take(2)?
            .try_into()
            .map_err(|_| serial::invalid("reference UTF length"))?,
    ));
    let kind = take(length)?;
    let tls = match kind {
        b"UnicastRef" => false,
        b"UnicastRef2" => match take(1)?[0] {
            0 => false,
            1 => {
                let factories = value.annotation_classes()?;
                if factories.len() != 1 || factories[0] != "javax.rmi.ssl.SslRMIClientSocketFactory"
                {
                    return Err(Error::Unsupported("custom Java RMI socket factory execution is not supported; the standard SslRMIClientSocketFactory is supported natively".into()));
                }
                true
            }
            _ => return Err(serial::invalid("remote endpoint format")),
        },
        _ => {
            return Err(Error::Unsupported(
                "custom Java RMI remote reference".into(),
            ));
        }
    };
    let length = usize::from(u16::from_be_bytes(
        take(2)?
            .try_into()
            .map_err(|_| serial::invalid("host UTF length"))?,
    ));
    let host = serial::modified_utf(take(length)?)?;
    let port = u32::from_be_bytes(
        take(4)?
            .try_into()
            .map_err(|_| serial::invalid("remote port"))?,
    );
    let port = u16::try_from(port).map_err(|_| serial::invalid("remote port range"))?;
    let object_id = take(22)?
        .try_into()
        .map_err(|_| serial::invalid("remote object ID"))?;
    let ack_requested = take(1)?[0];
    if ack_requested > 1 || at != data.len() {
        return Err(serial::invalid(
            "remote reference trailing data or result flag",
        ));
    }
    if host.is_empty() || port == 0 {
        return Err(serial::invalid("empty remote endpoint"));
    }
    Ok(Remote {
        host,
        port,
        object_id,
        tls,
    })
}

fn object_name(output: &mut Vec<u8>, name: &str) -> Result<()> {
    output.extend_from_slice(b"\x73\x72");
    serial::write_utf(output, "javax.management.ObjectName")?;
    output.extend_from_slice(&1_081_892_073_854_801_359i64.to_be_bytes());
    // SC_SERIALIZABLE|SC_WRITE_METHOD, no default fields; null codebase annotation.
    output.extend_from_slice(b"\x03\0\0\x70\x78\x70");
    serial::string(output, name)?;
    output.push(0x78);
    Ok(())
}

fn credentials(property: Option<&str>) -> Result<Vec<u8>> {
    let Some(property) = property else {
        return Ok(vec![0x70]);
    };
    let pair = property
        .split_once('=')
        .ok_or_else(|| Error::Usage("--jmx-auth-prop requires username=password".into()))?;
    let mut output = Vec::new();
    serial::string_array(&mut output, &<[&str; 2]>::from(pair))?;
    Ok(output)
}

#[derive(Serialize)]
struct Row {
    object_name: String,
    attribute: String,
    value: serde_json::Value,
    error: Option<String>,
}

struct Selection {
    patterns: Vec<String>,
    attributes: Option<Vec<String>>,
}

fn selection(args: &Args) -> Result<Selection> {
    if args.reporting_interval < -1 {
        return Err(Error::Usage(
            "reporting interval must be -1 or nonnegative".into(),
        ));
    }
    let attributes = args.attributes.as_deref().map(|value| {
        value
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    });
    if args.request_timeout_ms == 0 {
        return Err(Error::Usage("timeout must be positive".into()));
    }
    // Validate encoding before allocating a remote session. Actual name matching
    // and filtering are performed by the server's standard queryNames API.
    for text in args
        .object_name
        .iter()
        .map(String::as_str)
        .chain(attributes.iter().flatten().map(String::as_str))
    {
        serial::string(&mut Vec::new(), text)?;
    }
    Ok(Selection {
        patterns: args.object_name.clone(),
        attributes,
    })
}

/// Execute one-shot `MBean` attribute queries over native JRMP.
pub fn execute(args: &Args, format: OutputFormat) -> Result<()> {
    // TLS owns a runtime on this bounded worker thread; CLI execution may already
    // be inside Tokio, so nesting block_on on the caller would panic.
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    std::thread::scope(|scope| scope.spawn(|| execute_inner(args, format, &stop)).join())
        .map_err(|_| std::io::Error::other("native JMX worker panicked"))?
}

/// CLI companion that stops polling and closes the remote session on SIGINT.
pub async fn execute_with_signals(args: &Args, format: OutputFormat) -> Result<()> {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let args = args.clone();
    let mut worker =
        tokio::task::spawn_blocking(move || execute_inner(&args, format, &worker_stop));
    tokio::select! {
        result = &mut worker => result.map_err(|error| std::io::Error::other(error.to_string()))?,
        signal = tokio::signal::ctrl_c() => {
            stop.store(true, Ordering::Release);
            signal?;
            worker.await.map_err(|error| std::io::Error::other(error.to_string()))?
        }
    }
}

fn execute_inner(
    args: &Args,
    format: OutputFormat,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    let queries = selection(args)?;
    let timeout = Duration::from_millis(args.request_timeout_ms);
    let transport = transport::build(args.jmx_config.as_deref())?;
    let auth = zeroize::Zeroizing::new(credentials(args.jmx_auth_prop.as_deref())?);
    let (mut registry, binding) = registry(&args.jmx_url)?;
    registry.tls = args.jmx_ssl_enable;
    let mut lookup = Vec::new();
    serial::string(&mut lookup, &binding)?;
    let (server_reply, server_ack) = invoke_reply(
        &transport,
        &registry,
        2,
        4_905_912_898_345_647_071,
        &lookup,
        timeout,
        false,
    )?;
    let server = remote(server_reply.as_ref())?;
    let mut server_lease = dgc::Lease::register(&transport, &server, timeout)?;
    acknowledge(&transport, &registry, &server_ack, timeout)?;
    let (connection_reply, connection_ack) = invoke_reply(
        &transport,
        &server,
        -1,
        -1_089_742_558_549_201_240,
        &auth,
        timeout,
        false,
    )?;
    let connection = remote(connection_reply.as_ref())?;
    let mut connection_lease =
        establish_lease(&transport, &server, &connection, &connection_ack, timeout)?;
    let (rows, mut errors, tls_failed) = sample_loop(
        args,
        format,
        &transport,
        &connection,
        &queries,
        timeout,
        stop,
        &server_lease,
        &connection_lease,
    );
    let close = if tls_failed {
        Err(Error::Usage(
            "session close unverified after transport verification or DGC failure; no reconnect attempted"
                .into(),
        ))
    } else {
        invoke(
            &transport,
            &connection,
            -1,
            -4_742_752_445_160_157_748,
            &[],
            timeout,
            true,
        )
        .map(|_| ())
    };
    let total = rows.len().max(errors.len()) + usize::from(close.is_err());
    if let Err(error) = close {
        errors.push(format!("JMX session close failed: {error}"));
    }
    for lease in [&mut connection_lease, &mut server_lease] {
        if let Err(error) = lease.stop(!tls_failed) {
            errors.push(format!("JMX DGC cleanup failed: {error}"));
        }
    }
    write_sample(format, &rows, &errors)?;
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Partial {
            failed: errors.len(),
            total,
        })
    }
}

fn establish_lease(
    transport: &transport::Transport,
    server: &Remote,
    connection: &Remote,
    ack: &[u8; 14],
    timeout: Duration,
) -> Result<dgc::Lease> {
    let lease = dgc::Lease::register(transport, connection, timeout);
    let result = lease.and_then(|mut lease| {
        if let Err(error) = acknowledge(transport, server, ack, timeout) {
            let _ = lease.stop(false);
            return Err(error);
        }
        Ok(lease)
    });
    if let Err(error) = &result {
        // newClient already created a real session. On a non-verification
        // bootstrap failure attempt close; TLS authentication failures never
        // trigger another connection or a plaintext downgrade.
        if !matches!(error, Error::Krafka(krafka::KrafkaError::Auth { .. }))
            && let Err(close) = invoke(
                transport,
                connection,
                -1,
                -4_742_752_445_160_157_748,
                &[],
                timeout,
                true,
            )
        {
            return Err(Error::Usage(format!(
                "{error}; session close failed: {close}"
            )));
        }
    }
    result
}

fn write_sample(format: OutputFormat, rows: &[Row], errors: &[String]) -> Result<()> {
    output::write_value_with_errors(format, "jmx", &rows, errors, |rows| {
        let mut table = comfy_table::Table::new();
        table.set_header(["Object name", "Attribute", "Value", "Error"]);
        for row in *rows {
            table.add_row([
                row.object_name.clone(),
                row.attribute.clone(),
                row.value.to_string(),
                row.error.clone().unwrap_or_default(),
            ]);
        }
        table.to_string()
    })
}

#[allow(clippy::too_many_arguments)]
fn sample_loop(
    args: &Args,
    format: OutputFormat,
    transport: &transport::Transport,
    connection: &Remote,
    queries: &Selection,
    timeout: Duration,
    stop: &std::sync::atomic::AtomicBool,
    server_lease: &dgc::Lease,
    connection_lease: &dgc::Lease,
) -> (Vec<Row>, Vec<String>, bool) {
    let once = args.one_time || args.reporting_interval == -1;
    loop {
        if let Err(error) = server_lease.check().and_then(|()| connection_lease.check()) {
            return (Vec::new(), vec![error.to_string()], true);
        }
        let sample = read_selection(transport, connection, queries, timeout);
        if once || !sample.1.is_empty() || stop.load(std::sync::atomic::Ordering::Acquire) {
            return sample;
        }
        if let Err(error) = write_sample(format, &sample.0, &sample.1) {
            return (Vec::new(), vec![error.to_string()], false);
        }
        let started = std::time::Instant::now();
        let interval =
            Duration::from_millis(u64::try_from(args.reporting_interval).unwrap_or_default());
        while started.elapsed() < interval {
            if stop.load(std::sync::atomic::Ordering::Acquire) {
                return (Vec::new(), Vec::new(), false);
            }
            std::thread::sleep(
                interval
                    .saturating_sub(started.elapsed())
                    .min(Duration::from_millis(50)),
            );
        }
    }
}

fn read_selection(
    transport: &transport::Transport,
    connection: &Remote,
    selection: &Selection,
    timeout: Duration,
) -> (Vec<Row>, Vec<String>, bool) {
    match queries::read_patterns(
        transport,
        connection,
        &selection.patterns,
        selection.attributes.as_deref(),
        timeout,
    ) {
        Ok(rows) => (rows, Vec::new(), false),
        Err(error) => {
            let tls_failed = matches!(&error, Error::Krafka(krafka::KrafkaError::Auth { .. }));
            (Vec::new(), vec![error.to_string()], tls_failed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_validation_and_ipv6() {
        assert_eq!(
            registry("service:jmx:rmi:///jndi/rmi://[::1]:1234/jmxrmi")
                .unwrap()
                .0
                .host,
            "::1"
        );
        assert!(registry("service:jmx:rmi:///jndi/rmi://localhost:0/jmxrmi").is_err());
        assert!(registry("http://localhost:9999").is_err());
    }
    #[test]
    fn object_name_descriptor_decodes_without_class_execution() {
        let mut bytes = Vec::new();
        object_name(&mut bytes, "fixture:type=Sample").unwrap();
        let value = serial::Decoder::new(&bytes[..]).value(0).unwrap();
        assert_eq!(value.class(), "javax.management.ObjectName");
        for length in 0..bytes.len() {
            assert!(serial::Decoder::new(&bytes[..length]).value(0).is_err());
        }
        assert!(credentials(Some("missing-separator")).is_err());
    }

    #[test]
    fn captured_real_registry_stub_and_every_truncation() {
        let hex = include_str!("../tests/fixtures/jmx_registry_reply.hex").trim();
        let bytes = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        let decode = |bytes: &[u8]| -> Result<Remote> {
            let mut decoder = serial::Decoder::new(
                bytes
                    .get(5..)
                    .ok_or_else(|| serial::invalid("header truncation"))?,
            );
            decoder.value(0)?;
            let stub = decoder.value(0)?;
            assert_eq!(
                stub.class(),
                "javax.management.remote.rmi.RMIServerImpl_Stub"
            );
            remote(&stub)
        };
        let reference = decode(&bytes).unwrap();
        assert_eq!(reference.host, "127.0.0.1");
        assert!(reference.port > 0);
        for end in 0..bytes.len() {
            assert!(decode(&bytes[..end]).is_err(), "prefix {end}");
        }
    }
}
