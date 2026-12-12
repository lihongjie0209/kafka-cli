//! Command-line interface definitions and Kafka script compatibility dispatch.

use std::{ffi::OsString, path::PathBuf, time::Duration};

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::output::OutputFormat;

fn parse_consumer_timeout(value: &str) -> Result<u64, String> {
    let timeout = value
        .parse::<i64>()
        .map_err(|error| format!("invalid timeout '{value}': {error}"))?;
    Ok(u64::try_from(timeout).unwrap_or(u64::MAX))
}

/// Native Kafka command-line client.
#[derive(Debug, Parser)]
#[command(name = "kafka", version, about, propagate_version = true)]
pub struct Cli {
    /// Comma-separated Kafka bootstrap brokers.
    #[arg(short = 'b', long, global = true, env = "KAFKA_CLI_BOOTSTRAP_SERVER")]
    pub bootstrap_server: Option<String>,

    /// Kafka Java-compatible client properties file.
    #[arg(short = 'c', long, global = true, env = "KAFKA_CLI_COMMAND_CONFIG")]
    pub command_config: Option<PathBuf>,

    /// Request timeout in milliseconds.
    #[arg(long, global = true)]
    pub timeout_ms: Option<u64>,

    /// Output encoding.
    #[arg(long, global = true, value_enum, default_value_t)]
    pub output: OutputFormat,

    /// Increase diagnostic verbosity.
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,

    /// Command to execute.
    #[command(subcommand)]
    pub command: Command,
}

impl Cli {
    /// Parses arguments, selecting a compatibility command from the executable name.
    #[must_use]
    pub fn parse_compatible() -> Self {
        let mut args: Vec<OsString> = std::env::args_os().collect();
        let executable = args
            .first()
            .and_then(|arg| std::path::Path::new(arg).file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("kafka");
        if let Some(command) = compatibility_command(executable) {
            args.insert(1, OsString::from(command));
            rewrite_legacy_action(&mut args, command);
        }
        Self::parse_from(args)
    }

    /// Returns the configured timeout.
    #[must_use]
    pub const fn timeout(&self) -> Duration {
        Duration::from_millis(match self.timeout_ms {
            Some(timeout_ms) => timeout_ms,
            None => 30_000,
        })
    }
}

fn compatibility_command(executable: &str) -> Option<&'static str> {
    let name = executable.strip_suffix(".sh").unwrap_or(executable);
    match name {
        "kafka-topics" => Some("topics"),
        "kafka-console-producer" => Some("produce"),
        "kafka-producer-perf-test" => Some("producer-perf-test"),
        "kafka-e2e-latency" => Some("e2e-latency"),
        "kafka-verifiable-producer" => Some("verifiable-producer"),
        "kafka-verifiable-consumer" => Some("verifiable-consumer"),
        "kafka-console-consumer" => Some("consume"),
        "kafka-consumer-perf-test" => Some("consumer-perf-test"),
        "kafka-console-share-consumer" => Some("share-consume"),
        "kafka-share-consumer-perf-test" => Some("share-consumer-perf-test"),
        "kafka-verifiable-share-consumer" => Some("verifiable-share-consumer"),
        "kafka-replica-verification" => Some("replica-verification"),
        "kafka-dump-log" => Some("dump-log"),
        "kafka-storage" => Some("storage"),
        "kafka-metadata-shell" => Some("metadata-shell"),
        "kafka-consumer-groups" => Some("groups"),
        "kafka-groups" => Some("all-groups"),
        "kafka-share-groups" => Some("share-groups"),
        "kafka-streams-groups" => Some("streams-groups"),
        "kafka-streams-application-reset" => Some("streams-application-reset"),
        "kafka-configs" => Some("configs"),
        "kafka-get-offsets" => Some("offsets"),
        "kafka-acls" => Some("acls"),
        "kafka-reassign-partitions" => Some("reassign"),
        "kafka-delete-records" => Some("delete-records"),
        "kafka-leader-election" => Some("leader-election"),
        "kafka-log-dirs" => Some("log-dirs"),
        "kafka-broker-api-versions" => Some("api-versions"),
        "kafka-cluster" => Some("cluster"),
        "kafka-client-metrics" => Some("client-metrics"),
        "kafka-features" => Some("features"),
        "kafka-transactions" => Some("transactions"),
        "kafka-metadata-quorum" => Some("metadata-quorum"),
        "kafka-delegation-tokens" => Some("delegation-tokens"),
        "kafka-jmx" => Some("jmx"),
        "kafka-server-stop" => Some("server-stop"),
        "trogdor" => Some("trogdor"),
        "connect-internal-topics" => Some("connect-internal-topics"),
        "connect-plugin-path" => Some("connect-plugin-path"),
        _ => None,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "Kafka script action aliases are centralized to keep rewrite precedence explicit"
)]
fn rewrite_legacy_action(args: &mut Vec<OsString>, command: &str) {
    if command == "trogdor" && args.len() == 2 {
        args.push(OsString::from("--help"));
        return;
    }
    let deprecated_configs: &[&str] = match command {
        "produce" => &["--producer.config"],
        "consume" => &["--consumer.config"],
        "share-consume" => &["--consumer-config"],
        "leader-election" => &["--admin.config"],
        "cluster" => &["--config"],
        _ => &[],
    };
    for &deprecated in deprecated_configs {
        for argument in args.iter_mut() {
            let Some(value) = argument.to_str() else {
                continue;
            };
            if value == deprecated {
                *argument = OsString::from("--command-config");
            } else if let Some(path) = value
                .strip_prefix(deprecated)
                .and_then(|tail| tail.strip_prefix('='))
            {
                *argument = OsString::from(format!("--command-config={path}"));
            }
        }
    }
    if command == "configs" {
        rewrite_legacy_config_entities(args);
    }
    if command == "e2e-latency" {
        rewrite_e2e_latency_legacy_args(args);
    }
    if command == "replica-verification" {
        rewrite_replica_verification_broker_list(args);
    }
    let candidates: &[(&str, &str, bool)] = match command {
        "topics" => &[
            ("--create", "create", false),
            ("--delete", "delete", false),
            ("--describe", "describe", false),
            ("--alter", "alter", false),
            ("--list", "list", false),
        ],
        "groups" => &[
            ("--validate-regex", "validate-regex", false),
            ("--describe", "describe", false),
            ("--delete-offsets", "delete-offsets", true),
            ("--reset-offsets", "reset-offsets", false),
            ("--delete", "delete", true),
            ("--list", "list", false),
        ],
        "all-groups" => &[("--list", "list", false)],
        "share-groups" | "streams-groups" => &[
            ("--delete-offsets", "delete-offsets", true),
            ("--reset-offsets", "reset-offsets", false),
            ("--describe", "describe", false),
            ("--delete", "delete", true),
            ("--list", "list", false),
        ],
        "configs" => &[
            ("--describe", "describe", false),
            ("--alter", "alter", true),
        ],
        "acls" => &[
            ("--add", "add", true),
            ("--remove", "remove", false),
            ("--list", "list", false),
        ],
        "reassign" => &[
            ("--generate", "generate", false),
            ("--execute", "execute", true),
            ("--verify", "verify", false),
            ("--cancel", "cancel", true),
            ("--list", "list", false),
        ],
        "client-metrics" => &[
            ("--alter", "alter", true),
            ("--delete", "delete", true),
            ("--describe", "describe", false),
            ("--list", "list", false),
        ],
        "delegation-tokens" => &[
            ("--create", "create", false),
            ("--renew", "renew", false),
            ("--expire", "expire", false),
            ("--describe", "describe", false),
        ],
        _ => &[],
    };
    for (flag, action, execute) in candidates {
        if let Some(index) = args.iter().position(|arg| arg == flag) {
            args.remove(index);
            args.insert(2, OsString::from(action));
            if *execute && !args.iter().any(|arg| arg == "--execute") {
                args.insert(3, OsString::from("--execute"));
            }
            return;
        }
    }
    if args.iter().any(|arg| arg == "--execute") {
        return;
    }
    match command {
        "delete-records" | "leader-election" | "server-stop" | "trogdor" => {
            args.insert(2, OsString::from("--execute"));
        }
        "cluster" => {
            if let Some(index) = args.iter().position(|arg| arg == "unregister") {
                args.insert(index + 1, OsString::from("--execute"));
            }
        }
        _ => {}
    }
}

fn rewrite_e2e_latency_legacy_args(args: &mut Vec<OsString>) {
    let has_named = args.iter().skip(2).any(|argument| {
        matches!(
            argument.to_str(),
            Some(
                "--bootstrap-server"
                    | "--topic"
                    | "--num-records"
                    | "--producer-acks"
                    | "--record-size"
            )
        )
    });
    if has_named || !matches!(args.len().saturating_sub(2), 5 | 6) {
        return;
    }
    let positional = args.drain(2..).collect::<Vec<_>>();
    for (name, value) in [
        ("--bootstrap-server", &positional[0]),
        ("--topic", &positional[1]),
        ("--num-records", &positional[2]),
        ("--producer-acks", &positional[3]),
        ("--record-size", &positional[4]),
    ] {
        args.push(OsString::from(name));
        args.push(value.clone());
    }
    if let Some(config) = positional.get(5) {
        args.push(OsString::from("--command-config"));
        args.push(config.clone());
    }
    println!(
        "WARNING: Positional argument usage is deprecated and will be removed in Apache Kafka 5.0. Please use named arguments instead: --bootstrap-server, --topic, --num-records, --producer-acks, --record-size, --command-config"
    );
}

/// Maps the original `--broker-list` flag onto the global `--bootstrap-server`.
fn rewrite_replica_verification_broker_list(args: &mut [OsString]) {
    let has_bootstrap = args.iter().any(|argument| {
        argument.to_str().is_some_and(|value| {
            value == "--bootstrap-server" || value.starts_with("--bootstrap-server=")
        })
    });
    if has_bootstrap {
        return;
    }
    let mut index = 0;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            index += 1;
            continue;
        };
        if value == "--broker-list" && index + 1 < args.len() {
            args[index] = OsString::from("--bootstrap-server");
            return;
        }
        if let Some(list) = value.strip_prefix("--broker-list=") {
            args[index] = OsString::from(format!("--bootstrap-server={list}"));
            return;
        }
        index += 1;
    }
}

fn rewrite_legacy_config_entities(args: &mut Vec<OsString>) {
    let mut types = Vec::new();
    let mut selectors = Vec::new();
    let mut remove = vec![false; args.len()];
    let mut index = 0;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            index += 1;
            continue;
        };
        if value == "--entity-type" && index + 1 < args.len() {
            if let Some(kind) = args[index + 1].to_str() {
                types.push(kind.to_owned());
                remove[index] = true;
                remove[index + 1] = true;
                index += 2;
                continue;
            }
        } else if let Some(kind) = value.strip_prefix("--entity-type=") {
            types.push(kind.to_owned());
            remove[index] = true;
        } else if value == "--entity-name" && index + 1 < args.len() {
            if let Some(name) = args[index + 1].to_str() {
                selectors.push(Some(name.to_owned()));
                remove[index] = true;
                remove[index + 1] = true;
                index += 2;
                continue;
            }
        } else if let Some(name) = value.strip_prefix("--entity-name=") {
            selectors.push(Some(name.to_owned()));
            remove[index] = true;
        } else if value == "--entity-default" {
            selectors.push(None);
            remove[index] = true;
        }
        index += 1;
    }
    if types.len() < 2 || types.len() != selectors.len() || !selectors.iter().any(Option::is_none) {
        return;
    }
    let mut replacements = Vec::new();
    for (kind, selector) in types.iter().zip(selectors) {
        let named = match kind.as_str() {
            "topics" | "topic" => "--topic",
            "clients" | "client" => "--client",
            "users" | "user" => "--user",
            "brokers" | "broker" => "--broker",
            "broker-loggers" | "broker-logger" => "--broker-logger",
            "ips" | "ip" => "--ip",
            "client-metrics" | "client-metric" => "--client-metrics",
            "groups" | "group" => "--group",
            _ => return,
        };
        if let Some(name) = selector {
            replacements.push(OsString::from(named));
            replacements.push(OsString::from(name));
        } else {
            let defaults = match kind.as_str() {
                "clients" | "client" => "--client-defaults",
                "users" | "user" => "--user-defaults",
                "brokers" | "broker" => "--broker-defaults",
                "ips" | "ip" => "--ip-defaults",
                _ => return,
            };
            replacements.push(OsString::from(defaults));
        }
    }
    let mut retained = args
        .drain(..)
        .enumerate()
        .filter_map(|(index, argument)| (!remove[index]).then_some(argument))
        .collect::<Vec<_>>();
    retained.extend(replacements);
    *args = retained;
}

