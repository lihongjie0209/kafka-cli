//! Direct controller listener sessions. Discovery uses `DescribeCluster` v1 with
//! `endpoint_type=CONTROLLER`, never the broker-only `Metadata` API.
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use crate::{
    commands::{
        decode_compact_len, decode_compact_string, decode_nullable_compact_string,
        skip_tagged_fields,
    },
    config,
    error::{Error, Result},
};
use bytes::{Buf, BufMut, Bytes};
use futures::{StreamExt, stream::FuturesUnordered};
use krafka::{
    admin::AdminClient,
    network::{BrokerConnection, ConnectionConfig, ConnectionPool, ConnectionRetryConfig},
    protocol::ApiKey,
};

pub enum Session {
    Broker(Box<AdminClient>),
    Controller {
        pool: Box<ConnectionPool>,
        bootstrap: Vec<String>,
        timeout: Duration,
        identity: Mutex<Option<(String, Vec<String>)>>,
        brokers: Mutex<Vec<(i32, String)>>,
    },
}

struct Cluster {
    id: String,
    leader: i32,
    nodes: Vec<(i32, String)>,
}

impl Session {
    pub(crate) async fn request(
        &self,
        key: ApiKey,
        max: i16,
        min: i16,
        encode: impl Fn(&mut bytes::BytesMut, i16) -> krafka::error::Result<()> + Send + Sync,
    ) -> Result<(i16, Bytes)> {
        self.retry(&format!("{key:?}"), || {
            self.request_once(key, max, min, &encode)
        })
        .await
    }

