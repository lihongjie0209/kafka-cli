//! Explicit-limit topic describe using public API75 and complete cursor traversal.
use super::{
    PartitionSummary, TopicConfigSummary, TopicSelector, csv_numbers, decode_topic_id_bytes,
    is_nonzero_topic_id, topic_partition_matches, topic_pattern, validate_topic_id,
};
use crate::{
    cli::DescribeTopicArgs,
    config,
    error::{Error, Result},
    output::{self, OutputFormat},
};
use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
use krafka::{
    error::{ErrorCode, ProtocolErrorKind},
    network::BrokerConnection,
    protocol::{
        ApiKey, ConfigResourceType, DescribeConfigsRequest, DescribeConfigsResource,
        DescribeConfigsResponse, DescribeTopicPartitionsCursor, DescribeTopicPartitionsRequest,
        DescribeTopicPartitionsResponse, DescribeTopicPartitionsTopic, VersionedDecode,
        VersionedEncode, versions,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Duration,
};

#[derive(Default)]
struct TopicConfigs {
    effective: Vec<String>,
    overrides: Vec<String>,
    min_isr: Option<usize>,
}

struct Pages {
    requested: BTreeSet<String>,
    reported: BTreeSet<String>,
    topics: BTreeMap<String, DescribeTopicPartitionsTopic>,
    partitions: BTreeSet<(String, i32)>,
    cursor: Option<(String, i32)>,
    limit: usize,
    if_exists: bool,
}

impl Pages {
    fn new(names: &[String], limit: i32, if_exists: bool) -> Result<Self> {
        let limit = usize::try_from(limit)
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| Error::Usage("partition response limit must be positive".into()))?;
        Ok(Self {
            requested: names.iter().cloned().collect(),
            reported: BTreeSet::new(),
            topics: BTreeMap::new(),
            partitions: BTreeSet::new(),
            cursor: None,
            limit,
            if_exists,
        })
    }

    fn add_topic(&mut self, topic: DescribeTopicPartitionsTopic) -> Result<()> {
        let missing_allowed =
            self.if_exists && topic.error_code == ErrorCode::UnknownTopicOrPartition;
        if !(topic.error_code.is_ok() || missing_allowed) {
            return Err(krafka::KrafkaError::broker(
                topic.error_code,
                format!(
                    "DescribeTopicPartitions failed for {}",
                    topic.name.as_deref().unwrap_or("<unnamed topic>")
                ),
            )
            .into());
        }
        let name = topic.name.as_ref().ok_or_else(|| {
            Error::Config("DescribeTopicPartitions returned an unnamed topic".into())
        })?;
        if !self.requested.contains(name) {
            return Err(Error::Config(format!(
                "DescribeTopicPartitions returned unrequested topic {name}"
            )));
        }
        self.reported.insert(name.clone());
        if !topic.error_code.is_ok() {
            return Ok(());
        }
        for partition in &topic.partitions {
            if !partition.error_code.is_ok() {
                return Err(krafka::KrafkaError::broker(
                    partition.error_code,
                    format!(
                        "DescribeTopicPartitions failed for {name}-{}",
                        partition.partition_index
                    ),
                )
                .into());
            }
            if partition.partition_index < 0
                || !self
                    .partitions
                    .insert((name.clone(), partition.partition_index))
            {
                return Err(Error::Config(format!(
                    "invalid or duplicate DescribeTopicPartitions partition {name}-{}",
                    partition.partition_index
                )));
            }
        }
        if let Some(previous) = self.topics.get_mut(name) {
            if previous.topic_id != topic.topic_id || previous.is_internal != topic.is_internal {
                return Err(Error::Config(format!(
                    "topic identity changed during pagination for {name}"
                )));
            }
            previous.partitions.extend(topic.partitions);
        } else {
            self.topics.insert(name.clone(), topic);
        }
        Ok(())
    }

    fn add(
        &mut self,
        page: DescribeTopicPartitionsResponse,
    ) -> Result<Option<DescribeTopicPartitionsCursor>> {
        let count = page
            .topics
            .iter()
            .try_fold(0_usize, |sum, topic| {
                sum.checked_add(topic.partitions.len())
            })
            .ok_or_else(|| Error::Config("partition page count overflow".into()))?;
        if count > self.limit {
            return Err(Error::Config(
                "DescribeTopicPartitions exceeded the requested partition limit".into(),
            ));
        }
        for topic in page.topics {
            self.add_topic(topic)?;
        }
        if let Some(next) = &page.next_cursor {
            let key = (next.topic_name.clone(), next.partition_index);
            if count == 0
                || next.partition_index < 0
                || !self.requested.contains(&next.topic_name)
                || self
                    .cursor
                    .as_ref()
                    .is_some_and(|previous| key <= *previous)
            {
                return Err(Error::Config(
                    "DescribeTopicPartitions returned a non-advancing or invalid cursor".into(),
                ));
            }
            if let Some((name, last)) = self.partitions.last()
                && (key <= (name.clone(), *last)
                    || (name == &next.topic_name
                        && last.checked_add(1) != Some(next.partition_index)))
            {
                return Err(Error::Config(
                    "DescribeTopicPartitions cursor does not follow the returned partitions".into(),
                ));
            }
        }
        self.cursor = page
            .next_cursor
            .as_ref()
            .map(|cursor| (cursor.topic_name.clone(), cursor.partition_index));
        Ok(page.next_cursor)
    }

    fn finish(self) -> Result<Vec<DescribeTopicPartitionsTopic>> {
        if self.cursor.is_some() || self.requested != self.reported {
            return Err(Error::Config(
                "DescribeTopicPartitions did not return a complete result".into(),
            ));
        }
        for topic in self.topics.values() {
            let indices = topic
                .partitions
                .iter()
                .map(|p| p.partition_index)
                .collect::<BTreeSet<_>>();
            if indices
                .iter()
                .enumerate()
                .any(|(index, partition)| i32::try_from(index).ok() != Some(*partition))
            {
                return Err(Error::Config(
                    "DescribeTopicPartitions returned incomplete partition indices".into(),
                ));
            }
        }
        Ok(self.topics.into_values().collect())
    }
}

