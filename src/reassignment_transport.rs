//! Route reassignment control APIs independently from explicitly supplied broker data.
use super::{MutationRow, ReassignmentFile, duration_ms, reassignment_result_rows};
use crate::{
    controller::Session,
    error::{Error, Result},
};
use krafka::protocol::{
    AlterConfigOp, AlterableConfig, ApiKey, IncrementalAlterConfigsRequest,
    IncrementalAlterConfigsResource, ReassignableTopic, VersionedDecode, VersionedEncode, versions,
};
use std::{collections::BTreeSet, time::Duration};

pub(super) async fn metadata(
    client: &krafka::admin::AdminClient,
    controller: Option<&Session>,
) -> Result<krafka::protocol::MetadataResponse> {
    let (expected, brokers) = if let Some(controller) = controller {
        (
            controller.cluster_id().await?,
            controller.broker_membership()?,
        )
    } else {
        let cluster = client.describe_cluster().await?;
        (
            cluster.cluster_id,
            cluster
                .brokers
                .into_iter()
                .map(|b| (b.broker_id, broker_address(&b.host, b.port)))
                .collect(),
        )
    };
    let mut last = None;
    for (broker_id, address) in &brokers {
        let result = async {
            let connection = client
                .pool()
                .get_connection_by_id(*broker_id, address)
                .await?;
            let request = krafka::protocol::MetadataRequest::all_topics();
            let version = connection
                .negotiate_api_version(ApiKey::Metadata, 8, 2)
                .await
                .ok_or_else(|| {
                    Error::Unsupported(
                        "broker must support cluster identity in Metadata v2+".into(),
                    )
                })?;
            let mut bytes = connection
                .send_request(ApiKey::Metadata, version, |b| {
                    request.encode_versioned(version, b)
                })
                .await?;
            drop(connection);
            let response =
                krafka::protocol::MetadataResponse::decode_versioned(version, &mut bytes)?;
            if !response.error_code.is_ok() {
                return Err(Error::Krafka(krafka::KrafkaError::broker(
                    response.error_code,
                    "broker metadata failed",
                )));
            }
            if response.cluster_id.as_deref() != Some(expected.as_str()) {
                return Err(Error::Config(
                    "broker endpoint changed Kafka cluster identity; refusing reassignment".into(),
                ));
            }
            Ok(response)
        }
        .await;
        match result {
            Ok(response) => return Ok(response),
            Err(
                error @ (Error::Config(_)
                | Error::Krafka(
                    krafka::KrafkaError::Auth { .. } | krafka::KrafkaError::Config { .. },
                )),
            ) => return Err(error),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| Error::Config("no verified broker endpoints".into())))
}

pub(super) fn broker_address(host: &str, port: i32) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

pub(super) fn replicas(
    metadata: &krafka::protocol::MetadataResponse,
) -> std::collections::BTreeMap<(String, i32), Vec<i32>> {
    metadata
        .topics
        .iter()
        .flat_map(|topic| {
            topic.partitions.iter().filter_map(|p| {
                topic
                    .name
                    .as_ref()
                    .map(|name| ((name.clone(), p.partition_index), p.replica_nodes.clone()))
            })
        })
        .collect()
}

pub(super) async fn check_connection(
    connection: &krafka::network::BrokerConnection,
    controller: &Session,
) -> Result<()> {
    let expected = controller.cluster_id().await?;
    let request = krafka::protocol::MetadataRequest::all_topics();
    let version = connection
        .negotiate_api_version(ApiKey::Metadata, 8, 2)
        .await
        .ok_or_else(|| Error::Unsupported("broker requires Metadata v2+".into()))?;
    let mut bytes = connection
        .send_request(ApiKey::Metadata, version, |b| {
            request.encode_versioned(version, b)
        })
        .await?;
    let response = krafka::protocol::MetadataResponse::decode_versioned(version, &mut bytes)?;
    if response.cluster_id.as_deref() != Some(expected.as_str()) {
        return Err(Error::Config(
            "broker connection changed Kafka cluster identity; refusing request".into(),
        ));
    }
    Ok(())
}

