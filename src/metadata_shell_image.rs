//! Metadata record replay and Kafka metadata-shell image node presentation.
//!
//! Path and leaf contracts follow Apache Kafka's Apache-2.0 image/node sources;
//! source revisions and executable oracle evidence are recorded by fixtures.

use std::{collections::BTreeMap, fmt::Write as _};

use base64::Engine;
use serde_json::{Value, json};

use super::{Node, invalid};
use crate::error::{Error, Result};

#[derive(Clone, Default)]
struct Topic {
    name: String,
    partitions: BTreeMap<i64, Value>,
}

#[derive(Clone, Default)]
struct State {
    metadata: i64,
    features: BTreeMap<String, i64>,
    brokers: BTreeMap<i64, Value>,
    controllers: BTreeMap<i64, Value>,
    topics: BTreeMap<String, Topic>,
    configs: BTreeMap<String, BTreeMap<String, String>>,
    quotas: BTreeMap<String, BTreeMap<String, String>>,
    acls: BTreeMap<String, String>,
    scram: BTreeMap<String, BTreeMap<String, String>>,
    tokens: BTreeMap<String, String>,
    next_producer: i64,
}

pub(super) struct Image {
    state: State,
    transaction: Option<State>,
    ended: bool,
    aborted: bool,
    offset: i64,
    epoch: i32,
    time: i64,
}

fn text<'a>(data: &'a Value, name: &str) -> Result<&'a str> {
    data[name]
        .as_str()
        .ok_or_else(|| invalid(format!("metadata field {name} is not a string")))
}

fn number(data: &Value, name: &str) -> Result<i64> {
    data[name]
        .as_i64()
        .ok_or_else(|| invalid(format!("metadata field {name} is not an integer")))
}

fn array<'a>(data: &'a Value, name: &str) -> &'a [Value] {
    data[name].as_array().map_or(&[], Vec::as_slice)
}