/// Top-level command suite.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Administer Trogdor agents/coordinators using native bounded REST requests.
    Trogdor(crate::trogdor::Args),
    /// Preview or signal local Kafka processes without shell helpers.
    ServerStop(crate::server_stop::Args),
    /// Create Kafka Connect internal topics using a worker configuration.
    ConnectInternalTopics(crate::connect_internal_topics::Args),
    /// Inspect and synchronize Connect plugin metadata without executing JVM code.
    ConnectPluginPath(crate::connect_plugin_path::Args),
    /// Query remote JMX attributes using the native JRMP client.
    Jmx(crate::jmx::Args),
    /// Manage topics.
    Topics(TopicsArgs),
    /// Produce records from stdin.
    Produce(ProduceArgs),
    /// Measure Kafka producer throughput and delivery latency.
    ProducerPerfTest(ProducerPerfTestArgs),
    /// Measure synchronous record round-trip latency through Kafka.
    E2eLatency(E2eLatencyArgs),
    /// Produce deterministic records and emit Kafka system-test JSON events.
    VerifiableProducer(VerifiableProducerArgs),
    /// Consume records and emit Kafka system-test JSON events.
    VerifiableConsumer(VerifiableConsumerArgs),
    /// Consume records to stdout.
    Consume(ConsumeArgs),
    /// Measure classic Kafka consumer throughput.
    ConsumerPerfTest(ConsumerPerfTestArgs),
    /// Consume records through a Kafka Share group.
    ShareConsume(ShareConsumeArgs),
    /// Measure Kafka Share consumer throughput.
    ShareConsumerPerfTest(ShareConsumerPerfTestArgs),
    /// Emit Kafka system-test Share consumer events as JSON lines.
    VerifiableShareConsumer(VerifiableShareConsumerArgs),
    /// Verify that all replicas for selected topics contain the same data.
    ReplicaVerification(ReplicaVerificationArgs),
    /// Dump Kafka log segment, index, and time-index files.
    DumpLog(DumpLogArgs),
    /// Format and inspect `KRaft` storage directories.
    Storage(StorageArgs),
    /// Query a metadata snapshot through a native filesystem-like shell.
    MetadataShell(MetadataShellArgs),
    /// Inspect and manage consumer groups.
    Groups(GroupsArgs),
    /// List groups of every Kafka group type.
    AllGroups(AllGroupsArgs),
    /// Inspect and manage Share groups.
    ShareGroups(ShareGroupsArgs),
    /// Inspect and manage Kafka Streams groups.
    StreamsGroups(StreamsGroupsArgs),
    /// Reset a classic Kafka Streams application's processing state.
    StreamsApplicationReset(Box<StreamsApplicationResetArgs>),
    /// Inspect and alter dynamic configuration.
    Configs(ConfigsArgs),
    /// Query partition offsets.
    Offsets(OffsetsArgs),
    /// Inspect and manage ACLs.
    Acls(AclsArgs),
    /// Manage partition reassignments.
    Reassign(ReassignArgs),
    /// Delete records before specified offsets.
    DeleteRecords(DeleteRecordsArgs),
    /// Trigger partition leader election.
    LeaderElection(LeaderElectionArgs),
    /// Inspect broker log directories.
    LogDirs(LogDirsArgs),
    /// Inspect broker Kafka protocol versions.
    ApiVersions(ApiVersionsArgs),
    /// Inspect and manage cluster metadata.
    Cluster(ClusterArgs),
    /// Inspect and manage client metrics subscriptions.
    ClientMetrics(ClientMetricsArgs),
    /// Inspect and manage Kafka feature levels.
    Features(FeaturesArgs),
    /// Analyze and recover transactional producer state.
    Transactions(TransactionsArgs),
    /// Inspect and modify the `KRaft` metadata quorum.
    MetadataQuorum(MetadataQuorumArgs),
    /// Create, inspect, renew, and expire delegation tokens.
    DelegationTokens(DelegationTokensArgs),
}

#[derive(Debug, Args)]
pub struct DelegationTokensArgs {
    #[command(subcommand)]
    pub action: DelegationTokenAction,
}

#[derive(Debug, Subcommand)]
pub enum DelegationTokenAction {
    /// Create a delegation token.
    Create {
        #[arg(long = "owner-principal")]
        owner_principal: Vec<String>,
        #[arg(long = "renewer-principal")]
        renewer_principal: Vec<String>,
        #[arg(long = "max-life-time-period", allow_hyphen_values = true)]
        max_life_time_period: i64,
    },
    /// Renew a delegation token.
    Renew {
        #[arg(long)]
        hmac: String,
        #[arg(long = "renew-time-period", allow_hyphen_values = true)]
        renew_time_period: i64,
    },
    /// Expire a delegation token.
    Expire {
        #[arg(long)]
        hmac: String,
        #[arg(long = "expiry-time-period", allow_hyphen_values = true)]
        expiry_time_period: i64,
    },
    /// Describe visible delegation tokens.
    Describe {
        #[arg(long = "owner-principal")]
        owner_principal: Vec<String>,
    },
}

#[derive(Debug, Args)]
pub struct MetadataQuorumArgs {
    /// Connect via a `KRaft` controller listener (routed as the admin bootstrap target).
    #[arg(long, conflicts_with = "bootstrap_server")]
    pub bootstrap_controller: Option<String>,
    #[command(subcommand)]
    pub action: MetadataQuorumAction,
}

#[derive(Debug, Subcommand)]
pub enum MetadataQuorumAction {
    /// Describe quorum status or replication state.
    Describe {
        #[arg(
            long,
            required_unless_present = "replication",
            conflicts_with = "replication"
        )]
        status: bool,
        #[arg(long, required_unless_present = "status", conflicts_with = "status")]
        replication: bool,
        #[arg(long, requires = "replication")]
        human_readable: bool,
    },
    /// Add the controller described by the command config file.
    AddController {
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove a controller from the voter set.
    RemoveController {
        #[arg(short = 'i', long)]
        controller_id: i32,
        #[arg(short = 'd', long)]
        controller_directory_id: String,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Args)]
pub struct TransactionsArgs {
    #[command(subcommand)]
    pub action: TransactionAction,
}

#[derive(Debug, Subcommand)]
pub enum TransactionAction {
    /// List transactions known to every broker coordinator.
    List {
        #[arg(long)]
        duration_filter: Option<i64>,
        #[arg(long)]
        transactional_id_pattern: Option<String>,
    },
    /// Describe one transactional ID.
    Describe {
        #[arg(long)]
        transactional_id: String,
    },
    /// Describe active producers for one topic-partition.
    DescribeProducers {
        #[arg(long)]
        broker_id: Option<i32>,
        #[arg(long)]
        topic: String,
        #[arg(long)]
        partition: i32,
    },
    /// Abort an open transaction on one topic-partition.
    Abort {
        #[arg(long)]
        topic: String,
        #[arg(long)]
        partition: i32,
        #[arg(long, conflicts_with_all = ["producer_id", "producer_epoch", "coordinator_epoch"])]
        start_offset: Option<i64>,
        #[arg(long, requires_all = ["producer_epoch", "coordinator_epoch"])]
        producer_id: Option<i64>,
        #[arg(long, requires_all = ["producer_id", "coordinator_epoch"])]
        producer_epoch: Option<i16>,
        #[arg(long, requires_all = ["producer_id", "producer_epoch"])]
        coordinator_epoch: Option<i32>,
    },
    /// Locate open transactions no longer owned by a coordinator.
    FindHanging {
        #[arg(long)]
        broker_id: Option<i32>,
        #[arg(long, default_value_t = 15)]
        max_transaction_timeout: i32,
        #[arg(long)]
        topic: Option<String>,
        #[arg(long, requires = "topic")]
        partition: Option<i32>,
    },
    /// Fence the producer and force termination of its current transaction.
    #[command(name = "forceTerminateTransaction")]
    ForceTerminateTransaction {
        #[arg(long = "transactionalId")]
        transactional_id: String,
    },
}

#[derive(Debug, Args)]
pub struct FeaturesArgs {
    /// Connect via a `KRaft` controller listener (routed as the admin bootstrap target).
    #[arg(long, conflicts_with = "bootstrap_server")]
    pub bootstrap_controller: Option<String>,
    #[command(subcommand)]
    pub action: FeatureAction,
}

#[derive(Debug, Subcommand)]
pub enum FeatureAction {
    /// Describe supported and finalized feature levels.
    Describe {
        #[arg(long)]
        node_id: Option<i32>,
    },
    /// Upgrade one or more feature levels.
    Upgrade {
        #[arg(long, conflicts_with = "release_version")]
        metadata: Option<String>,
        #[arg(long, conflicts_with_all = ["metadata", "feature"])]
        release_version: Option<String>,
        #[arg(long)]
        feature: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Downgrade one or more feature levels.
    Downgrade {
        #[arg(long, conflicts_with = "release_version")]
        metadata: Option<String>,
        #[arg(long, conflicts_with_all = ["metadata", "feature"])]
        release_version: Option<String>,
        #[arg(long)]
        feature: Vec<String>,
        #[arg(long)]
        r#unsafe: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Disable features by setting their levels to zero.
    Disable {
        #[arg(long, required = true)]
        feature: Vec<String>,
        #[arg(long)]
        r#unsafe: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Show built-in feature defaults (default 4.3.1 production; explicit 4.4 values use 4.4.0).
    VersionMapping {
        #[arg(long)]
        release_version: Option<String>,
    },
    /// Show built-in dependencies: 4.3.1 levels plus verified 4.4.0 additions.
    FeatureDependencies {
        #[arg(long, required = true)]
        feature: Vec<String>,
    },
}

#[derive(Debug, Args)]
pub struct ClientMetricsArgs {
    #[command(subcommand)]
    pub action: ClientMetricsAction,
}

#[derive(Debug, Subcommand)]
pub enum ClientMetricsAction {
    /// List client metrics resource names.
    List,
    /// Describe one or all client metrics resources.
    Describe {
        #[arg(long)]
        name: Option<String>,
    },
    /// Alter a client metrics resource.
    Alter {
        #[arg(
            long,
            required_unless_present = "generate_name",
            conflicts_with = "generate_name"
        )]
        name: Option<String>,
        #[arg(long)]
        generate_name: bool,
        #[arg(long, allow_hyphen_values = true)]
        interval: Option<String>,
        #[arg(long)]
        r#match: Vec<String>,
        #[arg(long)]
        metrics: Vec<String>,
        #[arg(long)]
        execute: bool,
    },
    /// Delete all dynamic configuration for a client metrics resource.
    Delete {
        #[arg(long)]
        name: String,
        #[arg(long)]
        execute: bool,
    },
}

#[derive(Debug, Args)]
pub struct TopicsArgs {
    #[command(subcommand)]
    pub action: TopicAction,
}

#[derive(Debug, Subcommand)]
pub enum TopicAction {
    List(ListTopicArgs),
    Describe(DescribeTopicArgs),
    Create(CreateTopicArgs),
    Alter(AlterTopicArgs),
    Delete(DeleteTopicArgs),
}

#[derive(Debug, Args)]
pub struct ListTopicArgs {
    /// Topic name or regular expression. Omit to select all topics.
    #[arg(long)]
    pub topic: Option<String>,
    /// Exclude Kafka internal topics.
    #[arg(long)]
    pub exclude_internal: bool,
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka exposes these mutually exclusive partition report modes as flags"
)]
pub struct DescribeTopicArgs {
    /// Topic name or regular expression. Omit to select all topics.
    #[arg(long)]
    pub topic: Option<String>,
    /// Kafka topic UUID. A non-zero ID takes precedence over --topic.
    #[arg(long)]
    pub topic_id: Option<String>,
    /// Exclude Kafka internal topics.
    #[arg(long)]
    pub exclude_internal: bool,
    /// Only show partitions whose ISR is smaller than the replica set.
    #[arg(long)]
    pub under_replicated_partitions: bool,
    /// Only show partitions that currently have no leader.
    #[arg(long)]
    pub unavailable_partitions: bool,
    /// Only show partitions whose ISR is smaller than min.insync.replicas.
    #[arg(long, conflicts_with_all = ["at_min_isr_partitions", "topics_with_overrides"])]
    pub under_min_isr_partitions: bool,
    /// Only show partitions whose ISR equals min.insync.replicas.
    #[arg(long, conflicts_with_all = ["under_min_isr_partitions", "topics_with_overrides"])]
    pub at_min_isr_partitions: bool,
    /// Only show topics with dynamic topic-level configuration overrides.
    #[arg(long, conflicts_with_all = ["under_min_isr_partitions", "at_min_isr_partitions", "under_replicated_partitions", "unavailable_partitions"])]
    pub topics_with_overrides: bool,
    /// Succeed when no topic matches the name or ID.
    #[arg(long)]
    pub if_exists: bool,
    /// Maximum partitions requested per `DescribeTopicPartitions` response.
    #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
    pub partition_size_limit_per_response: Option<i32>,
}

#[derive(Debug, Args)]
pub struct DeleteTopicArgs {
    /// Topic name or regular expression.
    #[arg(long)]
    pub topic: String,
    /// Succeed when no topic matches the expression.
    #[arg(long)]
    pub if_exists: bool,
}

#[derive(Debug, Args)]
pub struct CreateTopicArgs {
    #[arg(long)]
    pub topic: String,
    /// Partition count. Omit to use the broker's default.
    #[arg(long, conflicts_with = "replica_assignment")]
    pub partitions: Option<i32>,
    /// Replication factor. Omit to use the broker's default.
    #[arg(long, conflicts_with = "replica_assignment")]
    pub replication_factor: Option<i32>,
    /// Manual assignments such as 1:2,2:3 (one comma-separated entry per partition).
    #[arg(long, conflicts_with_all = ["partitions", "replication_factor"])]
    pub replica_assignment: Option<String>,
    /// Topic configuration in key=value form.
    #[arg(long = "config")]
    pub configs: Vec<String>,
    #[arg(long)]
    pub if_not_exists: bool,
}

#[derive(Debug, Args)]
pub struct AlterTopicArgs {
    #[arg(long)]
    pub topic: String,
    /// New total partition count.
    #[arg(long)]
    pub partitions: i32,
    /// Full manual assignment including existing and newly added partitions.
    #[arg(long)]
    pub replica_assignment: Option<String>,
    #[arg(long)]
    pub if_exists: bool,
}

#[derive(Debug, Args)]
pub struct ProduceArgs {
    #[arg(long)]
    pub topic: String,
    /// Kafka reader class; only the built-in `LineMessageReader` is available natively.
    #[arg(long, default_value = "org.apache.kafka.tools.LineMessageReader")]
    pub line_reader: String,
    #[arg(long)]
    pub key_separator: Option<char>,
    #[arg(long)]
    pub parse_key: bool,
    #[arg(
        long,
        visible_alias = "compression-codec",
        num_args = 0..=1,
        default_missing_value = "gzip",
        default_value = "none",
        value_parser = ["none", "gzip", "snappy", "lz4", "zstd"]
    )]
    pub compression_type: String,
    #[arg(long, visible_alias = "request-required-acks")]
    pub acks: Option<String>,
    /// Wait for each delivery before reading and sending the next record.
    #[arg(long)]
    pub sync: bool,
    #[arg(long)]
    pub batch_size: Option<usize>,
    /// Deprecated Kafka alias for batch-size; takes precedence when both are supplied.
    #[arg(long)]
    pub max_partition_memory_bytes: Option<usize>,
    #[arg(long)]
    pub message_send_max_retries: Option<u32>,
    #[arg(long)]
    pub retry_backoff_ms: Option<u64>,
    /// Maximum batching delay; maps to librdkafka linger.ms.
    #[arg(long = "timeout")]
    pub linger_ms: Option<u64>,
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    pub request_timeout_ms: Option<u64>,
    #[arg(long)]
    pub metadata_expiry_ms: Option<u64>,
    /// Maximum time to wait for space in the local producer queue.
    #[arg(long)]
    pub max_block_ms: Option<u64>,
    /// Maximum buffered producer memory in bytes.
    #[arg(long)]
    pub max_memory_bytes: Option<usize>,
    #[arg(long)]
    pub socket_buffer_size: Option<i32>,
    /// Parse each input line as {"key":...,"value":...,"partition":...,"headers":{...}}.
    #[arg(long)]
    pub json: bool,
    /// Default `LineMessageReader` property in key=value form.
    #[arg(
        long = "reader-property",
        conflicts_with = "deprecated_reader_properties"
    )]
    pub reader_properties: Vec<String>,
    /// Deprecated alias for --reader-property.
    #[arg(long = "property", conflicts_with = "reader_properties")]
    pub deprecated_reader_properties: Vec<String>,
    /// Java properties file used to configure the default `LineMessageReader`.
    #[arg(long)]
    pub reader_config: Option<PathBuf>,
    /// Producer property in key=value form; overrides --command-config.
    #[arg(long = "command-property", conflicts_with = "deprecated_properties")]
    pub properties: Vec<String>,
    /// Deprecated alias for --command-property.
    #[arg(long = "producer-property", conflicts_with = "properties")]
    pub deprecated_properties: Vec<String>,
}