pub(super) async fn set_throttles(
    client: &krafka::admin::AdminClient,
    controller: &Session,
    plan: &ReassignmentFile,
    running: &[OngoingTopicReassignment],
    inter_broker: Option<u64>,
    log_dirs: Option<u64>,
) -> Result<()> {
    if inter_broker.is_none() && log_dirs.is_none() {
        return Ok(());
    }
    let current = replicas(&Box::pin(metadata(client, Some(controller))).await?);
    let moves = super::reassignment_move_map(plan, running, &current)?;
    let mut resources = Vec::new();
    let resource = |resource_type, resource_name, values: Vec<(&str, String)>| {
        IncrementalAlterConfigsResource {
            resource_type,
            resource_name,
            configs: values
                .into_iter()
                .map(|(name, value)| AlterableConfig {
                    name: name.into(),
                    config_operation: AlterConfigOp::Set,
                    value: Some(value),
                })
                .collect(),
        }
    };
    if let Some(rate) = inter_broker {
        let rate = super::checked_throttle(rate, "--throttle")?;
        let mut topics =
            std::collections::BTreeMap::<String, (BTreeSet<String>, BTreeSet<String>)>::new();
        let mut brokers = BTreeSet::new();
        for ((topic, partition), movement) in moves {
            let values = topics.entry(topic).or_default();
            for broker in movement.sources {
                values.0.insert(format!("{partition}:{broker}"));
                brokers.insert(broker);
            }
            for broker in movement.destinations {
                values.1.insert(format!("{partition}:{broker}"));
                brokers.insert(broker);
            }
        }
        for (topic, (leaders, followers)) in topics {
            resources.push(resource(
                krafka::protocol::ConfigResourceType::Topic,
                topic,
                vec![
                    (
                        "leader.replication.throttled.replicas",
                        leaders.into_iter().collect::<Vec<_>>().join(","),
                    ),
                    (
                        "follower.replication.throttled.replicas",
                        followers.into_iter().collect::<Vec<_>>().join(","),
                    ),
                ],
            ));
        }
        for broker in brokers {
            resources.push(resource(
                krafka::protocol::ConfigResourceType::Broker,
                broker.to_string(),
                vec![
                    ("leader.replication.throttled.rate", rate.clone()),
                    ("follower.replication.throttled.rate", rate.clone()),
                ],
            ));
        }
    }
    if let Some(rate) = log_dirs {
        let rate = super::checked_throttle(rate, "--replica-alter-log-dirs-throttle")?;
        for broker in super::broker_log_dir_plan(plan).keys() {
            resources.push(resource(
                krafka::protocol::ConfigResourceType::Broker,
                broker.to_string(),
                vec![(
                    "replica.alter.log.dirs.io.max.bytes.per.second",
                    rate.clone(),
                )],
            ));
        }
    }
    alter_configs(controller, resources).await
}

async fn alter_configs(
    controller: &Session,
    resources: Vec<IncrementalAlterConfigsResource>,
) -> Result<()> {
    let request = IncrementalAlterConfigsRequest {
        resources,
        validate_only: false,
    };
    let (version, mut bytes) = controller
        .request(
            ApiKey::IncrementalAlterConfigs,
            versions::INCREMENTAL_ALTER_CONFIGS_MAX,
            versions::INCREMENTAL_ALTER_CONFIGS_MIN,
            |b, v| request.encode_versioned(v, b),
        )
        .await?;
    let response =
        krafka::protocol::IncrementalAlterConfigsResponse::decode_versioned(version, &mut bytes)?;
    for result in response.results {
        if !result.error_code.is_ok() {
            return Err(Error::Krafka(krafka::KrafkaError::broker(
                result.error_code,
                result.error_message.unwrap_or_else(|| {
                    format!("config alteration failed for {}", result.resource_name)
                }),
            )));
        }
    }
    Ok(())
}

