//! Native JRMP/JMX one-shot scalar attribute queries.

use std::{io::Write, path::PathBuf, time::Duration};

use serde::Serialize;

use crate::{
    error::{Error, Result},
    output::{self, OutputFormat},
};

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
    /// Exact `MBean` name (repeatable).
    #[arg(long)]
    pub object_name: Vec<String>,
    /// Comma-separated attributes to query.
    #[arg(long)]
    pub attributes: Option<String>,
    /// Run once; polling/lease renewal is not yet supported by the native transport.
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
    if void && bytes[0] == 1 {
        return Ok(std::rc::Rc::new(serial::Value::Null));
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
    Ok(value)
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
    let (username, password) = property
        .split_once('=')
        .ok_or_else(|| Error::Usage("--jmx-auth-prop requires username=password".into()))?;
    let mut output = b"\x75\x72".to_vec();
    serial::write_utf(&mut output, "[Ljava.lang.String;")?;
    output.extend_from_slice(&(-5_921_575_005_990_323_385i64).to_be_bytes());
    output.extend_from_slice(b"\x02\0\0\x70\x78\x70\0\0\0\x02");
    serial::string(&mut output, username)?;
    serial::string(&mut output, password)?;
    Ok(output)
}

#[derive(Serialize)]
struct Row {
    object_name: String,
    attribute: String,
    value: serde_json::Value,
    error: Option<String>,
}

struct Query {
    object_name: String,
    attribute: String,
    request: Vec<u8>,
}

fn query_arguments(names: &[String], attributes: &[&str]) -> Result<Vec<Query>> {
    let mut queries = Vec::new();
    for name in names {
        for attribute in attributes {
            let mut request = Vec::new();
            object_name(&mut request, name)?;
            serial::string(&mut request, attribute)?;
            request.push(0x70);
            queries.push(Query {
                object_name: name.clone(),
                attribute: (*attribute).into(),
                request,
            });
        }
    }
    Ok(queries)
}

fn selection(args: &Args) -> Result<Vec<Query>> {
    if !args.one_time && args.reporting_interval != -1 {
        return Err(Error::Unsupported("native JRMP currently requires --one-time or --reporting-interval -1; continuous polling needs DGC lease renewal".into()));
    }
    if args.object_name.is_empty()
        || args
            .object_name
            .iter()
            .any(|name| name.contains(['*', '?']))
    {
        return Err(Error::Unsupported("native JRMP currently requires exact --object-name selections; wildcard discovery is not implemented".into()));
    }
    let attributes = args
        .attributes
        .as_deref()
        .ok_or_else(|| {
            Error::Unsupported("native JRMP currently requires explicit --attributes".into())
        })?
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>();
    if attributes.iter().any(|value| value.is_empty()) || args.request_timeout_ms == 0 {
        return Err(Error::Usage(
            "attributes must be nonempty and timeout must be positive".into(),
        ));
    }
    query_arguments(&args.object_name, &attributes)
}

/// Execute exact one-shot `MBean` attribute queries over native JRMP.
pub fn execute(args: &Args, format: OutputFormat) -> Result<()> {
    // TLS owns a runtime on this bounded worker thread; CLI execution may already
    // be inside Tokio, so nesting block_on on the caller would panic.
    std::thread::scope(|scope| scope.spawn(|| execute_inner(args, format)).join())
        .map_err(|_| std::io::Error::other("native JMX worker panicked"))?
}

fn execute_inner(args: &Args, format: OutputFormat) -> Result<()> {
    let queries = selection(args)?;
    let timeout = Duration::from_millis(args.request_timeout_ms);
    let transport = transport::build(args.jmx_config.as_deref())?;
    let auth = zeroize::Zeroizing::new(credentials(args.jmx_auth_prop.as_deref())?);
    let (mut registry, binding) = registry(&args.jmx_url)?;
    registry.tls = args.jmx_ssl_enable;
    let mut lookup = Vec::new();
    serial::string(&mut lookup, &binding)?;
    let server = remote(
        invoke(
            &transport,
            &registry,
            2,
            4_905_912_898_345_647_071,
            &lookup,
            timeout,
            false,
        )?
        .as_ref(),
    )?;
    let connection = remote(
        invoke(
            &transport,
            &server,
            -1,
            -1_089_742_558_549_201_240,
            &auth,
            timeout,
            false,
        )?
        .as_ref(),
    )?;
    let (rows, mut errors, tls_failed) = read_queries(&transport, &connection, queries, timeout);
    let close = if tls_failed {
        Err(Error::Usage(
            "session close unverified after TLS verification failure; no reconnect attempted"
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
    let total = rows.len() + usize::from(close.is_err());
    if let Err(error) = close {
        errors.push(format!("JMX session close failed: {error}"));
    }
    output::write_value_with_errors(format, "jmx", &rows, &errors, |rows| {
        let mut table = comfy_table::Table::new();
        table.set_header(["Object name", "Attribute", "Value", "Error"]);
        for row in rows {
            table.add_row([
                row.object_name.clone(),
                row.attribute.clone(),
                row.value.to_string(),
                row.error.clone().unwrap_or_default(),
            ]);
        }
        table.to_string()
    })?;
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Partial {
            failed: errors.len(),
            total,
        })
    }
}

fn read_queries(
    transport: &transport::Transport,
    connection: &Remote,
    queries: Vec<Query>,
    timeout: Duration,
) -> (Vec<Row>, Vec<String>, bool) {
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    let mut tls_failed = false;
    for query in queries {
        let result = if tls_failed {
            Err(Error::Usage(
                "attribute not attempted after TLS verification failure".into(),
            ))
        } else {
            invoke(
                transport,
                connection,
                -1,
                -1_089_783_104_982_388_203,
                &query.request,
                timeout,
                false,
            )
            .and_then(|value| value.json())
        };
        let (value, error) = match result {
            Ok(value) => (value, None),
            Err(error) => {
                tls_failed |= matches!(&error, Error::Krafka(krafka::KrafkaError::Auth { .. }));
                let message = error.to_string();
                errors.push(message.clone());
                (serde_json::Value::Null, Some(message))
            }
        };
        rows.push(Row {
            object_name: query.object_name,
            attribute: query.attribute,
            value,
            error,
        });
    }
    (rows, errors, tls_failed)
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