    async fn retry<T, F, Fut>(&self, operation: &str, mut action: F) -> Result<T>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let Self::Controller { timeout, .. } = self else {
            return action().await;
        };
        let deadline = tokio::time::Instant::now() + *timeout;
        loop {
            let attempt_deadline =
                deadline.min(tokio::time::Instant::now() + Duration::from_secs(2));
            let result = tokio::time::timeout_at(attempt_deadline, action())
                .await
                .unwrap_or_else(|_| {
                    Err(Error::Krafka(krafka::KrafkaError::timeout(format!(
                        "controller {operation} attempt timed out"
                    ))))
                });
            match result {
                Err(error) if retryable(&error) => {
                    tokio::time::timeout_at(
                        deadline,
                        tokio::time::sleep(Duration::from_millis(100)),
                    )
                    .await
                    .map_err(|_| {
                        Error::Krafka(krafka::KrafkaError::timeout(format!(
                            "controller {operation} retry deadline exceeded"
                        )))
                    })?;
                }
                other => return other,
            }
        }
    }

    async fn request_once(
        &self,
        key: ApiKey,
        max: i16,
        min: i16,
        encode: &(impl Fn(&mut bytes::BytesMut, i16) -> krafka::error::Result<()> + Sync),
    ) -> Result<(i16, Bytes)> {
        let connection = if let Self::Controller {
            pool, bootstrap, ..
        } = self
            && key == ApiKey::DescribeAcls
        {
            // DescribeAcls is served on every controller and requires DESCRIBE.
            // DescribeCluster requires ALTER on controllers; do not escalate a
            // read-only ACL query's required privilege merely for discovery.
            let mut attempts = bootstrap
                .iter()
                .map(|address| pool.get_connection(address))
                .collect::<FuturesUnordered<_>>();
            let mut last = None;
            let mut found = None;
            while let Some(result) = attempts.next().await {
                match result {
                    Ok(connection) => {
                        found = Some(connection);
                        break;
                    }
                    Err(
                        error @ (krafka::KrafkaError::Auth { .. }
                        | krafka::KrafkaError::Config { .. }),
                    ) => return Err(error.into()),
                    Err(error) => last = Some(error),
                }
            }
            found.ok_or_else(|| {
                Error::Krafka(last.unwrap_or_else(|| {
                    krafka::KrafkaError::config("no controller bootstrap endpoints")
                }))
            })?
        } else if let Self::Broker(client) = self
            && matches!(
                key,
                ApiKey::DescribeAcls | ApiKey::CreateAcls | ApiKey::DeleteAcls
            )
        {
            let cluster = client.describe_cluster().await?;
            let broker = cluster
                .brokers
                .first()
                .ok_or_else(|| Error::Config("no broker available for ACL forwarding".into()))?;
            let address = if broker.host.contains(':') {
                format!("[{}]:{}", broker.host, broker.port)
            } else {
                format!("{}:{}", broker.host, broker.port)
            };
            client
                .pool()
                .get_connection_by_id(broker.broker_id, &address)
                .await?
        } else {
            self.get_controller_connection().await?
        };
        let version = connection
            .negotiate_api_version(key, max, min)
            .await
            .ok_or_else(|| {
                let endpoint = if matches!(self, Self::Broker(_)) {
                    "broker"
                } else {
                    "controller"
                };
                Error::Unsupported(format!("{endpoint} does not advertise {key:?} v{min}+"))
            })?;
        let raft_voter = matches!(key, ApiKey::Unknown(80 | 81));
        let mut bytes = connection
            .send_request(key, version, |buffer| {
                if raft_voter {
                    buffer.put_u8(0);
                }
                encode(buffer, version)
            })
            .await?;
        drop(connection);
        if raft_voter {
            skip_tagged_fields(&mut bytes)?;
        }
        if super::controller_retry::controller_moved(key, version, bytes.clone())? {
            return Err(Error::Krafka(krafka::KrafkaError::broker(
                krafka::error::ErrorCode::NotController,
                "controller leadership changed; rediscovering",
            )));
        }
        Ok((version, bytes))
    }

    pub(crate) async fn endpoints(&self) -> Result<Vec<(i32, String)>> {
        Ok(self
            .retry("DescribeCluster", || self.discover())
            .await?
            .nodes)
    }

    pub(crate) async fn node_connection(&self, id: i32) -> Result<Arc<BrokerConnection>> {
        let Self::Controller { pool, .. } = self else {
            return Err(Error::Config("expected controller session".into()));
        };
        let cluster = self.discover().await?;
        let (_, address) = cluster
            .nodes
            .iter()
            .find(|(node, _)| *node == id)
            .ok_or_else(|| Error::Usage(format!("controller {id} was not described")))?;
        Ok(pool.get_connection(address).await?)
    }
    pub(crate) async fn connect(
        bootstrap: &str,
        controller: bool,
        timeout: Duration,
        path: Option<&Path>,
    ) -> Result<Self> {
        if !controller {
            return Ok(Self::Broker(Box::new(
                config::protocol_admin(bootstrap, timeout, path).await?,
            )));
        }
        let mut builder = ConnectionConfig::builder()
            .client_id("kafka-cli-controller")
            .connect_timeout(timeout.min(Duration::from_secs(10)))
            .request_timeout(timeout);
        let values = path
            .map(config::load_properties)
            .transpose()?
            .unwrap_or_default();
        let auth = config::protocol_auth(&values)?;
        if let Some(auth) = auth {
            builder = builder.auth(auth);
        }
        let bootstrap = bootstrap
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if bootstrap.is_empty() {
            return Err(Error::Usage("controller bootstrap is empty".into()));
        }
        Ok(Self::Controller {
            // All retries belong to this session's deadline and policy; the
            // pool must not retry TLS/SASL failures internally.
            pool: Box::new(ConnectionPool::with_retry_config(
                builder.build()?,
                ConnectionRetryConfig::builder().max_retries(0).build(),
            )),
            bootstrap,
            timeout,
            identity: Mutex::new(None),
            brokers: Mutex::new(Vec::new()),
        })
    }

    async fn discover(&self) -> Result<Cluster> {
        let Self::Controller {
            pool,
            bootstrap,
            identity,
            ..
        } = self
        else {
            return Err(Error::Config("expected controller session".into()));
        };
        let bootstrap = identity
            .lock()
            .map_err(|_| Error::Config("controller identity lock poisoned".into()))?
            .as_ref()
            .map_or_else(|| bootstrap.clone(), |(_, addresses)| addresses.clone());
        let mut last = None;
        let mut attempts = bootstrap.iter().map(|address| async {
                let connection = pool.get_connection(address).await?;
                let version = connection.negotiate_api_version(ApiKey::DescribeCluster, 1, 1).await
                    .ok_or_else(|| Error::Unsupported("controller bootstrap requires DescribeCluster v1+ (Kafka 3.7+); broker Metadata fallback is disabled".into()))?;
                let bytes = connection.send_request(ApiKey::DescribeCluster, version, |buf| {
                    buf.put_u8(0); // include_cluster_authorized_operations
                    buf.put_i8(2); // CONTROLLER endpoint type
                    buf.put_u8(0); // tagged fields
                    Ok(())
                }).await?;
                drop(connection);
                decode_cluster(bytes)
            }).collect::<FuturesUnordered<_>>();
        while let Some(result) = attempts.next().await {
            match result {
                Ok(cluster) => {
                    self.bind_cluster(&cluster)?;
                    return Ok(cluster);
                }
                Err(
                    error @ Error::Krafka(
                        krafka::KrafkaError::Auth { .. } | krafka::KrafkaError::Config { .. },
                    ),
                ) => return Err(error),
                Err(error) => last = Some(error),
            }
        }
        Err(last.unwrap_or_else(|| Error::Config("no controller endpoints".into())))
    }

    fn bind_cluster(&self, cluster: &Cluster) -> Result<()> {
        let Self::Controller { identity, .. } = self else {
            return Ok(());
        };
        let mut identity = identity
            .lock()
            .map_err(|_| Error::Config("controller identity lock poisoned".into()))?;
        if let Some((expected, _)) = identity.as_ref()
            && expected != &cluster.id
        {
            return Err(Error::Config(
                "controller endpoint changed Kafka cluster identity; refusing request".into(),
            ));
        }
        *identity = Some((
            cluster.id.clone(),
            cluster
                .nodes
                .iter()
                .map(|(_, address)| address.clone())
                .collect(),
        ));
        drop(identity);
        Ok(())
    }

    pub(crate) fn set_broker_membership(&self, membership: Vec<(i32, String)>) -> Result<()> {
        let Self::Controller { brokers, .. } = self else {
            return Err(Error::Config("expected controller session".into()));
        };
        *brokers
            .lock()
            .map_err(|_| Error::Config("broker membership lock poisoned".into()))? = membership;
        Ok(())
    }

    pub(crate) fn broker_membership(&self) -> Result<Vec<(i32, String)>> {
        let Self::Controller { brokers, .. } = self else {
            return Err(Error::Config("expected controller session".into()));
        };
        Ok(brokers
            .lock()
            .map_err(|_| Error::Config("broker membership lock poisoned".into()))?
            .clone())
    }

    pub(crate) async fn cluster_id(&self) -> Result<String> {
        match self {
            Self::Broker(client) => Ok(client.describe_cluster().await?.cluster_id),
            Self::Controller { .. } => {
                Ok(self.retry("DescribeCluster", || self.discover()).await?.id)
            }
        }
    }

    pub(crate) async fn get_controller_connection(&self) -> Result<Arc<BrokerConnection>> {
        match self {
            Self::Broker(client) => Ok(client.get_controller_connection().await?),
            Self::Controller { pool, .. } => {
                let cluster = self.discover().await?;
                let (_, address) = cluster
                    .nodes
                    .iter()
                    .find(|(id, _)| *id == cluster.leader)
                    .ok_or_else(|| {
                        Error::Config(
                            "active controller was not returned by DescribeCluster".into(),
                        )
                    })?;
                let connection = pool.get_connection(address).await?;
                // Validate the exact TCP connection used for the mutation too:
                // discovery and pool acquisition may straddle a reconnect.
                let version = connection
                    .negotiate_api_version(ApiKey::DescribeCluster, 1, 1)
                    .await
                    .ok_or_else(|| {
                        Error::Unsupported("controller requires DescribeCluster v1".into())
                    })?;
                let bytes = connection
                    .send_request(ApiKey::DescribeCluster, version, |buf| {
                        buf.put_u8(0);
                        buf.put_i8(2);
                        buf.put_u8(0);
                        Ok(())
                    })
                    .await?;
                self.bind_cluster(&decode_cluster(bytes)?)?;
                Ok(connection)
            }
        }
    }
}