fn list(values: &[Value]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn bool_value(data: &Value, name: &str, default: bool) -> bool {
    data[name].as_bool().unwrap_or(default)
}

fn range(min: i64, max: i64) -> String {
    if min == max {
        min.to_string()
    } else if max == 32767 {
        format!("{min}+")
    } else {
        format!("{min}-{max}")
    }
}

fn registration(data: &Value, controller: bool) -> Result<String> {
    let mut endpoints = BTreeMap::new();
    for endpoint in array(data, "endPoints") {
        let name = text(endpoint, "name")?;
        let protocol = match number(endpoint, "securityProtocol")? {
            0 => "PLAINTEXT",
            1 => "SSL",
            2 => "SASL_PLAINTEXT",
            3 => "SASL_SSL",
            other => return Err(invalid(format!("unknown security protocol {other}"))),
        };
        endpoints.insert(
            name,
            format!(
                "Endpoint(listenerName='{name}', securityProtocol={protocol}, host='{}', port={})",
                text(endpoint, "host")?,
                number(endpoint, "port")?
            ),
        );
    }
    let mut features = BTreeMap::new();
    for feature in array(data, "features") {
        features.insert(
            text(feature, "name")?,
            range(
                number(feature, "minSupportedVersion")?,
                number(feature, "maxSupportedVersion")?,
            ),
        );
    }
    let endpoints = endpoints.values().cloned().collect::<Vec<_>>().join(", ");
    let features = features
        .into_iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect::<Vec<_>>()
        .join(", ");
    if controller {
        Ok(format!(
            "ControllerRegistration(id={}, incarnationId={}, zkMigrationReady={}, listeners=[{endpoints}], supportedFeatures={{{features}}})",
            number(data, "controllerId")?,
            text(data, "incarnationId")?,
            bool_value(data, "zkMigrationReady", false)
        ))
    } else {
        let rack = data["rack"].as_str().map_or_else(
            || "Optional.empty".into(),
            |rack| format!("Optional[{rack}]"),
        );
        // Kafka preserves null on older registrations.
        let cordoned = if data["cordonedLogDirs"].is_null() {
            "null".into()
        } else {
            list(array(data, "cordonedLogDirs"))
        };
        Ok(format!(
            "BrokerRegistration(id={}, epoch={}, incarnationId={}, listeners=[{endpoints}], supportedFeatures={{{features}}}, rack={rack}, fenced={}, inControlledShutdown={}, isMigratingZkBroker={}, directories={}, cordonedDirectories={cordoned})",
            number(data, "brokerId")?,
            number(data, "brokerEpoch")?,
            text(data, "incarnationId")?,
            bool_value(data, "fenced", true),
            bool_value(data, "inControlledShutdown", false),
            bool_value(data, "isMigratingZkBroker", false),
            list(array(data, "logDirs"))
        ))
    }
}

fn normalize_partition(data: &mut Value) -> Result<()> {
    let replicas = array(data, "replicas").len();
    for name in [
        "isr",
        "removingReplicas",
        "addingReplicas",
        "eligibleLeaderReplicas",
        "lastKnownElr",
    ] {
        if !data[name].is_array() {
            data[name] = json!([]);
        }
    }
    if !data["directories"].is_array()
        || array(data, "directories")
            .iter()
            .all(|v| v == "AAAAAAAAAAAAAAAAAAAAAA")
    {
        data["directories"] = json!(vec!["AAAAAAAAAAAAAAAAAAAAAA"; replicas]);
    }
    let directories = array(data, "directories").len();
    if directories != 0 && directories != replicas {
        return Err(invalid("partition replica/directory lengths differ"));
    }
    for (name, default) in [
        ("leader", -1),
        ("leaderRecoveryState", 0),
        ("leaderEpoch", -1),
        ("partitionEpoch", -1),
    ] {
        if data[name].is_null() {
            data[name] = json!(default);
        }
    }
    if !matches!(number(data, "leaderRecoveryState")?, 0 | 1) {
        return Err(invalid("unknown leader recovery state"));
    }
    Ok(())
}

fn partition(data: &Value) -> Result<String> {
    let recovery = if number(data, "leaderRecoveryState")? == 1 {
        "RECOVERING"
    } else {
        "RECOVERED"
    };
    Ok(format!(
        "PartitionRegistration(replicas={}, directories={}, isr={}, removingReplicas={}, addingReplicas={}, elr={}, lastKnownElr={}, leader={}, leaderRecoveryState={recovery}, leaderEpoch={}, partitionEpoch={})",
        list(array(data, "replicas")),
        list(array(data, "directories")),
        list(array(data, "isr")),
        list(array(data, "removingReplicas")),
        list(array(data, "addingReplicas")),
        list(array(data, "eligibleLeaderReplicas")),
        list(array(data, "lastKnownElr")),
        number(data, "leader")?,
        number(data, "leaderEpoch")?,
        number(data, "partitionEpoch")?
    ))
}

fn hex(data: &Value, name: &str) -> Result<String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text(data, name)?)
        .map_err(|e| invalid(format!("invalid metadata base64: {e}")))?;
    let mut result = String::new();
    for byte in bytes {
        write!(result, "{byte:02x}").map_err(|e| invalid(e.to_string()))?;
    }
    Ok(result)
}

fn mechanism(value: i64) -> Result<&'static str> {
    match value {
        1 => Ok("SCRAM-SHA-256"),
        2 => Ok("SCRAM-SHA-512"),
        _ => Err(invalid(format!("unknown SCRAM mechanism {value}"))),
    }
}

const fn resource(value: i64) -> &'static str {
    match value {
        2 => "TOPIC",
        4 => "BROKER",
        8 => "BROKER_LOGGER",
        16 => "CLIENT_METRICS",
        32 => "GROUP",
        _ => "UNKNOWN",
    }
}

fn acl(data: &Value) -> Result<String> {
    let resource = match number(data, "resourceType")? {
        1 => "ANY",
        2 => "TOPIC",
        3 => "GROUP",
        4 => "CLUSTER",
        5 => "TRANSACTIONAL_ID",
        6 => "DELEGATION_TOKEN",
        7 => "USER",
        _ => "UNKNOWN",
    };
    let pattern = match number(data, "patternType")? {
        1 => "ANY",
        2 => "MATCH",
        3 => "LITERAL",
        4 => "PREFIXED",
        _ => "UNKNOWN",
    };
    let operation = match number(data, "operation")? {
        1 => "ANY",
        2 => "ALL",
        3 => "READ",
        4 => "WRITE",
        5 => "CREATE",
        6 => "DELETE",
        7 => "ALTER",
        8 => "DESCRIBE",
        9 => "CLUSTER_ACTION",
        10 => "DESCRIBE_CONFIGS",
        11 => "ALTER_CONFIGS",
        12 => "IDEMPOTENT_WRITE",
        13 => "CREATE_TOKENS",
        14 => "DESCRIBE_TOKENS",
        _ => "UNKNOWN",
    };
    let permission = match number(data, "permissionType")? {
        1 => "ANY",
        2 => "DENY",
        3 => "ALLOW",
        _ => "UNKNOWN",
    };
    Ok(format!(
        "StandardAcl[resourceType={resource}, resourceName={}, patternType={pattern}, principal={}, host={}, operation={operation}, permissionType={permission}]",
        text(data, "resourceName")?,
        text(data, "principal")?,
        text(data, "host")?
    ))
}