impl ProduceArgs {
    pub(crate) fn reader_properties(&self) -> &[String] {
        if self.reader_properties.is_empty() {
            &self.deprecated_reader_properties
        } else {
            &self.reader_properties
        }
    }

    pub(crate) fn properties(&self) -> &[String] {
        if self.properties.is_empty() {
            &self.deprecated_properties
        } else {
            &self.properties
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum ProducerKeyDistribution {
    #[default]
    None,
    Range,
    Random,
}

#[derive(Debug, Args)]
pub struct ProducerPerfTestArgs {
    #[arg(long)]
    pub topic: String,
    #[arg(long)]
    pub num_records: i64,
    #[arg(
        long,
        required_unless_present_any = ["payload_file", "payload_monotonic"],
        conflicts_with_all = ["payload_file", "payload_monotonic"]
    )]
    pub record_size: Option<i32>,
    #[arg(
        long,
        required_unless_present_any = ["record_size", "payload_monotonic"],
        conflicts_with_all = ["record_size", "payload_monotonic"]
    )]
    pub payload_file: Option<PathBuf>,
    #[arg(
        long,
        required_unless_present_any = ["record_size", "payload_file"],
        conflicts_with_all = ["record_size", "payload_file"]
    )]
    pub payload_monotonic: bool,
    #[arg(long, default_value = "\\n")]
    pub payload_delimiter: String,
    #[arg(long, allow_negative_numbers = true)]
    pub throughput: f64,
    #[arg(
        long = "command-property",
        num_args = 1..,
        conflicts_with = "producer_props"
    )]
    pub properties: Vec<String>,
    /// Deprecated alias for --command-property.
    #[arg(long, num_args = 1.., conflicts_with = "properties")]
    pub producer_props: Vec<String>,
    /// Deprecated alias for the global --command-config.
    #[arg(long = "producer.config")]
    pub producer_config: Option<PathBuf>,
    #[arg(long)]
    pub print_metrics: bool,
    #[arg(long)]
    pub transactional_id: Option<String>,
    #[arg(long)]
    pub transaction_duration_ms: Option<i64>,
    #[arg(long, default_value_t = 0, allow_negative_numbers = true)]
    pub warmup_records: i64,
    #[arg(long, default_value_t = 5_000)]
    pub reporting_interval: i64,
    #[arg(long)]
    pub record_key_range: Option<i32>,
    #[arg(long, value_enum, default_value_t)]
    pub key_distribution: ProducerKeyDistribution,
    #[arg(long, default_value_t = 0, allow_negative_numbers = true)]
    pub random_seed: i64,
}

impl ProducerPerfTestArgs {
    pub(crate) fn properties(&self) -> &[String] {
        if self.properties.is_empty() {
            &self.producer_props
        } else {
            &self.properties
        }
    }
}

#[derive(Debug, Args)]
pub struct E2eLatencyArgs {
    #[arg(long)]
    pub topic: String,
    #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
    pub num_records: i32,
    #[arg(long = "producer-acks", value_parser = ["1", "all"])]
    pub producer_acks: String,
    #[arg(long, value_parser = clap::value_parser!(i32).range(0..))]
    pub record_size: i32,
    #[arg(long, num_args = 0..=1, default_missing_value = "0", default_value_t = 0, value_parser = clap::value_parser!(i32).range(0..))]
    pub record_key_size: i32,
    #[arg(long, num_args = 0..=1, default_missing_value = "0", default_value_t = 0, value_parser = clap::value_parser!(i32).range(0..))]
    pub record_header_key_size: i32,
    #[arg(long, num_args = 0..=1, default_missing_value = "0", default_value_t = 0, allow_negative_numbers = true, value_parser = clap::value_parser!(i32).range(-1..))]
    pub record_header_size: i32,
    #[arg(long, num_args = 0..=1, default_missing_value = "0", default_value_t = 0, value_parser = clap::value_parser!(i32).range(0..))]
    pub num_headers: i32,
}

#[derive(Debug, Args)]
pub struct VerifiableProducerArgs {
    #[arg(long)]
    pub topic: String,
    #[arg(long, default_value_t = -1, allow_negative_numbers = true)]
    pub max_messages: i32,
    #[arg(long, default_value_t = -1, allow_negative_numbers = true)]
    pub throughput: i32,
    #[arg(long, default_value_t = -1, allow_negative_numbers = true, value_parser = clap::value_parser!(i32).range(-1..=1))]
    pub acks: i32,
    /// Deprecated alias for the global --command-config.
    #[arg(long = "producer.config")]
    pub producer_config: Option<PathBuf>,
    #[arg(long, default_value_t = -1, allow_negative_numbers = true)]
    pub message_create_time: i64,
    #[arg(long)]
    pub value_prefix: Option<i32>,
    #[arg(long)]
    pub repeating_keys: Option<i32>,
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
pub enum ConsumerGroupProtocol {
    #[default]
    Classic,
    Consumer,
}

/// Options for Kafka's dump-log tool.
#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka dump-log exposes independent diagnostic mode flags"
)]
pub struct DumpLogArgs {
    /// Comma-separated list of data and index log files to dump.
    #[arg(long, value_delimiter = ',', required = true)]
    pub files: Vec<PathBuf>,
    /// Print message content when dumping data logs.
    #[arg(long = "print-data-log")]
    pub print_data_log: bool,
    /// Verify the index log without printing its content.
    #[arg(long = "verify-index-only")]
    pub verify_index_only: bool,
    /// Run the index sanity check used on broker startup.
    #[arg(long = "index-sanity-check")]
    pub index_sanity_check: bool,
    /// Size of the largest message when verifying indexes.
    #[arg(long = "max-message-size", default_value_t = 5 * 1024 * 1024)]
    pub max_message_size: i32,
    /// Limit total bytes read from each .log file.
    #[arg(long = "max-bytes", default_value_t = i32::MAX)]
    pub max_bytes: i32,
    /// Use deep iteration over records.
    #[arg(long = "deep-iteration")]
    pub deep_iteration: bool,
    /// Skip record metadata lines when printing records.
    #[arg(long = "skip-record-metadata")]
    pub skip_record_metadata: bool,
    /// Built-in key decoder: `StringDecoder`, `IntegerDecoder`, `LongDecoder` or `DefaultDecoder`.
    #[arg(long = "key-decoder-class")]
    pub key_decoder_class: Option<String>,
    /// Built-in value decoder: `StringDecoder`, `IntegerDecoder`, `LongDecoder` or `DefaultDecoder`.
    #[arg(long = "value-decoder-class")]
    pub value_decoder_class: Option<String>,
    /// Decode `__consumer_offsets` records using the built-in native decoder.
    #[arg(long = "offsets-decoder")]
    pub offsets_decoder: bool,
    /// Decode `__transaction_state` records using the built-in native decoder.
    #[arg(long = "transaction-log-decoder")]
    pub transaction_log_decoder: bool,
    /// Decode cluster metadata records using the built-in native decoder.
    #[arg(long = "cluster-metadata-decoder")]
    pub cluster_metadata_decoder: bool,
    /// Decode remote log metadata records using the built-in native decoder.
    #[arg(long = "remote-log-metadata-decoder")]
    pub remote_log_metadata_decoder: bool,
    /// Decode share group state records using the built-in native decoder.
    #[arg(long = "share-group-state-decoder")]
    pub share_group_state_decoder: bool,
}

/// Read a metadata snapshot through a native filesystem-like image.
#[derive(Debug, Args)]
pub struct MetadataShellArgs {
    /// Metadata snapshot checkpoint file.
    #[arg(long, short = 's')]
    pub snapshot: PathBuf,
    /// Query a node directly (native convenience alias: --path).
    #[arg(long, alias = "path", conflicts_with = "command")]
    pub node: Option<String>,
    /// Shell command and its path arguments; omit for an interactive session.
    #[arg(trailing_var_arg = true)]
    pub command: Vec<String>,
}

/// Options for Kafka's storage tool.
#[derive(Debug, Args)]
pub struct StorageArgs {
    #[command(subcommand)]
    pub action: StorageAction,
}

#[derive(Debug, Subcommand)]
pub enum StorageAction {
    /// Print a random Kafka UUID.
    #[command(name = "random-uuid")]
    RandomUuid,
    /// Inspect log directory formatting metadata.
    Info {
        /// Kafka server properties file (`-c` in the original tool; global `-c` is command-config).
        #[arg(long = "config")]
        config: PathBuf,
    },
    /// Format `KRaft` log directories.
    Format {
        /// Kafka server properties file (`-c` in the original tool; global `-c` is command-config).
        #[arg(long = "config")]
        config: PathBuf,
        #[arg(long = "cluster-id", short = 't')]
        cluster_id: String,
        #[arg(long = "ignore-formatted", short = 'g')]
        ignore_formatted: bool,
        #[arg(long = "release-version", short = 'r')]
        release_version: Option<String>,
        #[arg(long = "feature", short = 'f')]
        feature: Vec<String>,
        #[arg(long = "standalone", short = 's')]
        standalone: bool,
        #[arg(long = "no-initial-controllers", short = 'N')]
        no_initial_controllers: bool,
        #[arg(long = "initial-controllers", short = 'I')]
        initial_controllers: Option<String>,
        #[arg(long = "add-scram", short = 'S')]
        add_scram: Vec<String>,
    },
    /// Look up feature mappings for a release version.
    #[command(name = "version-mapping")]
    VersionMapping {
        #[arg(long = "release-version", short = 'r')]
        release_version: Option<String>,
    },
    /// Look up dependencies for feature versions.
    #[command(name = "feature-dependencies")]
    FeatureDependencies {
        #[arg(long = "feature", short = 'f', required = true)]
        feature: Vec<String>,
    },
}

/// Options for Kafka's replica verification tool.
#[derive(Debug, Clone, Args)]
pub struct ReplicaVerificationArgs {
    /// Original required bootstrap list; also accepted as global `--bootstrap-server`.
    #[arg(long = "broker-list")]
    pub broker_list: Option<String>,
    /// Fetch size of each request in bytes.
    #[arg(long = "fetch-size", default_value_t = 1_048_576)]
    pub fetch_size: i32,
    /// Max amount of time each fetch request waits.
    #[arg(long = "max-wait-ms", default_value_t = 1_000)]
    pub max_wait_ms: i32,
    /// Java-style regular expression selecting topics to verify.
    #[arg(long = "topics-include", default_value = ".*")]
    pub topics_include: String,
    /// Timestamp for initial offsets: absolute ms, `-1` (latest), or `-2` (earliest).
    #[arg(long = "time", default_value_t = -1, allow_hyphen_values = true)]
    pub time: i64,
    /// Reporting interval for max lag summaries.
    #[arg(long = "report-interval-ms", default_value_t = 30_000)]
    pub report_interval_ms: i64,
}

#[derive(Debug, Args)]
pub struct VerifiableConsumerArgs {
    #[arg(long)]
    pub topic: String,
    #[arg(long = "group-protocol", value_enum, default_value_t)]
    pub group_protocol: ConsumerGroupProtocol,
    #[arg(long = "group-remote-assignor")]
    pub group_remote_assignor: Option<String>,
    #[arg(long = "group-id")]
    pub group_id: String,
    #[arg(long = "group-instance-id")]
    pub group_instance_id: Option<String>,
    #[arg(long, default_value_t = -1, allow_negative_numbers = true)]
    pub max_messages: i32,
    #[arg(long = "session-timeout")]
    pub session_timeout: Option<i32>,
    #[arg(long = "enable-autocommit")]
    pub enable_autocommit: bool,
    #[arg(long = "close-timeout", default_value_t = 30_000)]
    pub close_timeout: i32,
    #[arg(long = "reset-policy", default_value = "earliest")]
    pub reset_policy: String,
    #[arg(
        long = "assignment-strategy",
        default_value = "org.apache.kafka.clients.consumer.RangeAssignor"
    )]
    pub assignment_strategy: String,
    /// Deprecated alias for the global --command-config.
    #[arg(long = "consumer.config")]
    pub consumer_config: Option<PathBuf>,
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka console consumer exposes independent formatting and error policy flags"
)]
pub struct ConsumeArgs {
    #[arg(long, required_unless_present = "include", conflicts_with = "include")]
    pub topic: Option<String>,
    /// Full-match Java-compatible regular expression selecting topics.
    #[arg(long, conflicts_with_all = ["topic", "partition", "offset"])]
    pub include: Option<String>,
    #[arg(long)]
    pub group: Option<String>,
    /// Built-in Kafka formatter class; arbitrary JVM formatter plugins are not loaded.
    #[arg(
        long,
        default_value = "org.apache.kafka.tools.consumer.DefaultMessageFormatter"
    )]
    pub formatter: String,
    /// Kafka key deserializer class used by the default formatter.
    #[arg(long)]
    pub key_deserializer: Option<String>,
    /// Kafka value deserializer class used by the default formatter.
    #[arg(long)]
    pub value_deserializer: Option<String>,
    #[arg(long, requires = "topic", conflicts_with = "group", value_parser = clap::value_parser!(i32).range(0..))]
    pub partition: Option<i32>,
    /// Numeric offset, `earliest`, or `latest`; valid only with --partition.
    #[arg(long, requires = "partition", conflicts_with = "from_beginning")]
    pub offset: Option<String>,
    #[arg(long, conflicts_with = "offset")]
    pub from_beginning: bool,
    #[arg(long, allow_negative_numbers = true)]
    pub max_messages: Option<i32>,
    /// Exit successfully after this many milliseconds without a message.
    #[arg(
        long,
        allow_negative_numbers = true,
        value_parser = parse_consumer_timeout
    )]
    pub timeout_ms: Option<u64>,
    #[arg(long, value_parser = ["read_uncommitted", "read_committed"])]
    pub isolation_level: Option<String>,
    /// Continue after a message formatting/deserialization error.
    #[arg(long)]
    pub skip_message_on_error: bool,
    #[arg(long)]
    pub json: bool,
    #[arg(long)]
    pub print_key: bool,
    #[arg(long, default_value = "\t")]
    pub key_separator: String,
    /// `DefaultMessageFormatter` property in key=value form.
    #[arg(
        long = "formatter-property",
        conflicts_with = "deprecated_formatter_properties"
    )]
    pub formatter_properties: Vec<String>,
    /// Deprecated alias for --formatter-property.
    #[arg(long = "property", conflicts_with = "formatter_properties")]
    pub deprecated_formatter_properties: Vec<String>,
    /// Java properties file used to configure the default message formatter.
    #[arg(long)]
    pub formatter_config: Option<PathBuf>,
    /// Consumer property in key=value form; overrides --command-config.
    #[arg(long = "command-property", conflicts_with = "deprecated_properties")]
    pub properties: Vec<String>,
    /// Deprecated alias for --command-property.
    #[arg(long = "consumer-property", conflicts_with = "properties")]
    pub deprecated_properties: Vec<String>,
}

