//! Standard JMX plaintext/TLS sockets using the existing native TLS stack.

use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroize;

use crate::{
    config,
    error::{Error, Result},
};

pub trait Io: Read + Write + Send {}
impl<T: Read + Write + Send> Io for T {}

type Connector = dyn Fn(&str, u16, Duration, bool) -> Result<Box<dyn Io>> + Send + Sync;

#[derive(Clone)]
pub struct Transport {
    connector: Arc<Connector>,
}

impl Transport {
    pub fn connect(
        &self,
        host: &str,
        port: u16,
        timeout: Duration,
        tls: bool,
    ) -> Result<Box<dyn Io>> {
        (self.connector)(host, port, timeout, tls)
    }
}

fn tcp(host: &str, port: u16, timeout: Duration) -> Result<TcpStream> {
    let mut failure = None;
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(socket) => {
                socket.set_read_timeout(Some(timeout))?;
                socket.set_write_timeout(Some(timeout))?;
                return Ok(socket);
            }
            Err(error) => failure = Some(error),
        }
    }
    Err(failure.map_or_else(
        || Error::Usage("JMX host resolved to no addresses".into()),
        Error::Io,
    ))
}

fn tls_config(path: Option<&Path>) -> Result<krafka::auth::TlsConfig> {
    let mut properties = path
        .map(config::load_properties)
        .transpose()?
        .unwrap_or_default();
    // JMX credentials are handled by newClient, not by Kafka SASL.
    properties.insert("security.protocol".into(), "SSL".into());
    let result = config::protocol_auth(&properties);
    for value in properties.values_mut() {
        value.zeroize();
    }
    result?
        .and_then(|auth| auth.tls_config().cloned())
        .ok_or_else(|| Error::Config("JMX TLS configuration was not constructed".into()))
}

pub fn build(path: Option<&Path>) -> Result<Transport> {
    let config = tls_config(path)?;
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?,
    );
    let connector = runtime.block_on(krafka::auth::tls::build_transport_connector(&config))?;
    let sni = config.sni_hostname().map(str::to_owned);
    let verification_failed = AtomicBool::new(false);
    Ok(Transport {
        connector: Arc::new(move |host, port, timeout, tls| {
            if verification_failed.load(Ordering::Acquire) {
                return Err(Error::Usage("JMX transport stopped after TLS authentication failure; no reconnect attempted".into()));
            }
            let socket = tcp(host, port, timeout)?;
            if !tls {
                return Ok(Box::new(socket) as Box<dyn Io>);
            }
            socket.set_nonblocking(true)?;
            let stream = {
                let _entered = runtime.enter();
                tokio::net::TcpStream::from_std(socket)?
            };
            // A certificate/hostname or TLS handshake failure is returned directly;
            // no plaintext downgrade or second authentication attempt occurs.
            let stream = runtime
                .block_on(async {
                    tokio::time::timeout(
                        timeout,
                        krafka::auth::tls::connect_transport(
                            stream,
                            host,
                            sni.as_deref(),
                            &connector,
                        ),
                    )
                    .await
                })
                .map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::TimedOut, "JMX TLS handshake timeout")
                })?;
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) => {
                    if matches!(error, krafka::KrafkaError::Auth { .. }) {
                        verification_failed.store(true, Ordering::Release);
                    }
                    return Err(error.into());
                }
            };
            Ok(Box::new(BlockingTls {
                stream,
                runtime: runtime.clone(),
                timeout,
            }) as Box<dyn Io>)
        }),
    })
}

struct BlockingTls<S> {
    stream: S,
    runtime: Arc<tokio::runtime::Runtime>,
    timeout: Duration,
}

impl<S: AsyncRead + Unpin> Read for BlockingTls<S> {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.runtime
            .block_on(async { tokio::time::timeout(self.timeout, self.stream.read(bytes)).await })
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::TimedOut, "JMX TLS read timeout")
            })?
    }
}

impl<S: AsyncWrite + Unpin> Write for BlockingTls<S> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.runtime
            .block_on(async { tokio::time::timeout(self.timeout, self.stream.write(bytes)).await })
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::TimedOut, "JMX TLS write timeout")
            })?
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.runtime
            .block_on(async { tokio::time::timeout(self.timeout, self.stream.flush()).await })
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::TimedOut, "JMX TLS flush timeout")
            })?
    }
}