pub(super) async fn log_dirs_pending(
    client: &krafka::admin::AdminClient,
    controller: &Session,
    targets: &std::collections::BTreeMap<(&str, i32, i32), &str>,
) -> Result<BTreeSet<(String, i32)>> {
    let metadata = Box::pin(metadata(client, Some(controller))).await?;
    let mut achieved = BTreeSet::new();
    let mut future = BTreeSet::new();
    let broker_ids = targets
        .keys()
        .map(|(_, _, broker)| *broker)
        .collect::<BTreeSet<_>>();
    for broker_id in broker_ids {
        let broker = metadata
            .brokers
            .iter()
            .find(|b| b.node_id == broker_id)
            .ok_or_else(|| {
                Error::Usage(format!("broker {broker_id} not in verified membership"))
            })?;
        let address = if broker.host.contains(':') {
            format!("[{}]:{}", broker.host, broker.port)
        } else {
            format!("{}:{}", broker.host, broker.port)
        };
        let connection = client
            .pool()
            .get_connection_by_id(broker_id, &address)
            .await?;
        Box::pin(check_connection(&connection, controller)).await?;
        let request = krafka::protocol::DescribeLogDirsRequest::all();
        let mut bytes = connection
            .send_request(ApiKey::DescribeLogDirs, 1, |b| request.encode_v1(b))
            .await?;
        drop(connection);
        let response = krafka::protocol::DescribeLogDirsResponse::decode_v1(&mut bytes)?;
        for directory in response.results {
            for topic in &directory.topics {
                for partition in &topic.partitions {
                    let key = (topic.name.as_str(), partition.partition_index, broker_id);
                    if let Some(expected) = targets.get(&key) {
                        if partition.is_future_key {
                            future.insert((
                                topic.name.clone(),
                                partition.partition_index,
                                broker_id,
                            ));
                        }
                        if target_log_dir_complete(expected, &directory, partition) {
                            achieved.insert((
                                topic.name.clone(),
                                partition.partition_index,
                                broker_id,
                            ));
                        }
                    }
                }
            }
        }
    }
    Ok(targets
        .keys()
        .filter_map(|(topic, partition, broker)| {
            let key = ((*topic).to_owned(), *partition, *broker);
            (!achieved.contains(&key) || future.contains(&key))
                .then(|| ((*topic).to_owned(), *partition))
        })
        .collect())
}

fn target_log_dir_complete(
    expected: &str,
    directory: &krafka::protocol::DescribeLogDirsResult,
    partition: &krafka::protocol::DescribeLogDirsPartition,
) -> bool {
    directory.error_code.is_ok() && !partition.is_future_key && directory.log_dir == expected
}

pub(super) async fn clear_throttles(
    controller: Option<&Session>,
    config: &rdkafka::ClientConfig,
    timeout: Duration,
    plan: &ReassignmentFile,
    brokers: &BTreeSet<i32>,
) -> Result<()> {
    let Some(controller) = controller else {
        return super::clear_reassignment_throttles(config, timeout, plan, brokers);
    };
    // Named offline-broker config requests are sent directly to the controller:
    // librdkafka routes them to the stopped broker and cannot complete cleanup.
    let mut ids = brokers.clone();
    let mut topics = BTreeSet::new();
    for partition in &plan.partitions {
        ids.extend(&partition.replicas);
        topics.insert(partition.topic.clone());
    }
    let resource = |resource_type, resource_name, keys: &[&str]| IncrementalAlterConfigsResource {
        resource_type,
        resource_name,
        configs: keys
            .iter()
            .map(|name| AlterableConfig {
                name: (*name).into(),
                config_operation: AlterConfigOp::Delete,
                value: None,
            })
            .collect(),
    };
    let mut resources = topics
        .into_iter()
        .map(|name| {
            resource(
                krafka::protocol::ConfigResourceType::Topic,
                name,
                &[
                    "leader.replication.throttled.replicas",
                    "follower.replication.throttled.replicas",
                ],
            )
        })
        .collect::<Vec<_>>();
    resources.extend(ids.into_iter().map(|id| {
        resource(
            krafka::protocol::ConfigResourceType::Broker,
            id.to_string(),
            &[
                "leader.replication.throttled.rate",
                "follower.replication.throttled.rate",
                "replica.alter.log.dirs.io.max.bytes.per.second",
            ],
        )
    }));
    let request = IncrementalAlterConfigsRequest {
        resources,
        validate_only: false,
    };
    let (version, mut bytes) = controller
        .request(
            ApiKey::IncrementalAlterConfigs,
            versions::INCREMENTAL_ALTER_CONFIGS_MAX,
            versions::INCREMENTAL_ALTER_CONFIGS_MIN,
            |b, v| request.encode_versioned(v, b),
        )
        .await?;
    let response =
        krafka::protocol::IncrementalAlterConfigsResponse::decode_versioned(version, &mut bytes)?;
    for result in response.results {
        if !result.error_code.is_ok() {
            return Err(Error::Krafka(krafka::KrafkaError::broker(
                result.error_code,
                result.error_message.unwrap_or_else(|| {
                    format!("throttle cleanup failed for {}", result.resource_name)
                }),
            )));
        }
    }
    Ok(())
}
use krafka::protocol::{
    AlterPartitionReassignmentsRequest, AlterPartitionReassignmentsResponse,
    ListPartitionReassignmentsRequest, ListPartitionReassignmentsResponse,
    OngoingPartitionReassignment, OngoingTopicReassignment,
};