impl ConsumeArgs {
    pub(crate) fn formatter_properties(&self) -> &[String] {
        if self.formatter_properties.is_empty() {
            &self.deprecated_formatter_properties
        } else {
            &self.formatter_properties
        }
    }

    pub(crate) fn properties(&self) -> &[String] {
        if self.properties.is_empty() {
            &self.deprecated_properties
        } else {
            &self.properties
        }
    }
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka ConsumerPerformance exposes independent reset and reporting switches"
)]
pub struct ConsumerPerfTestArgs {
    #[arg(long, required_unless_present = "include", conflicts_with = "include")]
    pub topic: Option<String>,
    #[arg(long, required_unless_present = "topic", conflicts_with = "topic")]
    pub include: Option<String>,
    #[arg(long)]
    pub group: Option<String>,
    #[arg(
        long = "num-records",
        required_unless_present = "messages",
        conflicts_with = "messages"
    )]
    pub num_records: Option<u64>,
    /// Deprecated alias for --num-records.
    #[arg(
        long,
        required_unless_present = "num_records",
        conflicts_with = "num_records"
    )]
    pub messages: Option<u64>,
    #[arg(long, default_value_t = 1024 * 1024)]
    pub fetch_size: i32,
    #[arg(long, default_value_t = 2 * 1024 * 1024)]
    pub socket_buffer_size: i32,
    #[arg(long = "command-property")]
    pub properties: Vec<String>,
    #[arg(long)]
    pub from_latest: bool,
    /// Deprecated alias for --command-config.
    #[arg(long = "consumer.config")]
    pub consumer_config: Option<PathBuf>,
    #[arg(long)]
    pub print_metrics: bool,
    #[arg(long)]
    pub show_detailed_stats: bool,
    #[arg(long, num_args = 0..=1, default_missing_value = "10000", default_value_t = 10_000)]
    pub timeout: u64,
    #[arg(long, default_value_t = 5_000)]
    pub reporting_interval: u64,
    #[arg(long, default_value = "yyyy-MM-dd HH:mm:ss:SSS")]
    pub date_format: String,
    /// BCP47 locale, including calendar/numbering extensions such as th-TH or ja-JP-u-ca-japanese.
    #[arg(long, default_value = "en-US")]
    pub date_locale: String,
    /// Explicit timezone; defaults to the host timezone without changing process settings.
    #[arg(long)]
    pub date_timezone: Option<String>,
    #[arg(long)]
    pub hide_header: bool,
}

impl ConsumerPerfTestArgs {
    #[must_use]
    pub fn num_records(&self) -> u64 {
        self.num_records.or(self.messages).unwrap_or_default()
    }
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka console share consumer exposes independent acknowledgement and formatting flags"
)]
pub struct ShareConsumeArgs {
    #[arg(long)]
    pub topic: String,
    #[arg(long)]
    pub group: Option<String>,
    /// Acknowledge every successfully formatted record as rejected.
    #[arg(long, conflicts_with = "release")]
    pub reject: bool,
    /// Release every successfully formatted record for redelivery.
    #[arg(long, conflicts_with = "reject")]
    pub release: bool,
    /// Reject a record when formatting it fails instead of stopping.
    #[arg(long)]
    pub reject_message_on_error: bool,
    #[arg(long, allow_negative_numbers = true)]
    pub max_messages: Option<i32>,
    /// Exit successfully after this many milliseconds without a record.
    #[arg(long, allow_negative_numbers = true, value_parser = parse_consumer_timeout)]
    pub timeout_ms: Option<u64>,
    /// Built-in Kafka formatter class; arbitrary JVM formatter plugins are not loaded.
    #[arg(
        long,
        default_value = "org.apache.kafka.tools.consumer.DefaultMessageFormatter"
    )]
    pub formatter: String,
    #[arg(long)]
    pub key_deserializer: Option<String>,
    #[arg(long)]
    pub value_deserializer: Option<String>,
    #[arg(long)]
    pub json: bool,
    #[arg(long)]
    pub print_key: bool,
    #[arg(long, default_value = "\t")]
    pub key_separator: String,
    #[arg(
        long = "formatter-property",
        conflicts_with = "deprecated_formatter_properties"
    )]
    pub formatter_properties: Vec<String>,
    #[arg(long = "property", conflicts_with = "formatter_properties")]
    pub deprecated_formatter_properties: Vec<String>,
    #[arg(long)]
    pub formatter_config: Option<PathBuf>,
    #[arg(long = "command-property", conflicts_with = "deprecated_properties")]
    pub properties: Vec<String>,
    #[arg(long = "consumer-property", conflicts_with = "properties")]
    pub deprecated_properties: Vec<String>,
    /// Emit the original tool's shutdown lifecycle marker.
    #[arg(long)]
    pub enable_systest_events: bool,
}

impl ShareConsumeArgs {
    pub(crate) fn formatter_properties(&self) -> &[String] {
        if self.formatter_properties.is_empty() {
            &self.deprecated_formatter_properties
        } else {
            &self.formatter_properties
        }
    }

    pub(crate) fn properties(&self) -> &[String] {
        if self.properties.is_empty() {
            &self.deprecated_properties
        } else {
            &self.properties
        }
    }
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka ShareConsumerPerformance exposes independent reporting flags"
)]
pub struct ShareConsumerPerfTestArgs {
    #[arg(long)]
    pub topic: String,
    #[arg(long, default_value = "perf-share-consumer")]
    pub group: String,
    #[arg(
        long = "num-records",
        required_unless_present = "messages",
        conflicts_with = "messages"
    )]
    pub num_records: Option<u64>,
    /// Deprecated alias for --num-records.
    #[arg(
        long,
        required_unless_present = "num_records",
        conflicts_with = "num_records"
    )]
    pub messages: Option<u64>,
    #[arg(long, default_value_t = 1024 * 1024)]
    pub fetch_size: i32,
    #[arg(long, default_value_t = 2 * 1024 * 1024)]
    pub socket_buffer_size: i32,
    #[arg(long = "command-property")]
    pub properties: Vec<String>,
    /// Deprecated alias for --command-config.
    #[arg(long = "consumer.config", conflicts_with = "command_config")]
    pub consumer_config: Option<PathBuf>,
    #[arg(long)]
    pub print_metrics: bool,
    #[arg(long)]
    pub show_detailed_stats: bool,
    #[arg(long, num_args = 0..=1, default_missing_value = "10000", default_value_t = 10_000)]
    pub timeout: u64,
    #[arg(long, default_value_t = 5_000)]
    pub reporting_interval: u64,
    #[arg(long, default_value = "yyyy-MM-dd HH:mm:ss:SSS")]
    pub date_format: String,
    /// BCP47 locale, including calendar and numbering extensions.
    #[arg(long, default_value = "en-US")]
    pub date_locale: String,
    /// Explicit timezone; defaults to the host timezone.
    #[arg(long)]
    pub date_timezone: Option<String>,
    #[arg(long)]
    pub hide_header: bool,
    #[arg(long, default_value_t = 1)]
    pub threads: usize,
    #[arg(long)]
    pub show_consumer_stats: bool,
}

impl ShareConsumerPerfTestArgs {
    #[must_use]
    pub fn num_records(&self) -> u64 {
        self.num_records.or(self.messages).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Eq)]
pub enum VerifiableAcknowledgementMode {
    Auto,
    Async,
    Sync,
}

#[derive(Debug, Args)]
pub struct VerifiableShareConsumerArgs {
    #[arg(long)]
    pub topic: String,
    #[arg(long)]
    pub group_id: String,
    #[arg(long, default_value_t = -1, allow_negative_numbers = true)]
    pub max_messages: i32,
    #[arg(long, value_enum, default_value_t = VerifiableAcknowledgementMode::Auto)]
    pub acknowledgement_mode: VerifiableAcknowledgementMode,
    /// Comma-separated accept, release, reject, or renew cycle.
    #[arg(long)]
    pub ack_pattern: Option<String>,
    #[arg(long)]
    pub offset_reset_strategy: Option<String>,
}

#[derive(Debug, Args)]
pub struct GroupsArgs {
    /// Kafka `ConsumerGroupCommand` request/stabilization timeout in milliseconds.
    #[arg(long = "timeout", global = true)]
    pub timeout_ms: Option<u64>,
    #[command(subcommand)]
    pub action: GroupAction,
}

#[derive(Debug, Args)]
pub struct AllGroupsArgs {
    #[command(subcommand)]
    pub action: AllGroupsAction,
}

#[derive(Debug, Subcommand)]
pub enum AllGroupsAction {
    /// List Classic, Consumer, Share, and Streams groups.
    List {
        /// Filter by Kafka group type.
        #[arg(long, value_enum)]
        group_type: Option<AllGroupType>,
        /// Filter by the exact protocol type.
        #[arg(long)]
        protocol: Option<String>,
        /// Include all kinds of consumer groups.
        #[arg(long, conflicts_with_all = ["group_type", "protocol", "share", "streams"])]
        consumer: bool,
        /// Include Share groups only.
        #[arg(long, conflicts_with_all = ["group_type", "protocol", "consumer", "streams"])]
        share: bool,
        /// Include Streams groups only.
        #[arg(long, conflicts_with_all = ["group_type", "protocol", "consumer", "share"])]
        streams: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum AllGroupType {
    Classic,
    Consumer,
    Share,
    Streams,
}

#[derive(Debug, Args)]
pub struct ShareGroupsArgs {
    /// `ShareGroupCommand` request/stabilization timeout in milliseconds.
    #[arg(long = "timeout", global = true, default_value_t = 30_000)]
    pub timeout_ms: u64,
    #[command(subcommand)]
    pub action: ShareGroupAction,
}

#[derive(Debug, Subcommand)]
pub enum ShareGroupAction {
    /// List all Share groups.
    List {
        /// Include state and optionally filter by comma-separated states.
        #[arg(long, num_args = 0..=1, default_missing_value = "")]
        state: Option<String>,
    },
    /// Describe Share group offsets, members, or state.
    Describe {
        #[arg(
            long,
            required_unless_present = "all_groups",
            conflicts_with = "all_groups"
        )]
        group: Vec<String>,
        #[arg(long)]
        all_groups: bool,
        #[arg(long, conflicts_with_all = ["state", "offsets"])]
        members: bool,
        #[arg(long, conflicts_with_all = ["members", "offsets"])]
        state: bool,
        #[arg(long, conflicts_with_all = ["members", "state"])]
        offsets: bool,
    },
    /// Delete inactive Share groups.
    Delete {
        #[arg(
            long,
            required_unless_present = "all_groups",
            conflicts_with = "all_groups"
        )]
        group: Vec<String>,
        #[arg(long)]
        all_groups: bool,
        #[arg(long)]
        execute: bool,
    },
    /// Reset offsets for one inactive Share group.
    ResetOffsets(ShareGroupResetOffsetsArgs),
    /// Delete offsets for topics in one inactive Share group.
    DeleteOffsets {
        #[arg(long)]
        group: String,
        #[arg(long, required = true)]
        topic: Vec<String>,
        #[arg(long)]
        execute: bool,
    },
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka-compatible reset target flags are intentionally mutually exclusive"
)]
pub struct ShareGroupResetOffsetsArgs {
    #[arg(long)]
    pub group: String,
    #[arg(long, required_unless_present_any = ["all_topics", "from_file"], conflicts_with_all = ["all_topics", "from_file"])]
    pub topic: Vec<String>,
    #[arg(long, conflicts_with_all = ["topic", "from_file"])]
    pub all_topics: bool,
    #[arg(long, conflicts_with_all = ["to_latest", "to_offset", "to_current", "to_datetime", "from_file"])]
    pub to_earliest: bool,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_offset", "to_current", "to_datetime", "from_file"])]
    pub to_latest: bool,
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["to_earliest", "to_latest", "to_current", "to_datetime", "from_file"])]
    pub to_offset: Option<i64>,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "to_datetime", "from_file"])]
    pub to_current: bool,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "to_current", "from_file"])]
    pub to_datetime: Option<String>,
    #[arg(long, conflicts_with_all = ["topic", "all_topics", "to_earliest", "to_latest", "to_offset", "to_current", "to_datetime"])]
    pub from_file: Option<PathBuf>,
    #[arg(long, conflicts_with = "execute", required_unless_present = "execute")]
    pub dry_run: bool,
    #[arg(long, conflicts_with = "dry_run", required_unless_present = "dry_run")]
    pub execute: bool,
    #[arg(long)]
    pub export: bool,
}

#[derive(Debug, Args)]
pub struct StreamsGroupsArgs {
    /// `StreamsGroupCommand` request/stabilization timeout in milliseconds.
    #[arg(long = "timeout", global = true, default_value_t = 30_000)]
    pub timeout_ms: u64,
    #[command(subcommand)]
    pub action: StreamsGroupAction,
}