fn quota_entity(data: &Value) -> Result<String> {
    let mut entries = BTreeMap::new();
    for entity in array(data, "entity") {
        let name = match text(entity, "entityType")? {
            "client-id" => "clientId",
            "ip" => "ip",
            "user" => "user",
            other => return Err(invalid(format!("unknown quota entity {other}"))),
        };
        // Preserve the official component order/wrapping/escaping, but make
        // default components addressable. Kafka's image node drops nulls,
        // producing empty or colliding names whose child lookup returns null.
        let escaped = entity["entityName"].as_str().map_or_else(
            || "<default>".into(),
            |value| {
                let escaped = value
                    .replace('\\', "\\\\")
                    .replace('(', "\\(")
                    .replace(')', "\\)");
                // Reserve <default> without confusing a literal user/client name.
                if value == "<default>" {
                    format!("\\{escaped}")
                } else {
                    escaped
                }
            },
        );
        entries.insert(name, format!("{name}({escaped})"));
    }
    if entries.is_empty() {
        return Err(invalid("quota entity has no components"));
    }
    Ok(entries.into_values().collect::<Vec<_>>().join("_"))
}

fn quota_value(data: &Value) -> Result<String> {
    if let Some(text @ ("NaN" | "Infinity" | "-Infinity")) = data.as_str() {
        return Ok(text.into());
    }
    let value = data
        .as_f64()
        .ok_or_else(|| invalid("quota value is not a double"))?;
    let magnitude = value.abs();
    if magnitude != 0.0 && !(0.001..10_000_000.0).contains(&magnitude) {
        let scientific = format!("{value:e}");
        let (mantissa, exponent) = scientific
            .split_once('e')
            .ok_or_else(|| invalid("invalid scientific double"))?;
        let decimal = if mantissa.contains('.') {
            mantissa.into()
        } else {
            format!("{mantissa}.0")
        };
        Ok(format!("{decimal}E{exponent}"))
    } else if value.fract() == 0.0 {
        Ok(format!("{value:.1}"))
    } else {
        Ok(value.to_string())
    }
}

fn leaves(values: BTreeMap<String, String>) -> Node {
    Node::Directory(
        values
            .into_iter()
            .map(|(key, value)| (key, Node::Leaf(value)))
            .collect(),
    )
}

impl Image {
    pub(super) fn new() -> Self {
        Self {
            state: State {
                metadata: 0,
                next_producer: -1,
                ..State::default()
            },
            transaction: None,
            ended: false,
            aborted: false,
            offset: -1,
            epoch: -1,
            time: -1,
        }
    }

    pub(super) const fn provenance(&mut self, offset: i64, epoch: i32, time: i64) {
        // MetadataShell's SnapshotFileReader forwards data batches as commits;
        // its provenance is the final data batch, not the filename snapshot ID.
        self.offset = offset;
        self.epoch = epoch;
        self.time = time;
    }