async fn collect(
    connection: &BrokerConnection,
    version: i16,
    names: &[String],
    limit: i32,
    if_exists: bool,
) -> Result<Vec<DescribeTopicPartitionsTopic>> {
    let mut pages = Pages::new(names, limit, if_exists)?;
    let mut cursor = None;
    loop {
        let request = DescribeTopicPartitionsRequest {
            topics: names.to_vec(),
            response_partition_limit: limit,
            cursor,
        };
        let mut bytes = connection
            .send_request(ApiKey::DescribeTopicPartitions, version, |buffer| {
                request.encode_versioned(version, buffer)
            })
            .await?;
        let page = DescribeTopicPartitionsResponse::decode_versioned(version, &mut bytes)?;
        if !bytes.is_empty() {
            return Err(Error::Config(
                "trailing DescribeTopicPartitions response bytes".into(),
            ));
        }
        cursor = pages.add(page)?;
        if cursor.is_none() {
            return pages.finish();
        }
    }
}

async fn configurations(
    connection: &BrokerConnection,
    names: &[String],
) -> Result<BTreeMap<String, TopicConfigs>> {
    if names.is_empty() {
        return Ok(BTreeMap::new());
    }
    let request = DescribeConfigsRequest {
        resources: names
            .iter()
            .map(|name| DescribeConfigsResource {
                resource_type: ConfigResourceType::Topic,
                resource_name: name.clone(),
                config_names: None,
            })
            .collect(),
        include_synonyms: false,
        include_documentation: false,
    };
    let version = connection
        .negotiate_api_version(
            ApiKey::DescribeConfigs,
            versions::DESCRIBE_CONFIGS_MAX,
            versions::DESCRIBE_CONFIGS_MIN,
        )
        .await
        .ok_or_else(|| {
            Error::Unsupported("paginated topic describe requires DescribeConfigs".into())
        })?;
    let mut bytes = connection
        .send_request(ApiKey::DescribeConfigs, version, |buffer| {
            request.encode_versioned(version, buffer)
        })
        .await?;
    let response = DescribeConfigsResponse::decode_versioned(version, &mut bytes)?;
    if !bytes.is_empty() {
        return Err(Error::Config(
            "trailing DescribeConfigs response bytes".into(),
        ));
    }
    let expected = names.iter().collect::<BTreeSet<_>>();
    let mut result = BTreeMap::new();
    for resource in response.results {
        if !resource.error_code.is_ok() {
            return Err(krafka::KrafkaError::broker(
                resource.error_code,
                resource.error_message.unwrap_or_else(|| {
                    format!("DescribeConfigs failed for {}", resource.resource_name)
                }),
            )
            .into());
        }
        if resource.resource_type != ConfigResourceType::Topic
            || !expected.contains(&resource.resource_name)
            || result.contains_key(&resource.resource_name)
        {
            return Err(Error::Config(
                "unexpected or duplicate DescribeConfigs resource".into(),
            ));
        }
        let mut configs = TopicConfigs::default();
        for entry in resource.configs {
            if entry.name == "min.insync.replicas" {
                configs.min_isr = entry.value.as_deref().and_then(|value| value.parse().ok());
            }
            let rendered = format!(
                "{}={}",
                entry.name,
                entry.value.as_deref().unwrap_or("null")
            );
            if entry.config_source == 1 {
                configs.overrides.push(rendered.clone());
            }
            let is_default = if version == 0 {
                entry.is_default
            } else {
                entry.config_source == 5
            };
            if !is_default {
                configs.effective.push(rendered);
            }
        }
        configs.effective.sort();
        configs.overrides.sort();
        result.insert(resource.resource_name, configs);
    }
    if result.len() != names.len() {
        return Err(Error::Config(
            "DescribeConfigs omitted a requested topic".into(),
        ));
    }
    Ok(result)
}