fn decode_cluster(mut bytes: Bytes) -> Result<Cluster> {
    require(&bytes, 6)?;
    bytes.advance(4);
    let error = bytes.get_i16();
    let message = decode_nullable_compact_string(&mut bytes)?;
    if error != 0 {
        return Err(Error::Krafka(krafka::KrafkaError::broker(
            krafka::error::ErrorCode::from_i16(error),
            message.unwrap_or_else(|| {
                format!("controller DescribeCluster failed with error code {error}")
            }),
        )));
    }
    require(&bytes, 1)?;
    if bytes.get_i8() != 2 {
        return Err(Error::Unsupported(
            "DescribeCluster did not return controller endpoints".into(),
        ));
    }
    let id = decode_compact_string(&mut bytes)?;
    require(&bytes, 4)?;
    let leader = bytes.get_i32();
    let count = decode_compact_len(&mut bytes)?;
    if count == 0 {
        return Err(Error::Config(
            "DescribeCluster returned no controller endpoints".into(),
        ));
    }
    let mut nodes = Vec::new();
    for _ in 0..count {
        require(&bytes, 4)?;
        let node = bytes.get_i32();
        let host = decode_compact_string(&mut bytes)?;
        require(&bytes, 4)?;
        let port = bytes.get_i32();
        if host.is_empty() || u16::try_from(port).ok().is_none_or(|p| p == 0) {
            return Err(Error::Config(
                "DescribeCluster returned an invalid controller address".into(),
            ));
        }
        let _rack = decode_nullable_compact_string(&mut bytes)?;
        skip_tagged_fields(&mut bytes)?;
        let address = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        nodes.push((node, address));
    }
    require(&bytes, 4)?;
    bytes.advance(4);
    skip_tagged_fields(&mut bytes)?;
    if !nodes.iter().any(|(node, _)| *node == leader) {
        return Err(Error::Krafka(krafka::KrafkaError::broker(
            krafka::error::ErrorCode::NotController,
            "no active controller was returned",
        )));
    }
    Ok(Cluster { id, leader, nodes })
}