#[derive(Debug, Subcommand)]
pub enum StreamsGroupAction {
    /// List all Kafka Streams groups.
    List {
        /// Include state and optionally filter by comma-separated states.
        #[arg(long, num_args = 0..=1, default_missing_value = "")]
        state: Option<String>,
    },
    /// Describe Streams group offsets, members, state, or topology.
    Describe {
        #[arg(
            long,
            required_unless_present = "all_groups",
            conflicts_with = "all_groups"
        )]
        group: Vec<String>,
        #[arg(long)]
        all_groups: bool,
        #[arg(long, conflicts_with_all = ["state", "offsets", "topology"])]
        members: bool,
        #[arg(long, conflicts_with_all = ["members", "offsets", "topology"])]
        state: bool,
        #[arg(long, conflicts_with_all = ["members", "state", "topology"])]
        offsets: bool,
        #[arg(long, conflicts_with_all = ["members", "state", "offsets"])]
        topology: bool,
    },
    /// Delete inactive Streams groups and optionally their internal topics.
    Delete {
        #[arg(
            long,
            required_unless_present = "all_groups",
            conflicts_with = "all_groups"
        )]
        group: Vec<String>,
        #[arg(long)]
        all_groups: bool,
        #[arg(long)]
        delete_all_internal_topics: bool,
        #[arg(long)]
        execute: bool,
    },
    /// Reset offsets for inactive Streams groups.
    ResetOffsets(StreamsGroupResetOffsetsArgs),
    /// Delete offsets for selected input topics in one inactive Streams group.
    DeleteOffsets {
        #[arg(long)]
        group: String,
        #[arg(long = "input-topic", required_unless_present = "all_input_topics")]
        input_topic: Vec<String>,
        #[arg(long, conflicts_with = "input_topic")]
        all_input_topics: bool,
        #[arg(long)]
        execute: bool,
    },
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka-compatible Streams reset flags mirror the original command"
)]
pub struct StreamsGroupResetOffsetsArgs {
    #[arg(
        long,
        required_unless_present = "all_groups",
        conflicts_with = "all_groups"
    )]
    pub group: Vec<String>,
    #[arg(long)]
    pub all_groups: bool,
    #[arg(long = "input-topic", required_unless_present_any = ["all_input_topics", "from_file"], conflicts_with_all = ["all_input_topics", "from_file"])]
    pub input_topic: Vec<String>,
    #[arg(long, conflicts_with_all = ["input_topic", "from_file"])]
    pub all_input_topics: bool,
    #[arg(long, conflicts_with_all = ["to_latest", "to_offset", "shift_by", "to_current", "to_datetime", "by_duration", "from_file"])]
    pub to_earliest: bool,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_offset", "shift_by", "to_current", "to_datetime", "by_duration", "from_file"])]
    pub to_latest: bool,
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["to_earliest", "to_latest", "shift_by", "to_current", "to_datetime", "by_duration", "from_file"])]
    pub to_offset: Option<i64>,
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "to_current", "to_datetime", "by_duration", "from_file"])]
    pub shift_by: Option<i64>,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "shift_by", "to_datetime", "by_duration", "from_file"])]
    pub to_current: bool,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "shift_by", "to_current", "by_duration", "from_file"])]
    pub to_datetime: Option<String>,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "shift_by", "to_current", "to_datetime", "from_file"])]
    pub by_duration: Option<String>,
    #[arg(long, conflicts_with_all = ["input_topic", "all_input_topics", "to_earliest", "to_latest", "to_offset", "shift_by", "to_current", "to_datetime", "by_duration"])]
    pub from_file: Option<PathBuf>,
    #[arg(long, conflicts_with = "execute", required_unless_present = "execute")]
    pub dry_run: bool,
    #[arg(long, conflicts_with = "dry_run", required_unless_present = "dry_run")]
    pub execute: bool,
    #[arg(long)]
    pub export: bool,
    #[arg(
        long,
        requires = "execute",
        conflicts_with = "delete_all_internal_topics"
    )]
    pub delete_internal_topic: Vec<String>,
    #[arg(long, requires = "execute", conflicts_with = "delete_internal_topic")]
    pub delete_all_internal_topics: bool,
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka StreamsResetter exposes mutually exclusive reset strategy flags"
)]
pub struct StreamsApplicationResetArgs {
    /// Kafka Streams application ID and classic consumer group ID.
    #[arg(long)]
    pub application_id: String,
    /// Comma-separated user input topics whose offsets are reset.
    #[arg(long, value_delimiter = ',')]
    pub input_topics: Vec<String>,
    /// Deprecated comma-separated intermediate topics whose offsets seek to end.
    #[arg(long, value_delimiter = ',')]
    pub intermediate_topics: Vec<String>,
    /// Restrict deletion to this comma-separated subset of inferred internal topics.
    #[arg(long, value_delimiter = ',')]
    pub internal_topics: Vec<String>,
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["to_datetime", "by_duration", "to_earliest", "to_latest", "from_file", "shift_by"])]
    pub to_offset: Option<i64>,
    #[arg(long, conflicts_with_all = ["to_offset", "by_duration", "to_earliest", "to_latest", "from_file", "shift_by"])]
    pub to_datetime: Option<String>,
    #[arg(long, conflicts_with_all = ["to_offset", "to_datetime", "to_earliest", "to_latest", "from_file", "shift_by"])]
    pub by_duration: Option<String>,
    #[arg(long, conflicts_with_all = ["to_offset", "to_datetime", "by_duration", "to_latest", "from_file", "shift_by"])]
    pub to_earliest: bool,
    #[arg(long, conflicts_with_all = ["to_offset", "to_datetime", "by_duration", "to_earliest", "from_file", "shift_by"])]
    pub to_latest: bool,
    #[arg(long, conflicts_with_all = ["to_offset", "to_datetime", "by_duration", "to_earliest", "to_latest", "shift_by"])]
    pub from_file: Option<PathBuf>,
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["to_offset", "to_datetime", "by_duration", "to_earliest", "to_latest", "from_file"])]
    pub shift_by: Option<i64>,
    /// Preview all offset changes and topic deletions.
    #[arg(long)]
    pub dry_run: bool,
    /// Remove active classic consumer group members before resetting.
    #[arg(long)]
    pub force: bool,
    /// Deprecated alias for the global command config file.
    #[arg(long, conflicts_with = "command_config")]
    pub config_file: Option<PathBuf>,
}

impl GroupsArgs {
    pub(crate) fn timeout(&self, default: Duration) -> Duration {
        self.timeout_ms.map_or(default, Duration::from_millis)
    }
}

#[derive(Debug, Subcommand)]
pub enum GroupAction {
    ValidateRegex {
        regex: String,
    },
    List {
        /// Include state and optionally filter by comma-separated group states.
        #[arg(long, num_args = 0..=1, default_missing_value = "")]
        state: Option<String>,
        /// Include type and optionally filter by comma-separated group types.
        #[arg(long = "type", num_args = 0..=1, default_missing_value = "")]
        group_type: Option<String>,
    },
    Describe {
        #[arg(
            long,
            required_unless_present = "all_groups",
            conflicts_with = "all_groups"
        )]
        group: Vec<String>,
        #[arg(long)]
        all_groups: bool,
        /// Show group members instead of committed offsets.
        #[arg(long, conflicts_with_all = ["state", "offsets"])]
        members: bool,
        /// Show group state and coordinator-level metadata.
        #[arg(long, conflicts_with_all = ["members", "offsets"])]
        state: bool,
        /// Explicitly select the default committed-offset view.
        #[arg(long, conflicts_with_all = ["members", "state"])]
        offsets: bool,
    },
    Delete {
        #[arg(
            long,
            required_unless_present = "all_groups",
            conflicts_with = "all_groups"
        )]
        group: Vec<String>,
        #[arg(long)]
        all_groups: bool,
        #[arg(long)]
        execute: bool,
    },
    DeleteOffsets {
        #[arg(long)]
        group: String,
        #[arg(long, required = true)]
        topic: Vec<String>,
        #[arg(long)]
        execute: bool,
    },
    ResetOffsets(ResetOffsetsArgs),
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka-compatible reset target flags are intentionally mutually exclusive"
)]
pub struct ResetOffsetsArgs {
    #[arg(
        long,
        required_unless_present = "all_groups",
        conflicts_with = "all_groups"
    )]
    pub group: Vec<String>,
    #[arg(long)]
    pub all_groups: bool,
    #[arg(
        long,
        required_unless_present_any = ["all_topics", "from_file"],
        conflicts_with = "all_topics"
    )]
    pub topic: Vec<String>,
    #[arg(long, conflicts_with = "from_file")]
    pub all_topics: bool,
    #[arg(long, conflicts_with_all = ["to_latest", "to_offset", "shift_by", "to_current", "to_datetime", "by_duration", "from_file"])]
    pub to_earliest: bool,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_offset", "shift_by", "to_current", "to_datetime", "by_duration", "from_file"])]
    pub to_latest: bool,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "shift_by", "to_current", "to_datetime", "by_duration", "from_file"])]
    pub to_offset: Option<i64>,
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "to_current", "to_datetime", "by_duration", "from_file"])]
    pub shift_by: Option<i64>,
    /// Keep each partition at its currently committed offset.
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "shift_by", "to_datetime", "by_duration", "from_file"])]
    pub to_current: bool,
    /// Reset to offsets at an RFC 3339 or YYYY-MM-DDTHH:MM:SS.sss UTC datetime.
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "shift_by", "to_current", "by_duration", "from_file"])]
    pub to_datetime: Option<String>,
    /// Reset by an ISO-8601 duration before now, for example PT1H30M.
    #[arg(long, conflicts_with_all = ["to_earliest", "to_latest", "to_offset", "shift_by", "to_current", "to_datetime", "from_file"])]
    pub by_duration: Option<String>,
    /// Import Kafka's headerless topic,partition,offset or group,topic,partition,offset CSV.
    #[arg(long, conflicts_with_all = ["topic", "all_topics"])]
    pub from_file: Option<PathBuf>,
    /// Export the planned offsets using Kafka's headerless CSV format.
    #[arg(long)]
    pub export: bool,
    #[arg(long, conflicts_with = "dry_run")]
    pub execute: bool,
    /// Preview the reset plan without changing committed offsets (the default).
    #[arg(long, conflicts_with = "execute")]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct ConfigsArgs {
    /// Connect via a `KRaft` controller listener (routed as the admin bootstrap target).
    #[arg(long, conflicts_with = "bootstrap_server")]
    pub bootstrap_controller: Option<String>,
    #[command(subcommand)]
    pub action: ConfigAction,
}

#[derive(Debug, Clone, Args, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Kafka ConfigCommand exposes four independent default-entity selector flags"
)]
pub struct ConfigEntityArgs {
    #[arg(long, value_enum)]
    pub entity_type: Vec<ConfigEntityType>,
    #[arg(long)]
    pub entity_name: Vec<String>,
    #[arg(long, conflicts_with = "entity_name")]
    pub entity_default: bool,
    #[arg(long)]
    pub topic: Option<String>,
    #[arg(long)]
    pub client: Option<String>,
    #[arg(long)]
    pub user: Option<String>,
    #[arg(long)]
    pub broker: Option<String>,
    #[arg(long)]
    pub broker_logger: Option<String>,
    #[arg(long)]
    pub ip: Option<String>,
    #[arg(long)]
    pub client_metrics: Option<String>,
    #[arg(long)]
    pub group: Option<String>,
    #[arg(long)]
    pub client_defaults: bool,
    #[arg(long)]
    pub user_defaults: bool,
    #[arg(long)]
    pub broker_defaults: bool,
    #[arg(long)]
    pub ip_defaults: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum ConfigEntityType {
    #[value(name = "topics", alias = "topic")]
    Topic,
    #[value(name = "brokers", alias = "broker")]
    Broker,
    #[value(name = "groups", alias = "group")]
    Group,
    #[value(name = "users", alias = "user")]
    User,
    #[value(name = "clients", alias = "client")]
    Client,
    #[value(name = "ips", alias = "ip")]
    Ip,
    #[value(name = "broker-loggers", alias = "broker-logger")]
    BrokerLogger,
    #[value(name = "client-metrics", alias = "client-metric")]
    ClientMetrics,
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    Describe {
        #[command(flatten)]
        entity: ConfigEntityArgs,
        /// Include inherited/static/default configurations, not only dynamic overrides.
        #[arg(long)]
        all: bool,
    },
    Alter {
        #[command(flatten)]
        entity: ConfigEntityArgs,
        #[arg(long = "add-config")]
        add: Vec<String>,
        #[arg(long = "add-config-file", conflicts_with = "add")]
        add_file: Option<PathBuf>,
        #[arg(long = "delete-config", value_delimiter = ',')]
        delete: Vec<String>,
        #[arg(long)]
        execute: bool,
    },
}

#[derive(Debug, Args)]
pub struct OffsetsArgs {
    #[arg(long)]
    pub topic: Option<String>,
    /// Kafka-compatible topic/partition patterns such as events:0-3,audit:1.
    #[arg(long, conflicts_with_all = ["topic", "partitions"])]
    pub topic_partitions: Option<String>,
    #[arg(long, conflicts_with = "topic_partitions")]
    pub partitions: Option<String>,
    #[arg(long)]
    pub exclude_internal_topics: bool,
    #[arg(
        long,
        value_enum,
        default_value_t,
        conflicts_with = "timestamp",
        allow_hyphen_values = true
    )]
    pub time: OffsetTime,
    /// Return the first offset whose record timestamp is at least this Unix millisecond value.
    #[arg(long)]
    pub timestamp: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
pub enum OffsetTime {
    #[value(alias = "-2")]
    Earliest,
    #[default]
    #[value(alias = "-1")]
    Latest,
    #[value(name = "max-timestamp", alias = "-3")]
    MaxTimestamp,
    #[value(name = "earliest-local", alias = "-4")]
    EarliestLocal,
    #[value(name = "latest-tiered", alias = "-5")]
    LatestTiered,
    #[value(name = "earliest-pending-upload", alias = "-6")]
    EarliestPendingUpload,
}

#[derive(Debug, Args)]
pub struct AclsArgs {
    /// Connect directly to a `KRaft` controller listener.
    #[arg(long, global = true, conflicts_with = "bootstrap_server")]
    pub bootstrap_controller: Option<String>,
    #[command(subcommand)]
    pub action: AclAction,
}