enum Description {
    Partitions(Vec<PartitionSummary>),
    Overrides(Vec<TopicConfigSummary>),
}

#[expect(
    clippy::too_many_lines,
    reason = "selection, page collection, config lookup and existing output filters share one bounded request lifecycle"
)]
async fn describe_inner(
    bootstrap: &str,
    command_config: Option<&Path>,
    timeout: Duration,
    args: &DescribeTopicArgs,
) -> Result<Description> {
    let selector = TopicSelector::from(args);
    validate_topic_id(selector.topic_id.as_deref())?;
    let id = selector
        .topic_id
        .as_deref()
        .filter(|id| is_nonzero_topic_id(id))
        .and_then(decode_topic_id_bytes);
    let pattern = if id.is_none() {
        selector.topic.as_deref().map(topic_pattern).transpose()?
    } else {
        None
    };
    let limit = args
        .partition_size_limit_per_response
        .ok_or_else(|| Error::Usage("missing partition response limit".into()))?;
    let client = config::protocol_admin(bootstrap, timeout, command_config).await?;
    let cluster = client.describe_cluster().await.map_err(|error| {
        if error.protocol_error_kind() == Some(ProtocolErrorKind::UnknownApiVersion) {
            Error::Unsupported(
                "DescribeTopicPartitions v0 requires a broker supporting modern cluster discovery"
                    .into(),
            )
        } else {
            Error::Krafka(error)
        }
    })?;
    let broker = cluster
        .brokers
        .first()
        .ok_or_else(|| Error::Config("no brokers available for DescribeTopicPartitions".into()))?;
    let address = if broker.host.contains(':') {
        format!("[{}]:{}", broker.host, broker.port)
    } else {
        format!("{}:{}", broker.host, broker.port)
    };
    let connection = client
        .pool()
        .get_connection_by_id(broker.broker_id, &address)
        .await?;
    let version = connection.negotiate_api_version(ApiKey::DescribeTopicPartitions, versions::DESCRIBE_TOPIC_PARTITIONS_MAX, versions::DESCRIBE_TOPIC_PARTITIONS_MIN).await
        .ok_or_else(|| Error::Unsupported("broker does not support DescribeTopicPartitions v0 required by --partition-size-limit-per-response".into()))?;
    let mut names = client
        .list_topics()
        .await?
        .into_iter()
        .filter(|name| {
            (!selector.exclude_internal || !name.starts_with("__"))
                && pattern
                    .as_ref()
                    .is_none_or(|pattern| pattern.is_match(name))
        })
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    let mut topics = if names.is_empty() {
        Vec::new()
    } else {
        collect(&connection, version, &names, limit, args.if_exists).await?
    };
    topics.retain(|topic| id.is_none_or(|id| topic.topic_id == id));
    if topics.is_empty() && !args.if_exists && (selector.topic.is_some() || id.is_some()) {
        return Err(Error::Usage(
            if id.is_some() {
                "no topic matched --topic-id"
            } else {
                "no topic matched --topic"
            }
            .into(),
        ));
    }
    let configs = configurations(
        &connection,
        &topics
            .iter()
            .filter_map(|t| t.name.clone())
            .collect::<Vec<_>>(),
    )
    .await?;
    drop(connection);
    drop(client);
    if selector.topics_with_overrides {
        return Ok(Description::Overrides(
            configs
                .into_iter()
                .filter(|(_, c)| !c.overrides.is_empty())
                .map(|(topic, c)| TopicConfigSummary {
                    topic,
                    configs: c.overrides,
                })
                .collect(),
        ));
    }
    let live = cluster
        .brokers
        .iter()
        .map(|b| b.broker_id)
        .collect::<BTreeSet<_>>();
    let mut rows = Vec::new();
    for topic in topics {
        let name = topic
            .name
            .ok_or_else(|| Error::Config("unnamed topic after pagination".into()))?;
        let config = configs
            .get(&name)
            .ok_or_else(|| Error::Config("missing topic configuration".into()))?;
        for partition in topic.partitions {
            if topic_partition_matches(
                &selector,
                partition.isr_nodes.len(),
                partition.replica_nodes.len(),
                config.min_isr,
                live.contains(&partition.leader_id),
            ) {
                rows.push(PartitionSummary {
                    topic: name.clone(),
                    topic_id: STANDARD_NO_PAD.encode(topic.topic_id),
                    partition: partition.partition_index,
                    leader: partition.leader_id,
                    replication_factor: partition.replica_nodes.len(),
                    replicas: partition.replica_nodes,
                    isr: partition.isr_nodes,
                    configs: config.effective.clone(),
                });
            }
        }
    }
    rows.sort_by(|a, b| (&a.topic, a.partition).cmp(&(&b.topic, b.partition)));
    Ok(Description::Partitions(rows))
}

