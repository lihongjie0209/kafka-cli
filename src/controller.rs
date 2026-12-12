//! Direct controller listener sessions. Discovery uses `DescribeCluster` v1 with
//! `endpoint_type=CONTROLLER`, never the broker-only `Metadata` API.
use std::{path::Path, sync::Arc, time::Duration};

use crate::{
    commands::{
        decode_compact_len, decode_compact_string, decode_nullable_compact_string,
        skip_tagged_fields,
    },
    config,
    error::{Error, Result},
};
use bytes::{Buf, BufMut, Bytes};
use krafka::{
    admin::AdminClient,
    network::{BrokerConnection, ConnectionConfig, ConnectionPool},
    protocol::ApiKey,
};

pub enum Session {
    Broker(Box<AdminClient>),
    Controller {
        pool: Box<ConnectionPool>,
        bootstrap: Vec<String>,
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
        encode: impl FnOnce(&mut bytes::BytesMut, i16) -> krafka::error::Result<()>,
    ) -> Result<(i16, Bytes)> {
        let connection = self.get_controller_connection().await?;
        let version = connection
            .negotiate_api_version(key, max, min)
            .await
            .ok_or_else(|| {
                Error::Unsupported(format!("controller does not advertise {key:?} v{min}+"))
            })?;
        let bytes = connection
            .send_request(key, version, |buffer| encode(buffer, version))
            .await?;
        drop(connection);
        Ok((version, bytes))
    }

    pub(crate) async fn endpoints(&self) -> Result<Vec<(i32, String)>> {
        Ok(self.discover().await?.nodes)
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
            pool: Box::new(ConnectionPool::new(builder.build()?)),
            bootstrap,
        })
    }

    async fn discover(&self) -> Result<Cluster> {
        let Self::Controller { pool, bootstrap } = self else {
            return Err(Error::Config("expected controller session".into()));
        };
        let mut last = None;
        for address in bootstrap {
            let result = async {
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
            }.await;
            match result {
                Ok(cluster) => return Ok(cluster),
                Err(error) => last = Some(error),
            }
        }
        Err(last.unwrap_or_else(|| Error::Config("no controller endpoints".into())))
    }

    pub(crate) async fn cluster_id(&self) -> Result<String> {
        match self {
            Self::Broker(client) => Ok(client.describe_cluster().await?.cluster_id),
            Self::Controller { .. } => Ok(self.discover().await?.id),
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
                Ok(pool.get_connection(address).await?)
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
        return Err(Error::Config(message.unwrap_or_else(|| {
            format!("controller DescribeCluster failed with error code {error}")
        })));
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
    Ok(Cluster { id, leader, nodes })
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