    #[expect(
        clippy::too_many_lines,
        reason = "exhaustive metadata record dispatch keeps replay coverage reviewable"
    )]
    pub(super) fn replay(&mut self, record: &Value) -> Result<()> {
        let kind = text(record, "type")?;
        let data = &record["data"];
        // Match MetadataBatchLoader's batch-boundary transaction semantics.
        // A non-transaction record after END/ABORT resets its transaction state;
        // ABORT rollback occurs only when that state reaches a batch flush.
        if !matches!(
            kind,
            "BeginTransactionRecord" | "EndTransactionRecord" | "AbortTransactionRecord"
        ) && (self.ended || self.aborted)
        {
            self.transaction = None;
            self.ended = false;
            self.aborted = false;
        }
        match kind {
            "BeginTransactionRecord" => {
                if self.transaction.is_some() && !self.ended && !self.aborted {
                    return Err(invalid("nested metadata transaction"));
                }
                self.transaction = Some(self.state.clone());
                self.ended = false;
                self.aborted = false;
            }
            "EndTransactionRecord" => {
                if self.transaction.is_none() || self.ended || self.aborted {
                    return Err(invalid("metadata end without transaction"));
                }
                self.ended = true;
            }
            "AbortTransactionRecord" => {
                if self.transaction.is_none() || self.ended || self.aborted {
                    return Err(invalid("metadata abort without transaction"));
                }
                self.aborted = true;
            }
            "FeatureLevelRecord" => {
                let name = text(data, "name")?;
                let level = number(data, "featureLevel")?;
                if name == "metadata.version" {
                    self.state.metadata = level;
                } else if level == 0 {
                    self.state.features.remove(name);
                } else {
                    self.state.features.insert(name.into(), level);
                }
            }
            "RegisterBrokerRecord" => {
                self.state
                    .brokers
                    .insert(number(data, "brokerId")?, data.clone());
            }
            "UnregisterBrokerRecord" => {
                self.state.brokers.remove(&number(data, "brokerId")?);
            }
            "RegisterControllerRecord" => {
                self.state
                    .controllers
                    .insert(number(data, "controllerId")?, data.clone());
            }
            "UnregisterControllerRecord" => {
                self.state
                    .controllers
                    .remove(&number(data, "controllerId")?);
            }
            "FenceBrokerRecord" | "UnfenceBrokerRecord" | "BrokerRegistrationChangeRecord" => {
                self.broker_change(kind, data)?;
            }
            "TopicRecord" => {
                self.state.topics.insert(
                    text(data, "topicId")?.into(),
                    Topic {
                        name: text(data, "name")?.into(),
                        partitions: BTreeMap::new(),
                    },
                );
            }
            "RemoveTopicRecord" => {
                let topic = self
                    .state
                    .topics
                    .remove(text(data, "topicId")?)
                    .ok_or_else(|| invalid("removing unknown metadata topic"))?;
                self.state.configs.remove(&format!("TOPIC:{}", topic.name));
            }
            "PartitionRecord" | "PartitionChangeRecord" => self.partition_change(kind, data)?,
            "ClearElrRecord" => {
                let name = text(data, "topicName")?;
                let mut matched = false;
                for topic in self
                    .state
                    .topics
                    .values_mut()
                    .filter(|t| name.is_empty() || t.name == name)
                {
                    matched = true;
                    for partition in topic.partitions.values_mut() {
                        if !array(partition, "eligibleLeaderReplicas").is_empty()
                            || !array(partition, "lastKnownElr").is_empty()
                        {
                            partition["eligibleLeaderReplicas"] = json!([]);
                            partition["lastKnownElr"] = json!([]);
                            partition["partitionEpoch"] = json!(
                                number(partition, "partitionEpoch")?
                                    .checked_add(1)
                                    .ok_or_else(|| invalid("partition epoch overflow"))?
                            );
                        }
                    }
                }
                if !matched && !name.is_empty() {
                    return Err(invalid("clear ELR for unknown topic"));
                }
            }
            "ConfigRecord" => {
                let name = text(data, "resourceName")?;
                let kind = resource(number(data, "resourceType")?);
                let resource = if name.is_empty() {
                    kind.into()
                } else {
                    format!("{kind}:{name}")
                };
                let configs = self.state.configs.entry(resource.clone()).or_default();
                if data["value"].is_null() {
                    configs.remove(text(data, "name")?);
                } else {
                    configs.insert(text(data, "name")?.into(), text(data, "value")?.into());
                }
                if configs.is_empty() {
                    self.state.configs.remove(&resource);
                }
            }
            "ClientQuotaRecord" => {
                let entity = quota_entity(data)?;
                let quotas = self.state.quotas.entry(entity.clone()).or_default();
                if bool_value(data, "remove", false) {
                    quotas.remove(text(data, "key")?);
                } else {
                    let value = quota_value(&data["value"])?;
                    quotas.insert(text(data, "key")?.into(), value);
                }
                if quotas.is_empty() {
                    self.state.quotas.remove(&entity);
                }
            }
            "ProducerIdsRecord" => self.state.next_producer = number(data, "nextProducerId")?,
            "AccessControlEntryRecord" => {
                self.state.acls.insert(text(data, "id")?.into(), acl(data)?);
            }
            "RemoveAccessControlEntryRecord" => {
                self.state.acls.remove(text(data, "id")?);
            }
            "UserScramCredentialRecord" => {
                let value = format!(
                    "ScramCredentialData(salt={}, storedKey={}, serverKey={}, iterations={})",
                    hex(data, "salt")?,
                    hex(data, "storedKey")?,
                    hex(data, "serverKey")?,
                    number(data, "iterations")?
                );
                self.state
                    .scram
                    .entry(mechanism(number(data, "mechanism")?)?.into())
                    .or_default()
                    .insert(text(data, "name")?.into(), value);
            }
            "RemoveUserScramCredentialRecord" => {
                if let Some(users) = self
                    .state
                    .scram
                    .get_mut(mechanism(number(data, "mechanism")?)?)
                {
                    users.remove(text(data, "name")?);
                }
            }
            "DelegationTokenRecord" => {
                let id = text(data, "tokenId")?;
                let value = format!(
                    "DelegationTokenDatatokenId={id}(owner={}(tokenRequester={}(renewers={}, issueTimestamp={}, maxTimestamp={}), expiryTimestamp={}",
                    text(data, "owner")?,
                    text(data, "requester")?,
                    array(data, "renewers")
                        .iter()
                        .map(|v| v.as_str().unwrap_or(""))
                        .collect::<Vec<_>>()
                        .join(" "),
                    number(data, "issueTimestamp")?,
                    number(data, "maxTimestamp")?,
                    number(data, "expirationTimestamp")?
                );
                self.state.tokens.insert(id.into(), value);
            }
            "RemoveDelegationTokenRecord" => {
                self.state.tokens.remove(text(data, "tokenId")?);
            }
            "NoOpRecord" | "ZkMigrationStateRecord" => {}
            _ => {
                return Err(Error::Unsupported(format!(
                    "metadata image replay of {kind}"
                )));
            }
        }
        Ok(())
    }

    pub(super) fn complete_batch(&mut self) {
        if self.aborted {
            if let Some(previous) = self.transaction.take() {
                self.state = previous;
            }
        } else if self.ended {
            self.transaction = None;
        }
        self.ended = false;
        self.aborted = false;
    }

    fn broker_change(&mut self, kind: &str, data: &Value) -> Result<()> {
        let (id, epoch) = if kind == "BrokerRegistrationChangeRecord" {
            (number(data, "brokerId")?, number(data, "brokerEpoch")?)
        } else {
            (number(data, "id")?, number(data, "epoch")?)
        };
        let broker = self
            .state
            .brokers
            .get_mut(&id)
            .ok_or_else(|| invalid("change to unregistered broker"))?;
        if number(broker, "brokerEpoch")? != epoch {
            return Err(invalid("broker change epoch mismatch"));
        }
        if kind != "BrokerRegistrationChangeRecord" {
            broker["fenced"] = json!(kind == "FenceBrokerRecord");
            return Ok(());
        }
        {
            for name in ["fenced", "inControlledShutdown"] {
                match data[name].as_i64().unwrap_or(0) {
                    -1 => broker[name] = json!(false),
                    0 => {}
                    1 => broker[name] = json!(true),
                    _ => return Err(invalid(format!("unknown broker change {name}"))),
                }
            }
            if !array(data, "logDirs").is_empty() {
                broker["logDirs"] = data["logDirs"].clone();
            }
            if data["cordonedLogDirs"].is_array() {
                broker["cordonedLogDirs"] = data["cordonedLogDirs"].clone();
            }
        }
        Ok(())
    }

    fn partition_change(&mut self, kind: &str, data: &Value) -> Result<()> {
        let topic = self
            .state
            .topics
            .get_mut(text(data, "topicId")?)
            .ok_or_else(|| invalid("partition for unknown topic"))?;
        let id = number(data, "partitionId")?;
        if kind == "PartitionRecord" {
            let mut partition = data.clone();
            normalize_partition(&mut partition)?;
            topic.partitions.insert(id, partition);
        } else {
            let partition = topic
                .partitions
                .get_mut(&id)
                .ok_or_else(|| invalid("change to unknown partition"))?;
            for name in [
                "replicas",
                "directories",
                "isr",
                "removingReplicas",
                "addingReplicas",
                "eligibleLeaderReplicas",
                "lastKnownElr",
            ] {
                if data[name].is_array() {
                    partition[name] = data[name].clone();
                }
            }
            if data["leader"].as_i64().unwrap_or(-2) != -2 {
                partition["leader"] = data["leader"].clone();
                partition["leaderEpoch"] = json!(
                    number(partition, "leaderEpoch")?
                        .checked_add(1)
                        .ok_or_else(|| invalid("leader epoch overflow"))?
                );
            }
            if data["leaderRecoveryState"].as_i64().unwrap_or(-1) != -1 {
                partition["leaderRecoveryState"] = data["leaderRecoveryState"].clone();
            }
            partition["partitionEpoch"] = json!(
                number(partition, "partitionEpoch")?
                    .checked_add(1)
                    .ok_or_else(|| invalid("partition epoch overflow"))?
            );
            normalize_partition(partition)?;
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the image node inventory is assembled together to match the official root"
    )]
    pub(super) fn finish(self) -> Result<Node> {
        if self.transaction.is_some() {
            return Err(invalid("unterminated metadata transaction in snapshot"));
        }
        let state = self.state;
        let mut image = Node::directory();
        let release = if state.metadata == 0 {
            "Optional.empty".into()
        } else {
            format!("Optional[{}]", super::metadata_release(state.metadata)?)
        };
        let mut features = leaves(
            state
                .features
                .into_iter()
                .map(|(name, level)| (format!("finalized_{name}"), level.to_string()))
                .collect(),
        );
        features.insert("metadataVersion", Node::Leaf(release));
        image.insert("features", features);
        let mut cluster = Node::directory();
        cluster.insert(
            "brokers",
            leaves(
                state
                    .brokers
                    .into_iter()
                    .map(|(id, data)| Ok((id.to_string(), registration(&data, false)?)))
                    .collect::<Result<_>>()?,
            ),
        );
        cluster.insert(
            "controllers",
            leaves(
                state
                    .controllers
                    .into_iter()
                    .map(|(id, data)| Ok((id.to_string(), registration(&data, true)?)))
                    .collect::<Result<_>>()?,
            ),
        );
        image.insert("cluster", cluster);
        let mut by_id = Node::directory();
        let mut by_name = Node::directory();
        for (id, topic) in state.topics {
            let mut node = Node::directory();
            node.insert("id", Node::Leaf(id.clone()));
            node.insert("name", Node::Leaf(topic.name.clone()));
            for (id, data) in topic.partitions {
                node.insert(id.to_string(), Node::Leaf(partition(&data)?));
            }
            by_name.insert(topic.name, node.clone());
            by_id.insert(id, node);
        }
        let mut topics = Node::directory();
        topics.insert("byId", by_id);
        topics.insert("byName", by_name);
        image.insert("topics", topics);
        image.insert(
            "configs",
            Node::Directory(
                state
                    .configs
                    .into_iter()
                    .map(|(name, data)| (name, leaves(data)))
                    .collect(),
            ),
        );
        image.insert(
            "clientQuotas",
            Node::Directory(
                state
                    .quotas
                    .into_iter()
                    .map(|(name, data)| (name, leaves(data)))
                    .collect(),
            ),
        );
        image.insert(
            "acls",
            Node::Directory(BTreeMap::from([("byId".into(), leaves(state.acls))])),
        );
        let mut scram = Node::directory();
        let mut credentials = state.scram;
        for mechanism in ["SCRAM-SHA-256", "SCRAM-SHA-512"] {
            scram.insert(
                mechanism,
                leaves(credentials.remove(mechanism).unwrap_or_default()),
            );
        }
        image.insert("scram", scram);
        image.insert("delegationToken", leaves(state.tokens));
        image.insert(
            "producerIds",
            Node::Directory(BTreeMap::from([(
                "nextProducerId".into(),
                Node::Leaf(state.next_producer.to_string()),
            )])),
        );
        let time = chrono::DateTime::from_timestamp_millis(self.time)
            .ok_or_else(|| invalid("snapshot timestamp outside supported UTC range"))?;
        let time = format!(
            "{}[UTC]",
            time.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
        );
        image.insert(
            "provenance",
            Node::Leaf(format!(
                "offset {}, epoch {}, time {time}",
                self.offset, self.epoch
            )),
        );
        let local = leaves(BTreeMap::from([
            ("version".into(), env!("CARGO_PKG_VERSION").into()),
            (
                "commitId".into(),
                option_env!("GIT_COMMIT").unwrap_or("unknown").into(),
            ),
        ]));
        Ok(Node::Directory(BTreeMap::from([
            ("image".into(), image),
            ("local".into(), local),
        ])))
    }
}