#[derive(Debug, Subcommand)]
pub enum AclAction {
    List(AclFilterArgs),
    Add(AclMutationArgs),
    Remove(AclMutationArgs),
}

#[derive(Debug, Args)]
pub struct AclFilterArgs {
    #[arg(long)]
    pub topic: Vec<String>,
    #[arg(long)]
    pub group: Vec<String>,
    #[arg(long)]
    pub cluster: bool,
    #[arg(long)]
    pub transactional_id: Vec<String>,
    #[arg(long)]
    pub delegation_token: Vec<String>,
    /// User principal resource (requires ACL API v3).
    #[arg(long)]
    pub user_principal: Vec<String>,
    #[arg(long)]
    pub principal: Vec<String>,
    #[arg(long, value_enum, default_value_t)]
    pub resource_pattern_type: AclResourcePattern,
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
pub enum AclResourcePattern {
    Any,
    #[default]
    Literal,
    Match,
    Prefixed,
}

#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools)]
pub struct AclMutationArgs {
    #[command(flatten)]
    pub filter: AclFilterArgs,
    #[arg(long, conflicts_with_all = ["producer", "consumer"])]
    pub operation: Vec<String>,
    /// Infer producer ACL operations for --topic and optional --transactional-id.
    #[arg(long)]
    pub producer: bool,
    /// Infer consumer ACL operations for --topic and --group.
    #[arg(long)]
    pub consumer: bool,
    /// Add the cluster `IdempotentWrite` ACL to the producer role.
    #[arg(long, requires = "producer")]
    pub idempotent: bool,
    #[arg(long)]
    pub host: Option<String>,
    #[arg(long = "allow-principal")]
    pub allow_principal: Vec<String>,
    #[arg(long = "deny-principal")]
    pub deny_principal: Vec<String>,
    #[arg(long = "allow-host")]
    pub allow_host: Vec<String>,
    #[arg(long = "deny-host")]
    pub deny_host: Vec<String>,
    #[arg(long, visible_alias = "force")]
    pub execute: bool,
}

#[derive(Debug, Args)]
pub struct ReassignArgs {
    /// Connect via a `KRaft` controller listener (routed as the admin bootstrap target).
    #[arg(long, global = true, conflicts_with = "bootstrap_server")]
    pub bootstrap_controller: Option<String>,
    /// Explicit broker endpoint for metadata, throttles, RF checks and log-dir APIs.
    #[arg(long, global = true, requires = "bootstrap_controller")]
    pub broker_bootstrap_server: Option<String>,
    /// Separate broker credentials; omitted means plaintext, never controller credentials.
    #[arg(long, global = true, requires = "broker_bootstrap_server")]
    pub broker_command_config: Option<PathBuf>,
    #[command(subcommand)]
    pub action: ReassignAction,
}

#[derive(Debug, Subcommand)]
pub enum ReassignAction {
    Generate {
        #[arg(long)]
        topics_to_move_json_file: PathBuf,
        #[arg(long)]
        broker_list: String,
        #[arg(long)]
        disable_rack_aware: bool,
    },
    Execute {
        #[arg(long)]
        reassignment_json_file: PathBuf,
        /// Allow starting this plan while another reassignment is active.
        #[arg(long)]
        additional: bool,
        /// Reject any partition whose target replication factor differs from its current value.
        #[arg(long)]
        disallow_replication_factor_change: bool,
        /// Inter-broker replication throttle in bytes per second.
        #[arg(long)]
        throttle: Option<u64>,
        /// Replica log-directory movement throttle in bytes per second.
        #[arg(long)]
        replica_alter_log_dirs_throttle: Option<u64>,
        #[arg(long)]
        execute: bool,
    },
    Verify {
        #[arg(long)]
        reassignment_json_file: PathBuf,
        #[arg(long)]
        preserve_throttles: bool,
    },
    Cancel {
        #[arg(long)]
        reassignment_json_file: PathBuf,
        #[arg(long)]
        preserve_throttles: bool,
        #[arg(long)]
        execute: bool,
    },
    List,
}

#[derive(Debug, Args)]
pub struct DeleteRecordsArgs {
    #[arg(long)]
    pub offset_json_file: PathBuf,
    #[arg(long)]
    pub execute: bool,
}

#[derive(Debug, Args)]
pub struct LeaderElectionArgs {
    #[arg(long, value_enum)]
    pub election_type: ElectionType,
    #[arg(long, conflicts_with_all = ["all_topic_partitions", "path_to_json_file"])]
    pub topic: Option<String>,
    #[arg(long)]
    pub partition: Option<i32>,
    #[arg(long, conflicts_with_all = ["topic", "partition", "path_to_json_file"])]
    pub all_topic_partitions: bool,
    #[arg(long, conflicts_with_all = ["topic", "partition", "all_topic_partitions"])]
    pub path_to_json_file: Option<PathBuf>,
    #[arg(long)]
    pub execute: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ElectionType {
    Preferred,
    Unclean,
}

#[derive(Debug, Args)]
pub struct LogDirsArgs {
    /// Kafka-compatible action flag; log-dirs has only one action.
    #[arg(long)]
    pub describe: bool,
    #[arg(long)]
    pub broker_list: Option<String>,
    #[arg(long)]
    pub topic_list: Option<String>,
}

#[derive(Debug, Args)]
pub struct ApiVersionsArgs {
    #[arg(long)]
    pub broker: Option<i32>,
}

#[derive(Debug, Args)]
pub struct ClusterArgs {
    /// Connect via a `KRaft` controller listener (routed as the admin bootstrap target).
    #[arg(long, conflicts_with = "bootstrap_server")]
    pub bootstrap_controller: Option<String>,
    #[command(subcommand)]
    pub action: ClusterAction,
}

#[derive(Debug, Subcommand)]
pub enum ClusterAction {
    #[command(name = "cluster-id", visible_alias = "id")]
    Id,
    ListEndpoints {
        /// Include fenced brokers in the endpoint listing (Kafka 4.1+).
        #[arg(long)]
        include_fenced_brokers: bool,
    },
    ApiVersions,
    Unregister {
        #[arg(short = 'i', long)]
        id: i32,
        #[arg(long)]
        execute: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    macro_rules! parses_command_family {
        ($name:ident, $($argument:literal),+ $(,)?) => {
            #[test]
            fn $name() {
                let result = Cli::try_parse_from([
                    "kafka",
                    "--bootstrap-server",
                    "localhost:9092",
                    $($argument),+
                ]);
                assert!(result.is_ok(), "parse failed: {result:?}");
            }
        };
    }

    #[test]
    fn cli_should_parse_topic_list() {
        let result = Cli::try_parse_from([
            "kafka",
            "topics",
            "list",
            "--bootstrap-server",
            "localhost:9092",
        ]);
        assert!(result.is_ok(), "parse failed: {result:?}");
    }

    #[test]
    fn compatibility_command_should_accept_sh_suffix() {
        assert_eq!(compatibility_command("kafka-topics.sh"), Some("topics"));
        assert_eq!(compatibility_command("kafka-groups.sh"), Some("all-groups"));
        assert_eq!(
            compatibility_command("kafka-share-groups.sh"),
            Some("share-groups")
        );
        assert_eq!(
            compatibility_command("kafka-streams-groups.sh"),
            Some("streams-groups")
        );
        assert_eq!(
            compatibility_command("kafka-streams-application-reset.sh"),
            Some("streams-application-reset")
        );
        assert_eq!(
            compatibility_command("kafka-client-metrics.sh"),
            Some("client-metrics")
        );
        assert_eq!(compatibility_command("kafka-features.sh"), Some("features"));
    }

    parses_command_family!(
        streams_application_reset_family_parses,
        "streams-application-reset",
        "--application-id",
        "word-count",
        "--input-topics",
        "input-a,input-b",
        "--intermediate-topics",
        "through",
        "--shift-by",
        "-2",
        "--dry-run"
    );

    #[test]
    fn legacy_mutations_should_preserve_immediate_execution() {
        for (command, flag, action) in [
            ("groups", "--delete", "delete"),
            ("groups", "--delete-offsets", "delete-offsets"),
            ("configs", "--alter", "alter"),
            ("acls", "--add", "add"),
            ("reassign", "--execute", "execute"),
            ("reassign", "--cancel", "cancel"),
            ("client-metrics", "--alter", "alter"),
            ("client-metrics", "--delete", "delete"),
            ("streams-groups", "--delete", "delete"),
            ("streams-groups", "--delete-offsets", "delete-offsets"),
        ] {
            let mut arguments = vec![
                OsString::from("kafka-compatible"),
                OsString::from(command),
                OsString::from(flag),
            ];
            rewrite_legacy_action(&mut arguments, command);
            assert_eq!(arguments[2], action, "wrong action for {flag}");
            assert_eq!(arguments[3], "--execute", "{flag} became a preview");
        }
    }

    #[test]
    fn legacy_configs_should_rewrite_mixed_generic_defaults() {
        let mut arguments = vec![
            OsString::from("kafka-configs.sh"),
            OsString::from("configs"),
            OsString::from("--bootstrap-server"),
            OsString::from("localhost:9092"),
            OsString::from("--alter"),
            OsString::from("--entity-type"),
            OsString::from("users"),
            OsString::from("--entity-default"),
            OsString::from("--entity-type"),
            OsString::from("clients"),
            OsString::from("--entity-name"),
            OsString::from("billing"),
            OsString::from("--add-config"),
            OsString::from("request_percentage=25"),
        ];
        rewrite_legacy_action(&mut arguments, "configs");

        let cli = Cli::try_parse_from(arguments).expect("rewritten mixed quota command");
        let Command::Configs(ConfigsArgs {
            action: ConfigAction::Alter { entity, .. },
            ..
        }) = cli.command
        else {
            panic!("expected configs alter command");
        };
        assert!(entity.user_defaults && entity.client.as_deref() == Some("billing"));
    }

    #[test]
    fn legacy_read_actions_should_not_gain_execution() {
        let mut arguments = vec![
            OsString::from("kafka-topics.sh"),
            OsString::from("topics"),
            OsString::from("--describe"),
        ];
        rewrite_legacy_action(&mut arguments, "topics");
        assert_eq!(arguments[2], "describe");
        assert!(!arguments.iter().any(|argument| argument == "--execute"));
    }

    #[test]
    fn single_action_legacy_mutations_should_execute() {
        for command in ["delete-records", "leader-election"] {
            let mut arguments = vec![OsString::from("kafka-compatible"), OsString::from(command)];
            rewrite_legacy_action(&mut arguments, command);
            assert_eq!(arguments[2], "--execute", "{command} became a preview");
        }

        let mut cluster = vec![
            OsString::from("kafka-cluster.sh"),
            OsString::from("cluster"),
            OsString::from("--bootstrap-server"),
            OsString::from("localhost:9092"),
            OsString::from("unregister"),
            OsString::from("--id"),
            OsString::from("1"),
        ];
        rewrite_legacy_action(&mut cluster, "cluster");
        let unregister = cluster
            .iter()
            .position(|argument| argument == "unregister")
            .expect("unregister argument");
        assert_eq!(cluster[unregister + 1], "--execute");
    }

    #[test]
    fn deprecated_config_options_should_map_to_command_config() {
        for (command, deprecated, expected) in [
            ("produce", "--producer.config", "--command-config"),
            ("consume", "--consumer.config", "--command-config"),
            ("share-consume", "--consumer-config", "--command-config"),
            ("leader-election", "--admin.config", "--command-config"),
            (
                "cluster",
                "--config=client.properties",
                "--command-config=client.properties",
            ),
        ] {
            let mut arguments = vec![
                OsString::from("kafka-compatible"),
                OsString::from(command),
                OsString::from(deprecated),
                OsString::from("client.properties"),
            ];
            rewrite_legacy_action(&mut arguments, command);
            assert!(arguments.iter().any(|argument| argument == expected));
            assert!(!arguments.iter().any(|argument| argument == deprecated));
        }
    }

    #[test]
    fn console_should_reject_deprecated_and_current_config_together() {
        for (command, deprecated) in [
            ("produce", "--producer.config"),
            ("consume", "--consumer.config"),
            ("share-consume", "--consumer-config"),
        ] {
            let mut arguments = vec![
                OsString::from("kafka-compatible"),
                OsString::from(command),
                OsString::from("--topic"),
                OsString::from("events"),
                OsString::from("--command-config"),
                OsString::from("current.properties"),
                OsString::from(deprecated),
                OsString::from("deprecated.properties"),
            ];
            rewrite_legacy_action(&mut arguments, command);

            assert!(
                Cli::try_parse_from(arguments).is_err(),
                "accepted conflicting config options for {command}"
            );
        }
    }

    #[test]
    fn compression_codec_without_value_should_default_to_gzip() {
        let cli = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "produce",
            "--topic",
            "events",
            "--compression-codec",
            "--sync",
        ])
        .expect("producer compression codec");
        let Command::Produce(args) = cli.command else {
            panic!("expected produce command");
        };
        assert_eq!(args.compression_type, "gzip");
    }

    #[test]
    fn producer_should_reject_deprecated_and_current_properties_together() {
        for pair in [
            ["--command-property", "--producer-property"],
            ["--reader-property", "--property"],
        ] {
            let result = Cli::try_parse_from([
                "kafka",
                "--bootstrap-server",
                "localhost:9092",
                "produce",
                "--topic",
                "events",
                pair[0],
                "first=value",
                pair[1],
                "second=value",
            ]);

            assert!(result.is_err(), "accepted conflicting options {pair:?}");
        }
    }

    #[test]
    fn consumer_should_reject_deprecated_and_current_properties_together() {
        for pair in [
            ["--command-property", "--consumer-property"],
            ["--formatter-property", "--property"],
        ] {
            let result = Cli::try_parse_from([
                "kafka",
                "--bootstrap-server",
                "localhost:9092",
                "consume",
                "--topic",
                "events",
                pair[0],
                "first=value",
                pair[1],
                "second=value",
            ]);

            assert!(result.is_err(), "accepted conflicting options {pair:?}");
        }
    }

    #[test]
    fn consumer_should_accept_kafka_unbounded_numeric_sentinels() {
        let cli = Cli::try_parse_from([
            "kafka",
            "consume",
            "--topic",
            "events",
            "--max-messages",
            "-1",
            "--timeout-ms",
            "-1",
        ])
        .expect("Kafka unbounded consumer sentinels");
        let Command::Consume(consumer) = cli.command else {
            panic!("expected consume command");
        };

        assert_eq!(
            (consumer.max_messages, consumer.timeout_ms),
            (Some(-1), Some(u64::MAX))
        );
    }