pub(super) async fn list(
    client: &krafka::admin::AdminClient,
    controller: Option<&Session>,
    timeout: Duration,
) -> Result<Vec<OngoingTopicReassignment>> {
    if let Some(controller) = controller {
        let request = ListPartitionReassignmentsRequest {
            timeout_ms: duration_ms(timeout)?,
            topics: None,
        };
        let (_, mut bytes) = controller
            .request(ApiKey::ListPartitionReassignments, 0, 0, |b, _| {
                request.encode_v0(b)
            })
            .await?;
        let response = ListPartitionReassignmentsResponse::decode_v0(&mut bytes)?;
        if !response.error_code.is_ok() {
            return Err(Error::Krafka(krafka::KrafkaError::broker(
                response.error_code,
                response
                    .error_message
                    .unwrap_or_else(|| "controller list reassignment failed".into()),
            )));
        }
        return Ok(response.topics);
    }
    Ok(client
        .list_partition_reassignments(None, timeout)
        .await?
        .into_iter()
        .map(|t| OngoingTopicReassignment {
            name: t.name,
            partitions: t
                .partitions
                .into_iter()
                .map(|p| OngoingPartitionReassignment {
                    partition_index: p.partition_index,
                    replicas: p.replicas,
                    adding_replicas: p.adding_replicas,
                    removing_replicas: p.removing_replicas,
                })
                .collect(),
        })
        .collect())
}

pub(super) async fn alter(
    client: &krafka::admin::AdminClient,
    controller: Option<&Session>,
    topics: Vec<ReassignableTopic>,
    timeout: Duration,
    status: &str,
) -> Result<Vec<MutationRow>> {
    if let Some(controller) = controller {
        let request = AlterPartitionReassignmentsRequest {
            timeout_ms: duration_ms(timeout)?,
            topics,
        };
        let (_, mut bytes) = controller
            .request(ApiKey::AlterPartitionReassignments, 0, 0, |b, _| {
                request.encode_v0(b)
            })
            .await?;
        let response = AlterPartitionReassignmentsResponse::decode_v0(&mut bytes)?;
        if !response.error_code.is_ok() {
            return Err(Error::Krafka(krafka::KrafkaError::broker(
                response.error_code,
                response
                    .error_message
                    .unwrap_or_else(|| "controller alter reassignment failed".into()),
            )));
        }
        return Ok(response
            .responses
            .into_iter()
            .flat_map(|t| {
                t.partitions.into_iter().map(move |p| MutationRow {
                    resource: format!("{}:{}", t.name, p.partition_index),
                    status: if p.error_code.is_ok() {
                        status
                    } else {
                        "FAILED"
                    }
                    .into(),
                    error: (!p.error_code.is_ok()).then(|| {
                        p.error_message
                            .unwrap_or_else(|| format!("{:?}", p.error_code))
                    }),
                })
            })
            .collect());
    }
    let result = client
        .alter_partition_reassignments(topics, timeout)
        .await?;
    Ok(reassignment_result_rows(&result, status))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_dir_completion_requires_actual_target_and_healthy_current_replica() {
        let mut directory = krafka::protocol::DescribeLogDirsResult {
            error_code: krafka::error::ErrorCode::None,
            log_dir: "/data/current".into(),
            topics: vec![],
            total_bytes: -1,
            usable_bytes: -1,
        };
        let mut partition = krafka::protocol::DescribeLogDirsPartition {
            partition_index: 0,
            partition_size: 0,
            offset_lag: 0,
            is_future_key: false,
        };
        assert!(
            !target_log_dir_complete("/data/target", &directory, &partition),
            "absence of future cannot prove completion"
        );
        directory.log_dir = "/data/target".into();
        assert!(target_log_dir_complete(
            "/data/target",
            &directory,
            &partition
        ));
        partition.is_future_key = true;
        assert!(!target_log_dir_complete(
            "/data/target",
            &directory,
            &partition
        ));
        partition.is_future_key = false;
        directory.error_code = krafka::error::ErrorCode::from_i16(56);
        assert!(!target_log_dir_complete(
            "/data/target",
            &directory,
            &partition
        ));
    }
}
