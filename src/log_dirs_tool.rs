//! Log directory query preserving directory rows and protocol failures.
use crate::error::{Error, Result};
use krafka::protocol::{
    ApiKey, DescribableLogDirTopic, DescribeLogDirsRequest, DescribeLogDirsResponse,
    DescribeLogDirsResult, VersionedDecode, VersionedEncode, versions,
};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct LogDirRow {
    pub broker: i32,
    pub log_dir: String,
    pub error: Option<String>,
    pub total_bytes: i64,
    pub usable_bytes: i64,
    pub topic: Option<String>,
    pub partition: Option<i32>,
    pub size: Option<i64>,
    pub offset_lag: Option<i64>,
    pub is_future: Option<bool>,
}

fn append_directory(rows: &mut Vec<LogDirRow>, broker: i32, directory: DescribeLogDirsResult) {
    let base = LogDirRow {
        broker,
        log_dir: directory.log_dir,
        error: (!directory.error_code.is_ok()).then(|| format!("{:?}", directory.error_code)),
        total_bytes: directory.total_bytes,
        usable_bytes: directory.usable_bytes,
        topic: None,
        partition: None,
        size: None,
        offset_lag: None,
        is_future: None,
    };
    let start = rows.len();
    for topic in directory.topics {
        for partition in topic.partitions {
            rows.push(LogDirRow {
                topic: Some(topic.name.clone()),
                partition: Some(partition.partition_index),
                size: Some(partition.partition_size),
                offset_lag: Some(partition.offset_lag),
                is_future: Some(partition.is_future_key),
                ..base.clone()
            });
        }
    }
    if rows.len() == start {
        rows.push(base);
    }
}

pub async fn describe(
    client: &krafka::admin::AdminClient,
    broker_filter: &[i32],
    topics: Option<Vec<DescribableLogDirTopic>>,
) -> Result<Vec<LogDirRow>> {
    let cluster = client.describe_cluster().await?;
    if let Some(unknown) = broker_filter
        .iter()
        .find(|id| !cluster.brokers.iter().any(|b| b.broker_id == **id))
    {
        return Err(Error::Usage(format!(
            "broker {unknown} is not in cluster metadata"
        )));
    }
    let request = topics.map_or_else(
        DescribeLogDirsRequest::all,
        DescribeLogDirsRequest::for_topics,
    );
    let mut rows = Vec::new();
    for broker in cluster
        .brokers
        .iter()
        .filter(|b| broker_filter.is_empty() || broker_filter.contains(&b.broker_id))
    {
        let address = if broker.host.contains(':') {
            format!("[{}]:{}", broker.host, broker.port)
        } else {
            format!("{}:{}", broker.host, broker.port)
        };
        let connection = client
            .pool()
            .get_connection_by_id(broker.broker_id, &address)
            .await?;
        let version = connection
            .negotiate_api_version(
                ApiKey::DescribeLogDirs,
                versions::DESCRIBE_LOG_DIRS_MAX,
                versions::DESCRIBE_LOG_DIRS_MIN,
            )
            .await
            .ok_or_else(|| Error::Unsupported("broker does not support DescribeLogDirs".into()))?;
        // The SDK convenience method logs and skips transport/decode/top-level
        // failures. A direct negotiated request keeps these failures observable.
        let mut bytes = connection
            .send_request(ApiKey::DescribeLogDirs, version, |buffer| {
                request.encode_versioned(version, buffer)
            })
            .await?;
        drop(connection);
        let response = DescribeLogDirsResponse::decode_versioned(version, &mut bytes)?;
        if !bytes.is_empty() {
            return Err(Error::Config(
                "trailing DescribeLogDirs response bytes".into(),
            ));
        }
        if !response.error_code.is_ok() {
            return Err(krafka::KrafkaError::broker(
                response.error_code,
                format!("DescribeLogDirs failed on broker {}", broker.broker_id),
            )
            .into());
        }
        if response.results.is_empty() && version < 3 {
            return Err(krafka::KrafkaError::broker(
                krafka::error::ErrorCode::ClusterAuthorizationFailed,
                "legacy DescribeLogDirs returned no directory results",
            )
            .into());
        }
        for directory in response.results {
            append_directory(&mut rows, broker.broker_id, directory);
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use krafka::{
        error::ErrorCode,
        protocol::{DescribeLogDirsPartition, DescribeLogDirsTopic},
    };

    #[test]
    fn empty_and_failed_directories_remain_visible_without_fake_partition_zero() {
        let mut rows = Vec::new();
        for error_code in [ErrorCode::None, ErrorCode::KafkaStorageException] {
            append_directory(
                &mut rows,
                1,
                DescribeLogDirsResult {
                    error_code,
                    log_dir: "directory".into(),
                    topics: Vec::new(),
                    total_bytes: 100,
                    usable_bytes: 70,
                },
            );
        }
        assert_eq!(rows.len(), 2);
        assert!(rows[0].error.is_none());
        assert!(
            rows[1]
                .error
                .as_ref()
                .is_some_and(|error| error.contains("KafkaStorageException"))
        );
        for row in rows {
            let value = serde_json::to_value(row).expect("json");
            assert!(value["topic"].is_null() && value["partition"].is_null());
            assert_eq!(value["usable_bytes"], 70);
        }
    }

    #[test]
    fn partition_rows_keep_the_existing_nonempty_json_shape() {
        let mut rows = Vec::new();
        append_directory(
            &mut rows,
            2,
            DescribeLogDirsResult {
                error_code: ErrorCode::None,
                log_dir: "directory".into(),
                total_bytes: 100,
                usable_bytes: 70,
                topics: vec![DescribeLogDirsTopic {
                    name: "data".into(),
                    partitions: vec![DescribeLogDirsPartition {
                        partition_index: 3,
                        partition_size: 42,
                        offset_lag: 0,
                        is_future_key: false,
                    }],
                }],
            },
        );
        assert_eq!(rows.len(), 1);
        let value = serde_json::to_value(&rows[0]).expect("json");
        assert_eq!(value["topic"], "data");
        assert_eq!(value["partition"], 3);
        assert_eq!(value["size"], 42);
        assert_eq!(value["is_future"], false);
    }
}