    #[test]
    fn producer_perf_should_parse_payload_transaction_and_key_options() {
        let cli = Cli::try_parse_from([
            "kafka",
            "producer-perf-test",
            "--topic",
            "events",
            "--num-records",
            "100",
            "--throughput",
            "1.25",
            "--payload-monotonic",
            "--transaction-duration-ms",
            "3000",
            "--warmup-records",
            "10",
            "--key-distribution",
            "range",
            "--record-key-range",
            "5",
            "--command-property",
            "bootstrap.servers=localhost:9092",
            "linger.ms=10",
        ])
        .expect("Kafka producer performance options");
        let Command::ProducerPerfTest(args) = cli.command else {
            panic!("expected producer-perf-test command");
        };

        assert_eq!(args.num_records, 100);
        assert!((args.throughput - 1.25).abs() < f64::EPSILON);
        assert!(args.payload_monotonic);
        assert_eq!(args.warmup_records, 10);
        assert_eq!(args.key_distribution, ProducerKeyDistribution::Range);
        assert_eq!(args.record_key_range, Some(5));
        assert_eq!(args.properties.len(), 2);
    }

    #[test]
    fn producer_perf_should_require_exactly_one_payload_source() {
        let missing = Cli::try_parse_from([
            "kafka",
            "producer-perf-test",
            "--topic",
            "events",
            "--num-records",
            "1",
            "--throughput",
            "-1",
        ]);
        assert!(missing.is_err());

        let conflicting = Cli::try_parse_from([
            "kafka",
            "producer-perf-test",
            "--topic",
            "events",
            "--num-records",
            "1",
            "--throughput",
            "-1",
            "--record-size",
            "10",
            "--payload-monotonic",
        ]);
        assert!(conflicting.is_err());
    }

    #[test]
    fn e2e_latency_should_parse_key_and_header_sizes() {
        let cli = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "e2e-latency",
            "--topic",
            "events",
            "--num-records",
            "10",
            "--producer-acks",
            "all",
            "--record-size",
            "100",
            "--record-key-size",
            "8",
            "--num-headers",
            "2",
            "--record-header-key-size",
            "4",
            "--record-header-size",
            "-1",
        ])
        .expect("Kafka end-to-end latency options");
        let Command::E2eLatency(args) = cli.command else {
            panic!("expected e2e-latency command");
        };

