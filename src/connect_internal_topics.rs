//! Native creation of the three distributed Connect worker topics.

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    time::Duration,
};

use krafka::{
    admin::AdminClient,
    error::ErrorCode,
    protocol::{
        ApiKey, CreatableTopic, CreatableTopicConfig, CreateTopicsRequest, CreateTopicsResponse,
        VersionedDecode, VersionedEncode, versions,
    },
};
use zeroize::Zeroize;

use crate::{
    config,
    error::{Error, Result},
};

/// Kafka Connect internal-topic management arguments.
#[derive(Debug, Clone, clap::Args)]
pub struct Args {
    /// Operation to perform.
    #[command(subcommand)]
    pub action: Action,
}

/// Operations supported by the original internal-topic tool.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum Action {
    /// Create missing offset, config and status topics from a worker file.
    Create {
        /// Worker properties, including bootstrap servers and native client credentials.
        #[arg(long)]
        worker_config: PathBuf,
    },
}

struct Properties(HashMap<String, String>);

impl Drop for Properties {
    fn drop(&mut self) {
        for value in self.0.values_mut() {
            value.zeroize();
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Topic {
    name: String,
    partitions: i32,
    replication: i16,
    configs: BTreeMap<String, String>,
}

#[derive(Debug)]
struct Plan {
    bootstrap: String,
    topics: Vec<Topic>,
    ignored: Vec<String>,
    api_timeout: Duration,
    request_timeout: Duration,
}

fn integer<T: std::str::FromStr>(
    values: &HashMap<String, String>,
    key: &str,
    default: T,
) -> Result<T> {
    values.get(key).map_or(Ok(default), |value| {
        value
            .trim()
            .parse()
            .map_err(|_| Error::Config(format!("invalid integer for '{key}'")))
    })
}

fn timeout(values: &HashMap<String, String>, key: &str, default: i32) -> Result<Duration> {
    let millis = integer(values, key, default)?;
    let millis = u64::try_from(millis)
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| Error::Config(format!("'{key}' must be positive")))?;
    Ok(Duration::from_millis(millis))
}

impl Plan {
    fn parse(values: &HashMap<String, String>) -> Result<Self> {
        let mut topics = Vec::with_capacity(3);
        let mut ignored = Vec::new();
        for (prefix, default_partitions) in [
            ("offset.storage.", 25),
            ("config.storage.", 1),
            ("status.storage.", 5),
        ] {
            let key = format!("{prefix}topic");
            let name = values
                .get(&key)
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    Error::Config(format!(
                        "must specify non-empty required internal topic config '{key}'"
                    ))
                })?;
            let partitions = if prefix == "config.storage." {
                if values.contains_key("config.storage.partitions") {
                    ignored.push(
                        "config.storage.partitions (config topic always has one partition)".into(),
                    );
                }
                1
            } else {
                integer(values, &format!("{prefix}partitions"), default_partitions)?
            };
            let replication = integer(values, &format!("{prefix}replication.factor"), 3_i16)?;
            let mut configs = BTreeMap::new();
            for (key, value) in values {
                if let Some(suffix) = key.strip_prefix(prefix) {
                    if suffix == "cleanup.policy" {
                        ignored.push(format!("{key} (compaction is always used)"));
                    } else if !matches!(suffix, "topic" | "partitions" | "replication.factor") {
                        configs.insert(suffix.into(), value.clone());
                    }
                }
            }
            configs.insert("cleanup.policy".into(), "compact".into());
            topics.push(Topic {
                name: name.into(),
                partitions,
                replication,
                configs,
            });
        }
        let bootstrap = values
            .get("bootstrap.servers")
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                Error::Config("worker config must contain non-empty 'bootstrap.servers'".into())
            })?;
        Ok(Self {
            bootstrap: bootstrap.into(),
            topics,
            ignored,
            api_timeout: timeout(values, "default.api.timeout.ms", 60_000)?,
            request_timeout: timeout(values, "request.timeout.ms", 30_000)?,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Creation {
    Created,
    Exists,
    Unverified(ErrorCode),
}

fn classify(code: ErrorCode) -> Result<Creation> {
    match code {
        ErrorCode::None => Ok(Creation::Created),
        ErrorCode::TopicAlreadyExists => Ok(Creation::Exists),
        ErrorCode::UnsupportedVersion
        | ErrorCode::ClusterAuthorizationFailed
        | ErrorCode::TopicAuthorizationFailed => Ok(Creation::Unverified(code)),
        _ => Err(krafka::KrafkaError::broker(code, "creating Connect internal topic").into()),
    }
}

async fn admin(plan: &Plan, properties: &Properties) -> Result<AdminClient> {
    let mut builder = AdminClient::builder()
        .bootstrap_servers(&plan.bootstrap)
        .client_id("kafka-cli-connect-internal-topics")
        .connect_timeout(plan.request_timeout.min(Duration::from_secs(10)))
        .request_timeout(plan.request_timeout);
    let auth = config::protocol_auth(&properties.0)?;
    if let Some(auth) = auth {
        builder = builder.auth(auth);
    }
    Ok(builder.build().await?)
}

async fn create(
    client: &mut AdminClient,
    plan: &Plan,
    properties: &Properties,
    topic: &Topic,
) -> Result<Creation> {
    // Use the public protocol model to retain typed per-topic error codes; the
    // SDK's high-level topic result intentionally retains only error strings.
    for attempt in 0..3 {
        let connection = client.get_controller_connection().await?;
        let Some(version) = connection
            .negotiate_api_version(
                ApiKey::CreateTopics,
                versions::CREATE_TOPICS_MAX,
                versions::CREATE_TOPICS_MIN,
            )
            .await
        else {
            return Ok(Creation::Unverified(ErrorCode::UnsupportedVersion));
        };
        let request = CreateTopicsRequest {
            topics: vec![CreatableTopic {
                name: topic.name.clone(),
                num_partitions: topic.partitions,
                replication_factor: topic.replication,
                assignments: Vec::new(),
                configs: topic
                    .configs
                    .iter()
                    .map(|(name, value)| CreatableTopicConfig {
                        name: name.clone(),
                        value: Some(value.clone()),
                    })
                    .collect(),
            }],
            timeout_ms: i32::try_from(plan.api_timeout.as_millis())
                .map_err(|_| Error::Config("admin timeout exceeds protocol limit".into()))?,
            validate_only: false,
        };
        let mut bytes = connection
            .send_request(ApiKey::CreateTopics, version, |buffer| {
                request.encode_versioned(version, buffer)
            })
            .await?;
        drop(connection);
        let response = CreateTopicsResponse::decode_versioned(version, &mut bytes)?;
        let result = response
            .topics
            .into_iter()
            .find(|result| result.name == topic.name)
            .ok_or_else(|| {
                Error::Config(format!(
                    "CreateTopics omitted internal topic '{}'",
                    topic.name
                ))
            })?;
        if matches!(
            result.error_code,
            ErrorCode::NotController | ErrorCode::UnknownControllerId
        ) && attempt < 2
        {
            // Re-resolve only controller movement, using the same frozen worker
            // properties. Authentication/TLS/authorization errors are not retried.
            client.close().await;
            *client = admin(plan, properties).await?;
            continue;
        }
        return classify(result.error_code);
    }
    unreachable!("bounded controller attempts always return a result")
}

async fn create_all(client: &mut AdminClient, plan: &Plan, properties: &Properties) -> Result<()> {
    let mut unverified = 0;
    for topic in &plan.topics {
        match create(client, plan, properties, topic).await? {
            Creation::Created => println!("Created internal topic: {}", topic.name),
            Creation::Exists => println!("Internal topic already exists: {}", topic.name),
            Creation::Unverified(code) => {
                unverified += 1;
                println!(
                    "Internal topic not created (existence unverified): {} ({code:?})",
                    topic.name
                );
            }
        }
    }
    if unverified == 0 {
        println!("Command executed successfully");
        Ok(())
    } else {
        Err(Error::Partial {
            failed: unverified,
            total: plan.topics.len(),
        })
    }
}

/// Executes the original create workflow without starting a Connect worker or JVM.
pub async fn execute(args: &Args) -> Result<()> {
    let Action::Create { worker_config } = &args.action;
    let properties = Properties(config::load_properties(worker_config)?);
    let plan = Plan::parse(&properties.0)?;
    println!(
        "Parsed arguments and loaded worker properties\nSubcommand: create\nRunning create command for internal topics"
    );
    for ignored in &plan.ignored {
        println!("Ignoring '{ignored}'");
    }
    let mut client = admin(&plan, &properties).await?;
    println!("Admin properties loaded for topic admin");
    let result = tokio::time::timeout(
        plan.api_timeout,
        create_all(&mut client, &plan, &properties),
    )
    .await;
    client.close().await;
    drop(client);
    result.map_err(|_| Error::Config("timed out creating Connect internal topics".into()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker() -> HashMap<String, String> {
        [
            ("bootstrap.servers", "127.0.0.1:9092"),
            ("offset.storage.topic", "offsets"),
            ("config.storage.topic", "configs"),
            ("status.storage.topic", "status"),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), value.into()))
        .collect()
    }

    #[test]
    fn defaults_and_creation_order_match_original() {
        let plan = Plan::parse(&worker()).unwrap();
        assert_eq!(
            plan.topics
                .iter()
                .map(|t| (t.name.as_str(), t.partitions, t.replication))
                .collect::<Vec<_>>(),
            [("offsets", 25, 3), ("configs", 1, 3), ("status", 5, 3)]
        );
        assert!(
            plan.topics
                .iter()
                .all(|t| t.configs.get("cleanup.policy").map(String::as_str) == Some("compact"))
        );
    }

    #[test]
    fn reserved_settings_are_removed_and_config_partition_override_ignored() {
        let mut values = worker();
        values.extend([
            ("config.storage.partitions".into(), "not-an-integer".into()),
            ("offset.storage.partitions".into(), "-1".into()),
            ("offset.storage.replication.factor".into(), "-1".into()),
            ("offset.storage.cleanup.policy".into(), "delete".into()),
            ("offset.storage.retention.ms".into(), "1000".into()),
        ]);
        let plan = Plan::parse(&values).unwrap();
        assert_eq!(
            (plan.topics[0].partitions, plan.topics[0].replication),
            (-1, -1)
        );
        assert_eq!(
            plan.topics[0].configs,
            BTreeMap::from([
                ("cleanup.policy".into(), "compact".into()),
                ("retention.ms".into(), "1000".into())
            ])
        );
        assert_eq!(plan.topics[1].partitions, 1);
        assert_eq!(plan.ignored.len(), 2);
    }

    #[test]
    fn all_required_values_and_numeric_widths_are_validated_before_network() {
        for (key, value) in [
            ("offset.storage.topic", " "),
            ("config.storage.topic", ""),
            ("status.storage.topic", "\t"),
            ("status.storage.partitions", "2147483648"),
            ("status.storage.replication.factor", "32768"),
            ("default.api.timeout.ms", "0"),
        ] {
            let mut values = worker();
            values.insert(key.into(), value.into());
            assert!(Plan::parse(&values).is_err(), "{key}");
        }
    }

    #[test]
    fn duplicate_topic_names_are_not_silently_rejected_or_rewritten() {
        let mut values = worker();
        values.insert("status.storage.topic".into(), "offsets".into());
        assert_eq!(Plan::parse(&values).unwrap().topics[2].name, "offsets");
    }

    #[test]
    fn errors_do_not_turn_into_false_existing_or_created_status() {
        assert_eq!(
            classify(ErrorCode::TopicAlreadyExists).unwrap(),
            Creation::Exists
        );
        assert_eq!(
            classify(ErrorCode::TopicAuthorizationFailed).unwrap(),
            Creation::Unverified(ErrorCode::TopicAuthorizationFailed)
        );
        assert!(classify(ErrorCode::InvalidReplicationFactor).is_err());
    }
}