fn retryable(error: &Error) -> bool {
    match error {
        Error::Krafka(krafka::KrafkaError::Network(error)) => !matches!(
            error.kind(),
            std::io::ErrorKind::InvalidInput
                | std::io::ErrorKind::InvalidData
                | std::io::ErrorKind::PermissionDenied
        ),
        Error::Krafka(krafka::KrafkaError::Timeout { .. }) => true,
        Error::Krafka(krafka::KrafkaError::Broker { code, .. }) => {
            matches!(code.to_i16(), 5 | 6 | 7 | 41 | 74 | 75)
        }
        _ => false,
    }
}

fn require(bytes: &Bytes, size: usize) -> Result<()> {
    if bytes.remaining() < size {
        Err(Error::Config(
            "truncated controller DescribeCluster response".into(),
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn changed_cluster_on_write_connection_blocks_mutation() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let address = listener.local_addr().expect("address");
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .expect("timeout");
            let mut discovery = 0;
            for key in [18, 60, 60] {
                let mut size = [0; 4];
                socket.read_exact(&mut size).expect("size");
                let mut request =
                    vec![0; usize::try_from(i32::from_be_bytes(size)).expect("length")];
                socket.read_exact(&mut request).expect("request");
                assert_eq!(i16::from_be_bytes([request[0], request[1]]), key);
                let mut out = bytes::BytesMut::new();
                out.extend_from_slice(&request[4..8]);
                if key == 18 {
                    out.put_i16(0);
                    out.put_u8(3);
                    for (api, version) in [(60, 1), (64, 0)] {
                        out.put_i16(api);
                        out.put_i16(version);
                        out.put_i16(version);
                        out.put_u8(0);
                    }
                    out.put_i32(0);
                    out.put_u8(0);
                } else {
                    out.put_u8(0);
                    let mut body = response(2, "127.0.0.1", 1).to_vec();
                    let at = body.len() - 11;
                    body[at..at + 4].copy_from_slice(&i32::from(address.port()).to_be_bytes());
                    discovery += 1;
                    if discovery == 2 {
                        let at = body
                            .windows(7)
                            .position(|s| s == b"cluster")
                            .expect("cluster ID");
                        body[at..at + 7].copy_from_slice(b"foreign");
                    }
                    out.extend_from_slice(&body);
                }
                socket
                    .write_all(&i32::try_from(out.len()).expect("length").to_be_bytes())
                    .expect("size");
                socket.write_all(&out).expect("response");
            }
            let mut byte = [0];
            match socket.read(&mut byte) {
                Ok(0) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                result => panic!("unexpected mutation after identity change: {result:?}"),
            }
        });
        let session = Session::connect(&address.to_string(), true, Duration::from_secs(3), None)
            .await
            .expect("session");
        let error = session
            .request(ApiKey::UnregisterBroker, 0, 0, |b, _| {
                b.put_i32(6);
                b.put_u8(0);
                Ok(())
            })
            .await
            .expect_err("foreign cluster must block mutation");
        assert!(error.to_string().contains("changed Kafka cluster identity"));
        drop(session);
        server.join().expect("mock");
    }
    #[tokio::test]
    async fn authentication_and_tls_failures_open_only_one_connection() {
        use std::io::{Read, Write};
        for protocol in ["SASL_PLAINTEXT", "SSL"] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
            let address = listener.local_addr().expect("address");
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().expect("accept");
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .expect("read timeout");
                if protocol == "SSL" {
                    let mut hello = [0; 2048];
                    assert!(socket.read(&mut hello).expect("TLS client hello") > 0);
                    socket
                        .write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n")
                        .expect("invalid TLS peer");
                } else {
                    let mut size = [0; 4];
                    socket.read_exact(&mut size).expect("SASL size");
                    let mut request =
                        vec![0; usize::try_from(i32::from_be_bytes(size)).expect("size")];
                    socket.read_exact(&mut request).expect("SASL handshake");
                    assert_eq!(i16::from_be_bytes([request[0], request[1]]), 17);
                    let mut response = bytes::BytesMut::new();
                    response.extend_from_slice(&request[4..8]);
                    response.put_i16(33);
                    response.put_i32(0);
                    socket
                        .write_all(&i32::try_from(response.len()).expect("length").to_be_bytes())
                        .expect("size");
                    socket.write_all(&response).expect("SASL rejection");
                }
                drop(socket);
                listener.set_nonblocking(true).expect("nonblocking");
                let until = std::time::Instant::now() + Duration::from_millis(400);
                let mut count = 1;
                while std::time::Instant::now() < until {
                    if listener.accept().is_ok() {
                        count += 1;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                count
            });
            let mut properties = tempfile::NamedTempFile::new().expect("properties");
            writeln!(properties, "security.protocol={protocol}\nsasl.mechanism=PLAIN\nsasl.username=alice\nsasl.password=secret-marker").expect("properties");
            let session = Session::connect(
                &address.to_string(),
                true,
                Duration::from_secs(2),
                Some(properties.path()),
            )
            .await
            .expect("session");
            let error = session
                .cluster_id()
                .await
                .expect_err("authentication rejection");
            drop(session);
            assert!(
                matches!(error, Error::Krafka(krafka::KrafkaError::Auth { .. })),
                "{error}"
            );
            assert!(!error.to_string().contains("secret-marker"));
            assert_eq!(
                server.join().expect("server"),
                1,
                "{protocol} must not reconnect"
            );
        }
    }

    #[tokio::test]
    async fn request_rediscovers_and_replays_after_not_controller() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let address = listener.local_addr().expect("address");
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .expect("read timeout");
            let mut previous_mutation = None;
            for key in [18, 60, 60, 64, 60, 60, 64] {
                let mut size = [0; 4];
                socket.read_exact(&mut size).expect("frame length");
                let mut request =
                    vec![0; usize::try_from(i32::from_be_bytes(size)).expect("length")];
                socket.read_exact(&mut request).expect("frame");
                assert_eq!(
                    i16::from_be_bytes([request[0], request[1]]),
                    key,
                    "unexpected API, especially Metadata"
                );
                let mut out = bytes::BytesMut::new();
                out.extend_from_slice(&request[4..8]);
                if key != 18 {
                    out.put_u8(0);
                }
                match key {
                    18 => {
                        out.put_i16(0);
                        out.put_u8(3);
                        for (api, max) in [(60, 1), (64, 0)] {
                            out.put_i16(api);
                            out.put_i16(max);
                            out.put_i16(max);
                            out.put_u8(0);
                        }
                        out.put_i32(0);
                        out.put_u8(0);
                    }
                    60 => {
                        let mut body = response(2, "127.0.0.1", 1).to_vec();
                        let at = body.len() - 11;
                        body[at..at + 4].copy_from_slice(&i32::from(address.port()).to_be_bytes());
                        out.extend_from_slice(&body);
                    }
                    _ => {
                        let body = request[8..].to_vec();
                        let code = if let Some(first) = &previous_mutation {
                            assert_eq!(&body, first, "retry must preserve the encoded request");
                            0
                        } else {
                            previous_mutation = Some(body);
                            41
                        };
                        out.put_i32(0);
                        out.put_i16(code);
                        out.put_u8(0);
                        out.put_u8(0);
                    }
                }
                socket
                    .write_all(
                        &i32::try_from(out.len())
                            .expect("short response")
                            .to_be_bytes(),
                    )
                    .expect("size");
                socket.write_all(&out).expect("response");
            }
        });
        let session = Session::connect(&address.to_string(), true, Duration::from_secs(3), None)
            .await
            .expect("session");
        let (_, bytes) = session
            .request(ApiKey::UnregisterBroker, 0, 0, |b, _| {
                b.put_i32(6);
                b.put_u8(0);
                Ok(())
            })
            .await
            .expect("retried mutation");
        drop(session);
        assert_eq!(&bytes[4..6], &[0, 0]);
        server.join().expect("mock server");
    }

    #[tokio::test]
    async fn retries_share_a_deadline_and_auth_fails_immediately() {
        let session = Session::connect("127.0.0.1:1", true, Duration::from_millis(250), None)
            .await
            .expect("session");
        let calls = std::cell::Cell::new(0);
        let start = std::time::Instant::now();
        let result: Result<()> = session
            .retry("test", || async {
                calls.set(calls.get() + 1);
                Err(Error::Krafka(krafka::KrafkaError::broker(
                    krafka::error::ErrorCode::NotController,
                    "moved",
                )))
            })
            .await;
        assert!(matches!(
            result,
            Err(Error::Krafka(krafka::KrafkaError::Timeout { .. }))
        ));
        assert!(calls.get() >= 2);
        assert!(start.elapsed() < Duration::from_secs(1));
        calls.set(0);
        let result: Result<()> = session
            .retry("auth", || async {
                calls.set(calls.get() + 1);
                Err(Error::Krafka(krafka::KrafkaError::auth("denied")))
            })
            .await;
        drop(session);
        assert!(result.is_err());
        assert_eq!(calls.get(), 1);
    }

    fn response(endpoint: i8, host: &str, count: u8) -> Bytes {
        let mut b = bytes::BytesMut::new();
        b.put_i32(0);
        b.put_i16(0);
        b.put_u8(0); // null error
        b.put_i8(endpoint);
        b.put_u8(8);
        b.extend_from_slice(b"cluster");
        b.put_i32(1);
        b.put_u8(count + 1);
        if count != 0 {
            b.put_i32(1);
            b.put_u8(u8::try_from(host.len() + 1).expect("short test host"));
            b.extend_from_slice(host.as_bytes());
            b.put_i32(9093);
            b.put_u8(0); // rack
            b.put_u8(0); // node tags
        }
        b.put_i32(i32::MIN);
        b.put_u8(0);
        b.freeze()
    }
    #[test]
    fn truncated_cluster_responses_return_errors() {
        let bytes = response(2, "localhost", 1);
        for length in 0..bytes.len() {
            assert!(
                decode_cluster(bytes.slice(..length)).is_err(),
                "prefix length {length}"
            );
        }
        assert!(decode_cluster(bytes).is_ok());
    }
    #[test]
    fn rejects_broker_endpoints_and_empty_nodes() {
        assert!(decode_cluster(response(1, "localhost", 1)).is_err());
        assert!(decode_cluster(response(2, "localhost", 0)).is_err());
    }
    #[test]
    fn brackets_ipv6_controller_addresses() {
        let cluster = decode_cluster(response(2, "::1", 1)).expect("valid IPv6 response");
        assert_eq!(cluster.nodes, [(1, "[::1]:9093".into())]);
        assert_eq!(cluster.id, "cluster");
        assert_eq!(cluster.leader, 1);
    }
    #[test]
    fn propagates_controller_protocol_error() {
        let mut b = bytes::BytesMut::new();
        b.put_i32(0);
        b.put_i16(114);
        b.put_u8(5);
        b.extend_from_slice(b"oops");
        let error = decode_cluster(b.freeze()).err().expect("protocol error");
        assert!(error.to_string().contains("oops"));
    }

    #[tokio::test]
    async fn old_controller_fails_without_metadata_fallback() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let address = listener.local_addr().expect("address").to_string();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .expect("read timeout");
            let mut length = [0; 4];
            socket.read_exact(&mut length).expect("request length");
            let mut request =
                vec![0; usize::try_from(i32::from_be_bytes(length)).expect("positive length")];
            socket.read_exact(&mut request).expect("request body");
            assert_eq!(
                i16::from_be_bytes([request[0], request[1]]),
                18,
                "only ApiVersions is allowed"
            );
            // ApiVersions v3+ response: only DescribeCluster v0 is advertised.
            let mut response = bytes::BytesMut::new();
            response.extend_from_slice(&request[4..8]);
            response.put_i16(0);
            response.put_u8(2);
            response.put_i16(60);
            response.put_i16(0);
            response.put_i16(0);
            response.put_u8(0);
            response.put_i32(0);
            response.put_u8(0);
            socket
                .write_all(
                    &i32::try_from(response.len())
                        .expect("short response")
                        .to_be_bytes(),
                )
                .expect("response length");
            socket.write_all(&response).expect("response");
            // Any subsequent API, especially Metadata, violates this bootstrap.
            let mut next = [0; 4];
            match socket.read(&mut next) {
                Ok(0) | Err(_) => {}
                Ok(_) => panic!("unexpected request after unsupported DescribeCluster version"),
            }
        });
        let session = Session::connect(&address, true, Duration::from_secs(2), None)
            .await
            .expect("session config");
        let error = session.cluster_id().await.expect_err("old controller");
        assert!(matches!(error, Error::Unsupported(_)), "{error}");
        assert!(error.to_string().contains("DescribeCluster v1"));
        drop(session);
        server.join().expect("mock controller");
    }
}