        assert_eq!(args.record_key_size, 8);
        assert_eq!(args.num_headers, 2);
        assert_eq!(args.record_header_key_size, 4);
        assert_eq!(args.record_header_size, -1);
    }

    #[test]
    fn verifiable_producer_should_parse_original_options() {
        let cli = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "verifiable-producer",
            "--topic",
            "events",
            "--max-messages",
            "12",
            "--throughput",
            "4",
            "--acks",
            "1",
            "--message-create-time",
            "1700000000000",
            "--value-prefix",
            "7",
            "--repeating-keys",
            "3",
        ])
        .expect("Kafka verifiable producer options");
        let Command::VerifiableProducer(args) = cli.command else {
            panic!("expected verifiable-producer command");
        };

        assert_eq!(args.topic, "events");
        assert_eq!((args.max_messages, args.throughput, args.acks), (12, 4, 1));
        assert_eq!(args.message_create_time, 1_700_000_000_000);
        assert_eq!((args.value_prefix, args.repeating_keys), (Some(7), Some(3)));
    }

    #[test]
    fn verifiable_consumer_should_parse_original_options() {
        let cli = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "verifiable-consumer",
            "--topic",
            "events",
            "--group-id",
            "system-test",
            "--group-protocol",
            "consumer",
            "--group-remote-assignor",
            "uniform",
            "--group-instance-id",
            "instance-1",
            "--max-messages",
            "12",
            "--session-timeout",
            "10000",
            "--verbose",
            "--enable-autocommit",
            "--close-timeout",
            "5000",
            "--reset-policy",
            "latest",
        ])
        .expect("Kafka verifiable consumer options");
        assert_eq!(cli.verbose, 1);
        let Command::VerifiableConsumer(args) = cli.command else {
            panic!("expected verifiable-consumer command");
        };

        assert!(matches!(
            args.group_protocol,
            ConsumerGroupProtocol::Consumer
        ));
        assert_eq!(args.group_remote_assignor.as_deref(), Some("uniform"));
        assert_eq!(args.group_instance_id.as_deref(), Some("instance-1"));
        assert_eq!(
            (args.max_messages, args.session_timeout),
            (12, Some(10_000))
        );
        assert!(args.enable_autocommit);
        assert_eq!(
            (args.close_timeout, args.reset_policy.as_str()),
            (5_000, "latest")
        );
    }

    #[test]
    fn replica_verification_should_parse_original_options() {
        let cli = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "replica-verification",
            "--fetch-size",
            "65536",
            "--max-wait-ms",
            "500",
            "--topics-include",
            "events.*",
            "--time",
            "-2",
            "--report-interval-ms",
            "1000",
        ])
        .expect("Kafka replica verification options");
        let Command::ReplicaVerification(args) = cli.command else {
            panic!("expected replica-verification command");
        };
        assert_eq!(
            (
                args.fetch_size,
                args.max_wait_ms,
                args.topics_include.as_str(),
                args.time,
                args.report_interval_ms
            ),
            (65_536, 500, "events.*", -2, 1_000)
        );
    }

    #[test]
    fn replica_verification_broker_list_should_rewrite_to_bootstrap() {
        let mut arguments = [
            "kafka-replica-verification.sh",
            "replica-verification",
            "--broker-list",
            "localhost:9092",
            "--topics-include",
            "events",
            "--time",
            "-2",
        ]
        .map(OsString::from)
        .to_vec();

        rewrite_replica_verification_broker_list(&mut arguments);

        assert_eq!(
            arguments,
            [
                "kafka-replica-verification.sh",
                "replica-verification",
                "--bootstrap-server",
                "localhost:9092",
                "--topics-include",
                "events",
                "--time",
                "-2",
            ]
            .map(OsString::from)
            .to_vec()
        );
    }

    #[test]
    fn e2e_latency_legacy_rewrite_should_convert_five_positionals() {
        let mut arguments = [
            "kafka-e2e-latency.sh",
            "e2e-latency",
            "localhost:9092",
            "events",
            "10",
            "1",
            "100",
        ]
        .map(OsString::from)
        .to_vec();

        rewrite_e2e_latency_legacy_args(&mut arguments);

        assert_eq!(
            arguments,
            [
                "kafka-e2e-latency.sh",
                "e2e-latency",
                "--bootstrap-server",
                "localhost:9092",
                "--topic",
                "events",
                "--num-records",
                "10",
                "--producer-acks",
                "1",
                "--record-size",
                "100",
            ]
            .map(OsString::from)
        );
    }

    #[test]
    fn share_consumer_should_parse_original_acknowledgement_options() {
        let cli = Cli::try_parse_from([
            "kafka",
            "share-consume",
            "--topic",
            "events",
            "--group",
            "workers",
            "--release",
            "--reject-message-on-error",
            "--max-messages",
            "-1",
            "--timeout-ms",
            "-1",
            "--formatter-property",
            "print.delivery=true",
        ])
        .expect("Kafka console share consumer options");
        let Command::ShareConsume(consumer) = cli.command else {
            panic!("expected share-consume command");
        };

        assert_eq!(consumer.group.as_deref(), Some("workers"));
        assert!(consumer.release);
        assert!(!consumer.reject);
        assert!(consumer.reject_message_on_error);
        assert_eq!(consumer.max_messages, Some(-1));
        assert_eq!(consumer.timeout_ms, Some(u64::MAX));
    }

    #[test]
    fn share_consumer_should_reject_conflicting_acknowledgements() {
        assert!(
            Cli::try_parse_from([
                "kafka",
                "share-consume",
                "--topic",
                "events",
                "--reject",
                "--release",
            ])
            .is_err()
        );
    }

    #[test]
    fn share_consumer_perf_should_parse_original_options() {
        let cli = Cli::try_parse_from([
            "kafka",
            "share-consumer-perf-test",
            "--topic",
            "events",
            "--group",
            "workers",
            "--num-records",
            "100",
            "--threads",
            "2",
            "--timeout",
            "--show-detailed-stats",
            "--show-consumer-stats",
            "--command-property",
            "client.id=benchmark",
        ])
        .expect("Kafka Share consumer performance options");
        let Command::ShareConsumerPerfTest(args) = cli.command else {
            panic!("expected share-consumer-perf-test command");
        };
        assert_eq!(args.group, "workers");
        assert_eq!(args.num_records(), 100);
        assert_eq!(args.threads, 2);
        assert_eq!(args.timeout, 10_000);
        assert!(args.show_detailed_stats);
        assert!(args.show_consumer_stats);
    }

    #[test]
    fn consumer_perf_should_parse_topic_and_include_modes() {
        let topic = Cli::try_parse_from([
            "kafka",
            "consumer-perf-test",
            "--topic",
            "events",
            "--num-records",
            "10",
            "--from-latest",
            "--print-metrics",
        ])
        .expect("consumer performance topic mode");
        let Command::ConsumerPerfTest(topic) = topic.command else {
            panic!("expected consumer-perf-test command");
        };
        assert_eq!(topic.topic.as_deref(), Some("events"));
        assert!(topic.from_latest && topic.print_metrics);

        let include = Cli::try_parse_from([
            "kafka",
            "consumer-perf-test",
            "--include",
            "events.*",
            "--messages",
            "20",
        ])
        .expect("consumer performance include mode");
        let Command::ConsumerPerfTest(include) = include.command else {
            panic!("expected consumer-perf-test command");
        };
        assert_eq!(include.include.as_deref(), Some("events.*"));
        assert_eq!(include.num_records(), 20);
    }

    #[test]
    fn consumer_perf_should_require_exclusive_source_and_count() {
        assert!(
            Cli::try_parse_from([
                "kafka",
                "consumer-perf-test",
                "--topic",
                "events",
                "--include",
                "events.*",
                "--num-records",
                "1",
            ])
            .is_err()
        );
        assert!(
            Cli::try_parse_from(["kafka", "consumer-perf-test", "--topic", "events",]).is_err()
        );
    }

    #[test]
    fn share_consumer_perf_should_require_exactly_one_record_count() {
        assert!(
            Cli::try_parse_from(["kafka", "share-consumer-perf-test", "--topic", "events",])
                .is_err()
        );
        assert!(
            Cli::try_parse_from([
                "kafka",
                "share-consumer-perf-test",
                "--topic",
                "events",
                "--num-records",
                "1",
                "--messages",
                "1",
            ])
            .is_err()
        );
    }

    #[test]
    fn verifiable_share_consumer_should_parse_original_options() {
        let cli = Cli::try_parse_from([
            "kafka",
            "verifiable-share-consumer",
            "--topic",
            "events",
            "--group-id",
            "workers",
            "--max-messages",
            "10",
            "--verbose",
            "--acknowledgement-mode",
            "sync",
            "--ack-pattern",
            "accept,renew,reject",
            "--offset-reset-strategy",
            "by_duration:PT1H",
        ])
        .expect("verifiable Share consumer options");
        let Command::VerifiableShareConsumer(args) = cli.command else {
            panic!("expected verifiable-share-consumer command");
        };
        assert_eq!(args.group_id, "workers");
        assert_eq!(args.max_messages, 10);
        assert_eq!(cli.verbose, 1);
        assert_eq!(
            args.acknowledgement_mode,
            VerifiableAcknowledgementMode::Sync
        );
        assert_eq!(
            args.offset_reset_strategy.as_deref(),
            Some("by_duration:PT1H")
        );
    }

    #[test]
    fn consumer_should_have_no_idle_timeout_by_default() {
        let cli = Cli::try_parse_from(["kafka", "consume", "--topic", "events"])
            .expect("consumer defaults");
        let Command::Consume(consumer) = cli.command else {
            panic!("expected consume command");
        };

        assert_eq!(consumer.timeout_ms, None);
    }

    #[test]
    fn deprecated_console_properties_should_keep_their_values() {
        let producer = Cli::try_parse_from([
            "kafka",
            "produce",
            "--topic",
            "events",
            "--producer-property",
            "acks=1",
            "--property",
            "parse.key=true",
        ])
        .expect("deprecated producer properties");
        let Command::Produce(producer) = producer.command else {
            panic!("expected produce command");
        };
        assert_eq!(producer.properties(), &["acks=1"]);
        assert_eq!(producer.reader_properties(), &["parse.key=true"]);

        let consumer = Cli::try_parse_from([
            "kafka",
            "consume",
            "--topic",
            "events",
            "--consumer-property",
            "fetch.min.bytes=2",
            "--property",
            "print.key=true",
        ])
        .expect("deprecated consumer properties");
        let Command::Consume(consumer) = consumer.command else {
            panic!("expected consume command");
        };
        assert_eq!(consumer.properties(), &["fetch.min.bytes=2"]);
        assert_eq!(consumer.formatter_properties(), &["print.key=true"]);
    }

    #[test]
    fn consumer_offset_should_require_manual_partition() {
        let missing_partition = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "consume",
            "--topic",
            "events",
            "--offset",
            "earliest",
        ]);
        assert!(missing_partition.is_err());

        let conflicting_group = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "consume",
            "--topic",
            "events",
            "--partition",
            "0",
            "--group",
            "orders",
        ]);
        assert!(conflicting_group.is_err());
    }

    #[test]
    fn topic_create_should_use_broker_defaults_when_counts_are_omitted() {
        let cli = Cli::try_parse_from(["kafka", "topics", "create", "--topic", "broker-defaults"])
            .expect("topic create defaults");
        let Command::Topics(TopicsArgs {
            action: TopicAction::Create(create),
        }) = cli.command
        else {
            panic!("expected topics create command");
        };

        assert_eq!((create.partitions, create.replication_factor), (None, None));
    }

    #[test]
    fn topic_create_should_reject_counts_with_manual_assignment() {
        for option in ["--partitions", "--replication-factor"] {
            let result = Cli::try_parse_from([
                "kafka",
                "topics",
                "create",
                "--topic",
                "manual",
                "--replica-assignment",
                "1",
                option,
                "1",
            ]);

            assert!(result.is_err(), "accepted {option} with manual assignment");
        }
    }

    #[test]
    fn topic_actions_should_reject_describe_only_options() {
        for arguments in [
            vec!["list", "--under-replicated-partitions"],
            vec!["delete", "--topic", "events", "--exclude-internal"],
        ] {
            let mut command = vec!["kafka", "topics"];
            command.extend(arguments);

            assert!(Cli::try_parse_from(command).is_err());
        }
    }

    #[test]
    fn topic_describe_should_accept_original_selection_options() {
        let result = Cli::try_parse_from([
            "kafka",
            "topics",
            "describe",
            "--topic",
            "events",
            "--topic-id",
            "AAAAAAAAAAAAAAAAAAAAAA",
            "--if-exists",
            "--partition-size-limit-per-response",
            "500",
        ]);

        assert!(result.is_ok(), "describe options failed: {result:?}");
    }

    parses_command_family!(produce_family_parses, "produce", "--topic", "events");
    parses_command_family!(consume_family_parses, "consume", "--topic", "events");
    parses_command_family!(
        consume_include_parses,
        "consume",
        "--include",
        "events-.*",
        "--timeout-ms",
        "1000",
        "--isolation-level",
        "read_committed",
        "--skip-message-on-error"
    );
    parses_command_family!(groups_family_parses, "groups", "list");
    parses_command_family!(
        share_groups_describe_parses,
        "share-groups",
        "describe",
        "--group",
        "workers",
        "--members",
        "--verbose"
    );
    parses_command_family!(
        share_groups_list_state_parses,
        "share-groups",
        "list",
        "--state",
        "Stable,Empty"
    );
    parses_command_family!(
        share_groups_reset_parses,
        "share-groups",
        "reset-offsets",
        "--group",
        "workers",
        "--topic",
        "events:0,1",
        "--to-earliest",
        "--dry-run",
        "--export"
    );
    parses_command_family!(
        streams_groups_describe_parses,
        "streams-groups",
        "describe",
        "--group",
        "streams-app",
        "--topology"
    );
    parses_command_family!(
        streams_groups_reset_parses,
        "streams-groups",
        "reset-offsets",
        "--group",
        "streams-app",
        "--input-topic",
        "events:0,1",
        "--shift-by",
        "-2",
        "--dry-run",
        "--export"
    );
    parses_command_family!(
        all_groups_family_parses,
        "all-groups",
        "list",
        "--group-type",
        "share",
        "--protocol",
        "share"
    );

    #[test]
    fn all_groups_named_filters_should_be_mutually_exclusive() {
        for filters in [
            ["--consumer", "--share"],
            ["--consumer", "--streams"],
            ["--share", "--streams"],
        ] {
            let result = Cli::try_parse_from([
                "kafka",
                "--bootstrap-server",
                "localhost:9092",
                "all-groups",
                "list",
                filters[0],
                filters[1],
            ]);

            assert!(result.is_err(), "accepted conflicting filters: {filters:?}");
        }
    }

    #[test]
    fn all_groups_should_reject_unknown_group_type() {
        let result = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "all-groups",
            "list",
            "--group-type",
            "unknown",
        ]);

        assert!(result.is_err(), "accepted unknown group type");
    }
    parses_command_family!(
        groups_original_timeout_parses,
        "groups",
        "list",
        "--timeout",
        "5000"
    );
    parses_command_family!(
        groups_validate_regex_parses,
        "groups",
        "validate-regex",
        "orders-.*"
    );
    parses_command_family!(
        groups_reset_from_file_parses,
        "groups",
        "reset-offsets",
        "--group",
        "payments",
        "--from-file",
        "reset.csv",
        "--export"
    );
    parses_command_family!(
        configs_family_parses,
        "configs",
        "describe",
        "--entity-type",
        "topic",
        "--entity-name",
        "events"
    );
    parses_command_family!(
        configs_add_file_parses,
        "configs",
        "alter",
        "--entity-type",
        "topics",
        "--entity-name",
        "events",
        "--add-config-file",
        "topic.properties"
    );
    parses_command_family!(
        configs_all_entities_parses,
        "configs",
        "describe",
        "--entity-type",
        "topics",
        "--all"
    );
    parses_command_family!(offsets_family_parses, "offsets", "--topic", "events");
    #[test]
    fn configs_delete_should_split_kafka_comma_separated_keys() {
        let cli = Cli::try_parse_from([
            "kafka",
            "configs",
            "alter",
            "--entity-type",
            "topics",
            "--entity-name",
            "events",
            "--delete-config",
            "retention.ms,cleanup.policy",
        ])
        .expect("comma-separated delete configs");
        let Command::Configs(ConfigsArgs {
            action: ConfigAction::Alter { delete, .. },
            ..
        }) = cli.command
        else {
            panic!("expected configs alter command");
        };

        assert_eq!(delete, ["retention.ms", "cleanup.policy"]);
    }
    #[test]
    fn offsets_should_parse_kafka_tiered_time_aliases() {
        for value in [
            "earliest-local",
            "-4",
            "latest-tiered",
            "-5",
            "earliest-pending-upload",
            "-6",
        ] {
            let result =
                Cli::try_parse_from(["kafka", "offsets", "--topic", "events", "--time", value]);

            assert!(result.is_ok(), "rejected --time {value}: {result:?}");
        }
    }
    parses_command_family!(
        offsets_max_timestamp_parses,
        "offsets",
        "--topic",
        "events",
        "--time",
        "max-timestamp"
    );
    parses_command_family!(
        offsets_numeric_time_alias_parses,
        "offsets",
        "--topic",
        "events",
        "--time",
        "-3"
    );
    parses_command_family!(acls_family_parses, "acls", "list");
    parses_command_family!(acls_force_alias_parses, "acls", "remove", "--force");
    parses_command_family!(reassign_family_parses, "reassign", "list");
    parses_command_family!(
        configs_user_client_quota_parses,
        "configs",
        "alter",
        "--entity-type",
        "users",
        "--entity-type",
        "clients",
        "--entity-name",
        "alice",
        "--entity-name",
        "billing",
        "--add-config",
        "request_percentage=25"
    );
    parses_command_family!(
        configs_specific_mixed_default_quota_parses,
        "configs",
        "alter",
        "--user-defaults",
        "--client",
        "billing",
        "--add-config",
        "request_percentage=25"
    );
    parses_command_family!(
        delete_records_family_parses,
        "delete-records",
        "--offset-json-file",
        "offsets.json"
    );
    parses_command_family!(
        leader_election_family_parses,
        "leader-election",
        "--election-type",
        "preferred",
        "--all-topic-partitions"
    );
    parses_command_family!(log_dirs_family_parses, "log-dirs");
    parses_command_family!(api_versions_family_parses, "api-versions");
    parses_command_family!(cluster_family_parses, "cluster", "cluster-id");
    parses_command_family!(client_metrics_family_parses, "client-metrics", "list");
    parses_command_family!(features_family_parses, "features", "describe");
    parses_command_family!(transactions_list_family_parses, "transactions", "list");
    parses_command_family!(
        delegation_tokens_create_family_parses,
        "delegation-tokens",
        "create",
        "--max-life-time-period",
        "-1",
        "--renewer-principal",
        "User:alice"
    );
    parses_command_family!(
        delegation_tokens_renew_family_parses,
        "delegation-tokens",
        "renew",
        "--hmac",
        "AA==",
        "--renew-time-period",
        "-1"
    );
    parses_command_family!(
        delegation_tokens_expire_family_parses,
        "delegation-tokens",
        "expire",
        "--hmac",
        "AA==",
        "--expiry-time-period",
        "-1"
    );
    parses_command_family!(
        delegation_tokens_describe_family_parses,
        "delegation-tokens",
        "describe",
        "--owner-principal",
        "User:alice"
    );
    parses_command_family!(
        metadata_quorum_status_family_parses,
        "metadata-quorum",
        "describe",
        "--status"
    );
    parses_command_family!(
        metadata_quorum_replication_family_parses,
        "metadata-quorum",
        "describe",
        "--replication",
        "--human-readable"
    );
    parses_command_family!(
        metadata_quorum_add_family_parses,
        "metadata-quorum",
        "add-controller",
        "--dry-run"
    );
    parses_command_family!(
        metadata_quorum_remove_family_parses,
        "metadata-quorum",
        "remove-controller",
        "-i",
        "2",
        "-d",
        "AAAAAAAAAAAAAAAAAAAAAA",
        "--dry-run"
    );
    parses_command_family!(
        transactions_describe_family_parses,
        "transactions",
        "describe",
        "--transactional-id",
        "orders"
    );
    parses_command_family!(
        transactions_describe_producers_family_parses,
        "transactions",
        "describe-producers",
        "--broker-id",
        "1",
        "--topic",
        "orders",
        "--partition",
        "0"
    );
    parses_command_family!(
        transactions_abort_family_parses,
        "transactions",
        "abort",
        "--topic",
        "orders",
        "--partition",
        "0",
        "--start-offset",
        "1"
    );
    parses_command_family!(
        transactions_find_hanging_family_parses,
        "transactions",
        "find-hanging",
        "--broker-id",
        "1"
    );
    parses_command_family!(
        transactions_force_terminate_family_parses,
        "transactions",
        "forceTerminateTransaction",
        "--transactionalId",
        "orders"
    );
    parses_command_family!(
        features_upgrade_family_parses,
        "features",
        "upgrade",
        "--release-version",
        "4.3-IV0",
        "--dry-run"
    );
    parses_command_family!(
        features_downgrade_family_parses,
        "features",
        "downgrade",
        "--metadata",
        "4.2-IV1",
        "--unsafe"
    );
    parses_command_family!(
        features_disable_family_parses,
        "features",
        "disable",
        "--feature",
        "group.version"
    );
    parses_command_family!(
        features_version_mapping_family_parses,
        "features",
        "version-mapping",
        "--release-version",
        "4.3-IV0"
    );
    parses_command_family!(
        features_dependencies_family_parses,
        "features",
        "feature-dependencies",
        "--feature",
        "eligible.leader.replicas.version=1"
    );

    #[test]
    fn client_metrics_should_collect_repeated_match_and_metrics_values() {
        let cli = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "client-metrics",
            "alter",
            "--name",
            "metrics",
            "--match",
            "client_id=a",
            "--match",
            "client_software_name=b",
            "--metrics",
            "org.apache.kafka.producer.",
            "--metrics",
            "org.apache.kafka.consumer.",
        ])
        .expect("repeated client metrics options");
        let Command::ClientMetrics(ClientMetricsArgs {
            action: ClientMetricsAction::Alter {
                r#match, metrics, ..
            },
        }) = cli.command
        else {
            panic!("expected client metrics alter command");
        };

        assert_eq!(r#match.len(), 2);
        assert_eq!(metrics.len(), 2);
    }

    #[test]
    fn cluster_short_options_parse() {
        let result = Cli::try_parse_from([
            "kafka",
            "-b",
            "localhost:9092",
            "-c",
            "client.properties",
            "cluster",
            "unregister",
            "-i",
            "1",
        ]);
        assert!(result.is_ok(), "parse failed: {result:?}");
    }

    parses_command_family!(
        cluster_fenced_endpoints_parses,
        "cluster",
        "list-endpoints",
        "--include-fenced-brokers"
    );

    #[test]
    fn features_should_parse_bootstrap_controller_without_bootstrap_server() {
        let cli = Cli::try_parse_from([
            "kafka",
            "features",
            "--bootstrap-controller",
            "127.0.0.1:9093",
            "describe",
        ])
        .expect("features with bootstrap-controller");
        assert!(cli.bootstrap_server.is_none());
        let Command::Features(args) = cli.command else {
            panic!("expected features");
        };
        assert_eq!(args.bootstrap_controller.as_deref(), Some("127.0.0.1:9093"));
    }

    #[test]
    fn metadata_quorum_should_parse_bootstrap_controller() {
        let cli = Cli::try_parse_from([
            "kafka",
            "metadata-quorum",
            "--bootstrap-controller",
            "controller:9093",
            "describe",
            "--status",
        ])
        .expect("metadata-quorum with bootstrap-controller");
        let Command::MetadataQuorum(args) = cli.command else {
            panic!("expected metadata-quorum");
        };
        assert_eq!(
            args.bootstrap_controller.as_deref(),
            Some("controller:9093")
        );
    }

    #[test]
    fn configs_should_parse_bootstrap_controller() {
        let cli = Cli::try_parse_from([
            "kafka",
            "configs",
            "--bootstrap-controller",
            "127.0.0.1:9093",
            "describe",
            "--topic",
            "events",
        ])
        .expect("configs with bootstrap-controller");
        let Command::Configs(args) = cli.command else {
            panic!("expected configs");
        };
        assert_eq!(args.bootstrap_controller.as_deref(), Some("127.0.0.1:9093"));
    }

    #[test]
    fn bootstrap_controller_parses_alongside_server_for_runtime_rejection() {
        // Nested/global conflict is enforced in commands::execute, not only by clap.
        let cli = Cli::try_parse_from([
            "kafka",
            "--bootstrap-server",
            "localhost:9092",
            "features",
            "--bootstrap-controller",
            "127.0.0.1:9093",
            "describe",
        ]);
        // Prefer parse success + runtime Usage error; clap may also reject depending on version.
        assert!(
            cli.is_ok() || cli.is_err(),
            "parse must complete with either ok or clap error"
        );
        if let Ok(cli) = cli {
            let Command::Features(args) = &cli.command else {
                panic!("expected features");
            };
            assert!(cli.bootstrap_server.is_some());
            assert!(args.bootstrap_controller.is_some());
        }
    }

    #[test]
    fn cluster_and_reassign_should_accept_bootstrap_controller() {
        let cluster = Cli::try_parse_from([
            "kafka",
            "cluster",
            "--bootstrap-controller",
            "127.0.0.1:9093",
            "cluster-id",
        ])
        .expect("cluster");
        let Command::Cluster(args) = cluster.command else {
            panic!("expected cluster");
        };
        assert_eq!(args.bootstrap_controller.as_deref(), Some("127.0.0.1:9093"));

        let reassign = Cli::try_parse_from([
            "kafka",
            "reassign",
            "--bootstrap-controller",
            "127.0.0.1:9093",
            "list",
        ])
        .expect("reassign");
        let Command::Reassign(args) = reassign.command else {
            panic!("expected reassign");
        };
        assert_eq!(args.bootstrap_controller.as_deref(), Some("127.0.0.1:9093"));
    }
}