pub async fn describe(
    bootstrap: &str,
    command_config: Option<&Path>,
    timeout: Duration,
    format: OutputFormat,
    args: &DescribeTopicArgs,
) -> Result<()> {
    let result = tokio::time::timeout(
        timeout,
        Box::pin(describe_inner(bootstrap, command_config, timeout, args)),
    )
    .await
    .map_err(|_| {
        Error::Krafka(krafka::KrafkaError::timeout(
            "DescribeTopicPartitions pagination deadline",
        ))
    })??;
    match result {
        Description::Partitions(rows) => {
            output::write_value(format, "topics.describe", &rows, |rows| {
                output::table(
                    [
                        "TOPIC",
                        "TOPIC_ID",
                        "PARTITION",
                        "LEADER",
                        "REPLICATION_FACTOR",
                        "REPLICAS",
                        "ISR",
                        "CONFIGS",
                    ],
                    rows.iter().map(|row| {
                        [
                            row.topic.clone(),
                            row.topic_id.clone(),
                            row.partition.to_string(),
                            row.leader.to_string(),
                            row.replication_factor.to_string(),
                            csv_numbers(&row.replicas),
                            csv_numbers(&row.isr),
                            row.configs.join(","),
                        ]
                    }),
                )
            })
        }
        Description::Overrides(rows) => {
            output::write_value(format, "topics.describe.overrides", &rows, |rows| {
                output::table(
                    ["TOPIC", "CONFIGS"],
                    rows.iter()
                        .map(|row| [row.topic.clone(), row.configs.join(",")]),
                )
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krafka::protocol::DescribeTopicPartitionsPartition;

    fn page(partition: i32, next: Option<i32>) -> DescribeTopicPartitionsResponse {
        DescribeTopicPartitionsResponse {
            throttle_time_ms: 0,
            topics: vec![DescribeTopicPartitionsTopic {
                error_code: ErrorCode::None,
                name: Some("data".into()),
                topic_id: [1; 16],
                is_internal: false,
                partitions: vec![DescribeTopicPartitionsPartition {
                    error_code: ErrorCode::None,
                    partition_index: partition,
                    leader_id: 1,
                    leader_epoch: 0,
                    replica_nodes: vec![1],
                    isr_nodes: vec![1],
                    eligible_leader_replicas: None,
                    last_known_elr: None,
                    offline_replicas: Vec::new(),
                }],
                topic_authorized_operations: 0,
            }],
            next_cursor: next.map(|partition_index| DescribeTopicPartitionsCursor {
                topic_name: "data".into(),
                partition_index,
            }),
        }
    }

    #[test]
    fn pagination_merges_pages_only_after_the_final_cursor() {
        let mut pages = Pages::new(&["data".into()], 1, false).expect("pages");
        assert!(pages.add(page(0, Some(1))).expect("first").is_some());
        assert!(pages.add(page(1, None)).expect("last").is_none());
        let topics = pages.finish().expect("complete");
        assert_eq!(topics[0].partitions.len(), 2);
    }

    #[test]
    fn repeated_skipped_and_empty_cursor_pages_are_errors() {
        let mut pages = Pages::new(&["data".into()], 1, false).expect("pages");
        pages.add(page(0, Some(1))).expect("first");
        assert!(
            pages
                .add(page(1, Some(1)))
                .expect_err("repeated cursor")
                .to_string()
                .contains("non-advancing")
        );
        let mut pages = Pages::new(&["data".into()], 1, false).expect("pages");
        assert!(pages.add(page(0, Some(2))).is_err());
        let mut empty = page(0, Some(1));
        empty.topics.clear();
        assert!(pages.add(empty).is_err());
    }

    #[test]
    fn incomplete_omitted_duplicate_and_identity_changed_results_never_complete() {
        let mut incomplete = Pages::new(&["data".into()], 1, false).expect("pages");
        incomplete.add(page(0, Some(1))).expect("first");
        assert!(incomplete.finish().is_err());
        let mut omitted = Pages::new(&["data".into(), "missing".into()], 1, false).expect("pages");
        omitted.add(page(0, None)).expect("last");
        assert!(omitted.finish().is_err());
        let mut duplicate = Pages::new(&["data".into()], 1, false).expect("pages");
        duplicate.add(page(0, Some(1))).expect("first");
        assert!(duplicate.add(page(0, None)).is_err());
        let mut changed = Pages::new(&["data".into()], 1, false).expect("pages");
        changed.add(page(0, Some(1))).expect("first");
        let mut second = page(1, None);
        second.topics[0].topic_id = [2; 16];
        assert!(changed.add(second).is_err());
    }

    #[test]
    fn topic_authorization_and_partition_errors_are_not_successful_rows() {
        for partition_error in [false, true] {
            let mut pages = Pages::new(&["data".into()], 1, false).expect("pages");
            let mut denied = page(0, None);
            if partition_error {
                denied.topics[0].partitions[0].error_code = ErrorCode::TopicAuthorizationFailed;
            } else {
                denied.topics[0].error_code = ErrorCode::TopicAuthorizationFailed;
            }
            let error = pages.add(denied).expect_err("authorization error");
            assert_eq!(error.exit_code(), 1);
            assert!(error.to_string().contains("TopicAuthorizationFailed"));
        }
    }
}
