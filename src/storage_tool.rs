//! `KRaft` storage tooling (`kafka-storage.sh` / `StorageTool`).

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use bytes::Bytes;
use krafka::protocol::{Record, RecordBatch};
use uuid::Uuid;

use crate::error::{Error, Result};

const META_PROPERTIES: &str = "meta.properties";
/// Kafka reserves `bootstrap.checkpoint` for a **binary** `BatchFileReader` file.
/// Never write a non-binary marker under that name (`KafkaRaftServer` will fail to load it).
const KAFKA_BOOTSTRAP_CHECKPOINT: &str = "bootstrap.checkpoint";
#[cfg(test)]
const NATIVE_BOOTSTRAP_RESIDUAL: &str = "kafka-cli-bootstrap.residual.json";
/// Metadata partition directory created for controller format (`KRaft` layout).
const CLUSTER_METADATA_DIR: &str = "__cluster_metadata-0";

/// Storage subcommands matching Kafka's `kafka-storage.sh`.
#[derive(Debug, Clone)]
pub enum StorageAction {
    /// Print a random Kafka-compatible UUID.
    RandomUuid,
    /// Describe `meta.properties` in configured log directories.
    Info { config: PathBuf },
    /// Format log directories with cluster/node metadata.
    Format {
        config: PathBuf,
        cluster_id: String,
        ignore_formatted: bool,
        release_version: Option<String>,
        feature: Vec<String>,
        standalone: bool,
        no_initial_controllers: bool,
        initial_controllers: Option<String>,
        add_scram: Vec<String>,
    },
    /// Offline metadata version → feature mapping (reuses local feature tables when possible).
    VersionMapping { release_version: Option<String> },
    /// Offline feature dependency lookup.
    FeatureDependencies { feature: Vec<String> },
}

/// Execute a storage tool action.
pub fn storage(action: StorageAction) -> Result<()> {
    match action {
        StorageAction::RandomUuid => {
            println!("{}", URL_SAFE_NO_PAD.encode(Uuid::new_v4().as_bytes()));
            Ok(())
        }
        StorageAction::Info { config } => storage_info(&config),
        StorageAction::Format {
            config,
            cluster_id,
            ignore_formatted,
            release_version,
            feature,
            standalone,
            no_initial_controllers,
            initial_controllers,
            add_scram,
        } => storage_format(
            &config,
            &cluster_id,
            ignore_formatted,
            release_version.as_deref(),
            &feature,
            standalone,
            no_initial_controllers,
            initial_controllers.as_deref(),
            &add_scram,
        ),
        StorageAction::VersionMapping { release_version } => {
            print!("{}", version_mapping(release_version.as_deref())?);
            Ok(())
        }
        StorageAction::FeatureDependencies { feature } => {
            print!("{}", feature_dependencies(&feature)?);
            Ok(())
        }
    }
}

fn storage_info(config_path: &Path) -> Result<()> {
    let props = load_server_config(config_path)?;
    let kraft = !process_roles(&props).is_empty();
    let directories = log_directories(&props);
    let mut problems = Vec::new();
    let mut found = Vec::new();
    let mut prev: Option<MetaProperties> = None;

    for directory in &directories {
        let path = Path::new(directory);
        if !path.is_dir() {
            problems.push(format!("{directory} is not a directory"));
            continue;
        }
        found.push(directory.clone());
        let meta_path = path.join(META_PROPERTIES);
        if !meta_path.exists() {
            problems.push(format!("{directory} is not formatted"));
            continue;
        }
        let meta = read_meta_properties(&meta_path)?;
        println!("Found meta.properties file in {directory}:");
        print_meta(&meta);
        if let Some(previous) = &prev {
            if previous.cluster_id != meta.cluster_id {
                problems.push(format!(
                    "Inconsistent cluster.id between {directory} and a previous directory"
                ));
            }
            if previous.node_id != meta.node_id {
                problems.push(format!(
                    "Inconsistent node.id between {directory} and a previous directory"
                ));
            }
        }
        prev = Some(meta);
    }

    if found.is_empty() {
        problems.push("No log directories found in the configuration".into());
    }
    if kraft {
        println!("Found KRaft mode configuration.");
    } else {
        println!("Found ZooKeeper mode configuration (legacy). Formatting requires KRaft.");
    }
    if problems.is_empty() {
        println!("All of the log directories are acceptably formatted.");
        Ok(())
    } else {
        for problem in &problems {
            eprintln!("Problem: {problem}");
        }
        Err(Error::Config(format!(
            "{} problem(s) found in log directories",
            problems.len()
        )))
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "format mirrors Kafka StorageTool flags"
)]
#[expect(
    clippy::too_many_lines,
    reason = "format validation and publication stay in one ordered transaction"
)]
fn storage_format(
    config_path: &Path,
    cluster_id: &str,
    ignore_formatted: bool,
    release_version: Option<&str>,
    feature: &[String],
    standalone: bool,
    no_initial_controllers: bool,
    initial_controllers: Option<&str>,
    add_scram: &[String],
) -> Result<()> {
    let props = load_server_config(config_path)?;
    let unstable_feature_versions = unstable_features_enabled(&props)?;
    let roles = process_roles(&props);
    if roles.is_empty() {
        return Err(Error::Usage(
            "The kafka configuration file appears to be for a legacy cluster. Formatting is only supported for clusters in KRaft mode.".into(),
        ));
    }
    let node_id = props
        .get("node.id")
        .or_else(|| props.get("broker.id"))
        .ok_or_else(|| Error::Config("node.id is required in KRaft mode".into()))?
        .parse::<i32>()
        .map_err(|error| Error::Config(format!("invalid node.id: {error}")))?;

    if node_id < 0 {
        return Err(Error::Config("node.id must be non-negative".into()));
    }
    // Validate and encode before creating any directory or publishing meta.properties.
    let dynamic = standalone || initial_controllers.is_some() || no_initial_controllers;
    if feature.iter().any(|f| {
        f == if dynamic {
            "kraft.version=0"
        } else {
            "kraft.version=1"
        }
    }) {
        return Err(Error::Usage(
            "kraft.version conflicts with quorum configuration".into(),
        ));
    }
    let release_version = release_version.or_else(|| {
        if feature.iter().any(|f| f.starts_with("metadata.version=")) {
            None
        } else if unstable_feature_versions {
            Some("4.5-IV0")
        } else if dynamic {
            Some("4.0-IV3")
        } else {
            None
        }
    });
    let checkpoint = bootstrap_checkpoint_with_policy(
        release_version,
        feature,
        add_scram,
        unstable_feature_versions,
    )?;
    if usize::from(standalone)
        + usize::from(initial_controllers.is_some())
        + usize::from(no_initial_controllers)
        > 1
    {
        return Err(Error::Usage(
            "only one dynamic quorum bootstrap option may be specified".into(),
        ));
    }
    if dynamic
        && props
            .get("controller.quorum.voters")
            .is_some_and(|v| !v.is_empty())
    {
        return Err(Error::Usage(
            "dynamic quorum options cannot be used with controller.quorum.voters".into(),
        ));
    }
    if dynamic
        && effective_metadata_level(release_version, feature, unstable_feature_versions)? < 21
    {
        return Err(Error::Usage(
            "dynamic quorum requires metadata.version >= 3.9".into(),
        ));
    }
    let is_controller = roles.iter().any(|role| role == "controller");
    if is_controller
        && props
            .get("controller.quorum.voters")
            .is_none_or(String::is_empty)
        && !standalone
        && initial_controllers.is_none()
        && !no_initial_controllers
    {
        return Err(Error::Usage(
            "Because controller.quorum.voters is not set on this controller, you must specify one of --standalone, --initial-controllers, or --no-initial-controllers.".into(),
        ));
    }

    let directories = log_directories(&props);
    if directories.is_empty() {
        return Err(Error::Config(
            "no log.dirs / metadata.log.dir found in configuration".into(),
        ));
    }
    let metadata_log_dir = props
        .get("metadata.log.dir")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| directories.first().cloned());
    let voters = if dynamic {
        Some(dynamic_voters(
            &props,
            node_id,
            standalone,
            initial_controllers,
        )?)
    } else {
        None
    };

    // Preflight every directory before modifying any of them.
    for directory in &directories {
        let path = Path::new(directory);
        if path.join(META_PROPERTIES).exists() && !ignore_formatted {
            return Err(Error::Config(format!(
                "log directory {directory} is already formatted. Use --ignore-formatted to skip."
            )));
        }
        ensure_no_text_reserved_bootstrap(path)?;
    }
    for directory in &directories {
        let path = Path::new(directory);
        fs::create_dir_all(path)?;
        let meta_path = path.join(META_PROPERTIES);
        if meta_path.exists() {
            if ignore_formatted {
                println!("Skipping already formatted directory {directory}");
                continue;
            }
            return Err(Error::Config(format!(
                "log directory {directory} is already formatted. Use --ignore-formatted to skip."
            )));
        }
        let is_metadata_dir = metadata_log_dir.as_deref() == Some(directory.as_str());
        if is_controller && is_metadata_dir {
            ensure_no_text_reserved_bootstrap(path)?;
        }
        let directory_id = if is_metadata_dir {
            voters
                .as_ref()
                .and_then(|v| v.iter().find(|v| v.id == node_id))
                .map_or_else(Uuid::new_v4, |v| v.directory)
        } else {
            Uuid::new_v4()
        };
        let meta = MetaProperties {
            version: 1,
            cluster_id: Some(cluster_id.to_owned()),
            node_id: Some(node_id),
            directory_id: Some(URL_SAFE_NO_PAD.encode(directory_id.as_bytes())),
        };
        // Publish the completion marker only after the binary checkpoint is durable.
        let temporary = path.join("bootstrap.checkpoint.tmp");
        let mut file = File::create(&temporary)?;
        file.write_all(&checkpoint)?;
        file.sync_all()?;
        fs::rename(&temporary, path.join(KAFKA_BOOTSTRAP_CHECKPOINT))?;
        if is_metadata_dir && let Some(voters) = &voters {
            let snapshot = dynamic_snapshot(&checkpoint, voters, &props)?;
            let partition = path.join(CLUSTER_METADATA_DIR);
            fs::create_dir_all(&partition)?;
            let temp = partition.join("00000000000000000000-0000000000.snapshot.tmp");
            let mut file = File::create(&temp)?;
            file.write_all(&snapshot)?;
            file.sync_all()?;
            fs::rename(
                temp,
                partition.join("00000000000000000000-0000000000.checkpoint"),
            )?;
        }
        write_meta_properties(&meta_path, &meta)?;
        println!("Formatting {directory} with metadata:");
        print_meta(&meta);
        if let Some(version) = release_version {
            println!("  release.version={version}");
        }
        for item in feature {
            println!("  feature={item}");
        }
    }
    Ok(())
}

fn ensure_no_text_reserved_bootstrap(metadata_dir: &Path) -> Result<()> {
    let reserved = metadata_dir.join(KAFKA_BOOTSTRAP_CHECKPOINT);
    if !reserved.exists() {
        return Ok(());
    }
    let head = peek_file_prefix(&reserved, 8)?;
    if looks_like_text_or_json(&head) {
        return Err(Error::Config(format!(
            "refusing to format: {} exists and is not a Kafka binary bootstrap.checkpoint (looks like text/JSON). Remove it or reformat with official kafka-storage after cleanup.",
            reserved.display()
        )));
    }
    Ok(())
}

// Kafka AbstractApiMessageSerde frame v1, FeatureLevelRecord v0 (flexible).
fn feature_record(name: &str, level: i16) -> Result<Vec<u8>> {
    let mut value = vec![1, 12, 0];
    compact_bytes(&mut value, name.as_bytes())?;
    value.extend_from_slice(&level.to_be_bytes());
    value.push(0); // tagged fields
    Ok(value)
}

struct InitialVoter {
    id: i32,
    host: String,
    port: u16,
    directory: Uuid,
}

fn dynamic_voters(
    props: &HashMap<String, String>,
    node: i32,
    standalone: bool,
    initial: Option<&str>,
) -> Result<Vec<InitialVoter>> {
    let mut voters = Vec::new();
    if standalone {
        let listener = props
            .get("controller.listener.names")
            .and_then(|v| v.split(',').next())
            .ok_or_else(|| Error::Config("controller.listener.names is required".into()))?;
        let endpoint = props
            .get("listeners")
            .and_then(|v| {
                v.split(',').find_map(|v| {
                    v.split_once("://")
                        .filter(|(name, _)| *name == listener)
                        .map(|(_, endpoint)| endpoint)
                })
            })
            .ok_or_else(|| Error::Config("controller listener missing in listeners".into()))?;
        let (host, port) = parse_endpoint(endpoint)?;
        voters.push(InitialVoter {
            id: node,
            host: if host.is_empty() {
                "localhost".into()
            } else {
                host
            },
            port,
            directory: Uuid::new_v4(),
        });
    } else if let Some(initial) = initial {
        for item in initial.split(',') {
            let (id, endpoint) = item.split_once('@').ok_or_else(|| {
                Error::Usage("initial controller must be ID@HOST:PORT:DIRECTORY_ID".into())
            })?;
            let (endpoint, directory) = endpoint
                .rsplit_once(':')
                .ok_or_else(|| Error::Usage("missing controller directory id".into()))?;
            let id = id
                .parse::<i32>()
                .map_err(|_| Error::Usage("invalid controller id".into()))?;
            if id < 0 || voters.iter().any(|v: &InitialVoter| v.id == id) {
                return Err(Error::Usage(
                    "negative or duplicate initial controller id".into(),
                ));
            }
            let bytes = URL_SAFE_NO_PAD
                .decode(directory)
                .map_err(|_| Error::Usage("invalid controller directory UUID".into()))?;
            let directory = Uuid::from_slice(&bytes)
                .map_err(|_| Error::Usage("invalid controller directory UUID".into()))?;
            let (host, port) = parse_endpoint(endpoint)?;
            voters.push(InitialVoter {
                id,
                host,
                port,
                directory,
            });
        }
    }
    Ok(voters)
}

fn parse_endpoint(endpoint: &str) -> Result<(String, u16)> {
    let (host, port) = endpoint
        .rsplit_once(':')
        .ok_or_else(|| Error::Usage("endpoint requires HOST:PORT".into()))?;
    let port = port
        .parse::<u16>()
        .map_err(|_| Error::Usage("invalid endpoint port".into()))?;
    if port == 0 {
        return Err(Error::Usage("endpoint port must be nonzero".into()));
    }
    Ok((
        host.trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned(),
        port,
    ))
}

fn dynamic_snapshot(
    checkpoint: &[u8],
    voters: &[InitialVoter],
    props: &HashMap<String, String>,
) -> Result<Vec<u8>> {
    use krafka::protocol::LazyRecordBatch;
    let listener = props
        .get("controller.listener.names")
        .and_then(|v| v.split(',').next())
        .ok_or_else(|| Error::Config("controller.listener.names is required".into()))?;
    let mut snapshot = Vec::new();
    let mut header = vec![0, 0];
    header.extend_from_slice(&0_i64.to_be_bytes());
    header.push(0);
    append_batch(&mut snapshot, 0, Some(3), vec![header])?;
    append_batch(&mut snapshot, 1, Some(5), vec![vec![0, 0, 0, 1, 0]])?;
    let mut offset = 2;
    if !voters.is_empty() {
        let mut value = vec![0, 0];
        // compact array length (each encoded voter is nonempty).
        let length = u8::try_from(voters.len() + 1)
            .map_err(|_| Error::Usage("too many initial controllers".into()))?;
        if length >= 128 {
            return Err(Error::Usage("too many initial controllers".into()));
        }
        value.push(length);
        for voter in voters {
            value.extend_from_slice(&voter.id.to_be_bytes());
            value.extend_from_slice(voter.directory.as_bytes());
            value.push(2); // one endpoint
            compact_bytes(&mut value, listener.to_uppercase().as_bytes())?;
            compact_bytes(&mut value, voter.host.as_bytes())?;
            value.extend_from_slice(&voter.port.to_be_bytes());
            value.push(0);
            value.extend_from_slice(&[0, 0, 0, 1, 0]); // min=0, max=1, tags
            value.push(0); // voter tags
        }
        value.push(0);
        append_batch(&mut snapshot, offset, Some(6), vec![value])?;
        offset += 1;
    }
    let mut remaining = checkpoint;
    while !remaining.is_empty() {
        let batch = LazyRecordBatch::decode(&mut remaining)
            .map_err(|e| Error::Config(format!("bootstrap decode: {e}")))?;
        if !batch.attributes.is_control_batch {
            let records = batch
                .decode_all()
                .map_err(|e| Error::Config(format!("bootstrap decode: {e}")))?;
            let values = records
                .into_iter()
                .filter_map(|r| r.value.map(|v| v.to_vec()))
                .collect::<Vec<_>>();
            let count =
                i64::try_from(values.len()).map_err(|_| Error::Usage("too many records".into()))?;
            append_batch(&mut snapshot, offset, None, values)?;
            offset += count;
        }
    }
    append_batch(&mut snapshot, offset, Some(4), vec![vec![0, 0, 0]])?;
    Ok(snapshot)
}

fn compact_bytes(out: &mut Vec<u8>, value: &[u8]) -> Result<()> {
    let mut length = u32::try_from(value.len())
        .map_err(|_| Error::Usage("field too large".into()))?
        .checked_add(1)
        .ok_or_else(|| Error::Usage("field too large".into()))?;
    while length >= 128 {
        out.push(length.to_le_bytes()[0] & 127 | 128);
        length >>= 7;
    }
    out.push(length.to_le_bytes()[0]);
    out.extend_from_slice(value);
    Ok(())
}

fn metadata_level(release: &str) -> Result<i16> {
    let level = match release {
        "3.3" | "3.3-IV3" => 7,
        "3.4" | "3.4-IV0" => 8,
        "3.5-IV0" => 9,
        "3.5-IV1" => 10,
        "3.5" | "3.5-IV2" => 11,
        "3.6-IV0" => 12,
        "3.6-IV1" => 13,
        "3.6" | "3.6-IV2" => 14,
        "3.7-IV0" => 15,
        "3.7-IV1" => 16,
        "3.7-IV2" => 17,
        "3.7-IV3" => 18,
        "3.7" | "3.7-IV4" => 19,
        "3.8" | "3.8-IV0" => 20,
        "3.9" | "3.9-IV0" => 21,
        "4.0-IV0" => 22,
        "4.0-IV1" => 23,
        "4.0-IV2" => 24,
        "4.0" | "4.0-IV3" => 25,
        "4.1-IV0" => 26,
        "4.1" | "4.1-IV1" => 27,
        "4.2-IV0" => 28,
        "4.2" | "4.2-IV1" => 29,
        "4.3" | "4.3-IV0" => 30,
        "4.4-IV0" => 31,
        "4.4-IV1" => 32,
        "4.4" | "4.4.0" | "4.4-IV2" => 33,
        "4.5-IV0" => 34,
        _ => {
            return Err(Error::Usage(format!(
                "unsupported release-version {release}"
            )));
        }
    };
    Ok(level)
}

fn effective_metadata_level(
    release: Option<&str>,
    features: &[String],
    unstable: bool,
) -> Result<i16> {
    let metadata = features
        .iter()
        .filter_map(|f| f.strip_prefix("metadata.version="))
        .collect::<Vec<_>>();
    if metadata.len() > 1 || (!metadata.is_empty() && release.is_some()) {
        return Err(Error::Usage("metadata.version specified more than once; use only --release-version or --feature metadata.version".into()));
    }
    if let Some(value) = metadata.first() {
        let level = value
            .parse::<i16>()
            .map_err(|_| Error::Usage("invalid metadata.version feature level".into()))?;
        if !(7..=34).contains(&level) {
            return Err(Error::Unsupported(format!(
                "unsupported metadata.version {level}"
            )));
        }
        if level == 34 && !unstable {
            return Err(Error::Unsupported("metadata.version 34 (4.5-IV0) is experimental; set unstable.feature.versions.enable=true to format it".into()));
        }
        Ok(level)
    } else {
        let level =
            metadata_level(release.unwrap_or(if unstable { "4.5-IV0" } else { "3.6-IV2" }))?;
        if level > 33 && !unstable {
            return Err(Error::Unsupported(
                "4.5-IV0 is experimental; set unstable.feature.versions.enable=true to format it"
                    .into(),
            ));
        }
        Ok(level)
    }
}

pub(crate) fn metadata_release(level: i16) -> Result<&'static str> {
    const RELEASES: [&str; 28] = [
        "3.3-IV3", "3.4-IV0", "3.5-IV0", "3.5-IV1", "3.5-IV2", "3.6-IV0", "3.6-IV1", "3.6-IV2",
        "3.7-IV0", "3.7-IV1", "3.7-IV2", "3.7-IV3", "3.7-IV4", "3.8-IV0", "3.9-IV0", "4.0-IV0",
        "4.0-IV1", "4.0-IV2", "4.0-IV3", "4.1-IV0", "4.1-IV1", "4.2-IV0", "4.2-IV1", "4.3-IV0",
        "4.4-IV0", "4.4-IV1", "4.4-IV2", "4.5-IV0",
    ];
    level
        .checked_sub(7)
        .and_then(|level| usize::try_from(level).ok())
        .and_then(|i| RELEASES.get(i))
        .copied()
        .ok_or_else(|| Error::Usage(format!("unsupported metadata.version level {level}")))
}

// Kafka 4.3.1 production Feature defaults: the bootstrap version selects a
// default; it is not itself a dependency for an explicit feature override.
pub(crate) fn production_defaults(level: i16) -> [(&'static str, i16); 6] {
    [
        ("kraft.version", i16::from(level >= 21)),
        ("transaction.version", if level >= 24 { 2 } else { 0 }),
        ("group.version", i16::from(level >= 22)),
        ("eligible.leader.replicas.version", i16::from(level >= 26)),
        ("share.version", i16::from(level >= 28)),
        ("streams.version", i16::from(level >= 29)),
    ]
}

pub(crate) fn validate_feature_level(name: &str, level: i16) -> Result<()> {
    let maximum = match name {
        "transaction.version" => 2,
        "kraft.version"
        | "group.version"
        | "eligible.leader.replicas.version"
        | "share.version"
        | "streams.version" => 1,
        _ => return Err(Error::Usage(format!("unknown feature {name}"))),
    };
    if !(0..=maximum).contains(&level) {
        return Err(Error::Usage(format!("unsupported {name} level {level}")));
    }
    Ok(())
}

// The shared helpers above intentionally retain the verified 4.3.1 catalog
// used by the separate features command. Storage now targets production 4.4.
fn storage_defaults(level: i16) -> [(&'static str, i16); 6] {
    let mut defaults = production_defaults(level);
    if level >= 31 {
        for (name, value) in &mut defaults {
            if *name == "share.version" {
                *value = 2;
            }
        }
    }
    defaults
}

fn validate_storage_feature_level(name: &str, level: i16) -> Result<()> {
    if name == "share.version" && level == 2 {
        Ok(())
    } else {
        validate_feature_level(name, level)
    }
}

fn version_mapping(release: Option<&str>) -> Result<String> {
    use std::fmt::Write as _;
    let release = release.unwrap_or("4.4-IV2");
    let level = metadata_level(release)?;
    let mut output = format!("metadata.version={level} ({release})\n");
    for (name, value) in storage_defaults(level) {
        writeln!(output, "{name}={value}").map_err(|e| Error::Config(e.to_string()))?;
    }
    Ok(output)
}

/// Pure 4.3.1 dependency lookup shared with features queries. This does not
/// change bootstrap defaults or the formatter's production-version guard.
pub(crate) fn feature_dependency(name: &str, level: i16) -> Result<Option<(&'static str, i16)>> {
    validate_feature_level(name, level)?;
    Ok((name == "eligible.leader.replicas.version" && level == 1)
        .then_some(("metadata.version", 23)))
}

fn feature_dependencies(features: &[String]) -> Result<String> {
    use std::fmt::Write as _;
    if features.is_empty() {
        return Err(Error::Usage(
            "--feature is required for feature-dependencies".into(),
        ));
    }
    let mut output = String::new();
    for feature in features {
        let (name, value) = feature
            .split_once('=')
            .ok_or_else(|| Error::Usage("feature must be NAME=LEVEL".into()))?;
        let level = value
            .parse::<i16>()
            .map_err(|_| Error::Usage("invalid feature level".into()))?;
        if name == "metadata.version" {
            writeln!(
                output,
                "{name}={level} ({}) has no dependencies.",
                metadata_release(level)?
            )
            .map_err(|e| Error::Config(e.to_string()))?;
        } else {
            validate_storage_feature_level(name, level)?;
            let dependency = if name == "share.version" {
                None
            } else {
                feature_dependency(name, level)?
            };
            if dependency.is_some() {
                output.push_str(
                    "eligible.leader.replicas.version=1 requires:\n    metadata.version=23 (4.0-IV1)\n",
                );
            } else {
                writeln!(output, "{name}={level} has no dependencies.")
                    .map_err(|e| Error::Config(e.to_string()))?;
            }
        }
    }
    Ok(output)
}

fn append_batch(
    out: &mut Vec<u8>,
    offset: i64,
    control: Option<i16>,
    values: Vec<Vec<u8>>,
) -> Result<()> {
    let mut batch = RecordBatch::new();
    batch.base_offset = offset;
    batch.last_offset_delta =
        i32::try_from(values.len()).map_err(|_| Error::Usage("too many records".into()))? - 1;
    batch.attributes.is_control_batch = control.is_some();
    for (index, value) in values.into_iter().enumerate() {
        let key = control.map(|kind| {
            let mut key = vec![0, 0];
            key.extend_from_slice(&kind.to_be_bytes());
            Bytes::from(key)
        });
        batch.add_record(
            Record::new(key, Some(Bytes::from(value))).with_offset_delta(
                i32::try_from(index).map_err(|_| Error::Usage("too many records".into()))?,
            ),
        );
    }
    out.extend_from_slice(
        &batch
            .encode()
            .map_err(|e| Error::Config(format!("bootstrap batch: {e}")))?,
    );
    Ok(())
}

#[cfg(test)]
fn bootstrap_checkpoint(
    release: Option<&str>,
    features: &[String],
    scram: &[String],
) -> Result<Vec<u8>> {
    bootstrap_checkpoint_with_policy(release, features, scram, false)
}

fn bootstrap_checkpoint_with_policy(
    release: Option<&str>,
    features: &[String],
    scram: &[String],
    unstable: bool,
) -> Result<Vec<u8>> {
    let level = effective_metadata_level(release, features, unstable)?;
    if !scram.is_empty() && level < 11 {
        return Err(Error::Usage(
            "SCRAM bootstrap requires release-version >= 3.5-IV2".into(),
        ));
    }
    let mut records = vec![feature_record("metadata.version", level)?];
    let mut feature_levels = storage_defaults(level)
        .into_iter()
        .filter(|(name, _)| *name != "kraft.version")
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut seen = std::collections::HashSet::new();
    for feature in features {
        let (name, value) = feature
            .split_once('=')
            .ok_or_else(|| Error::Usage("feature must be NAME=LEVEL".into()))?;
        if !seen.insert(name) {
            return Err(Error::Usage(
                "duplicate feature or metadata.version override; use --release-version".into(),
            ));
        }
        if name == "metadata.version" {
            continue;
        }
        let value = value
            .parse::<i16>()
            .map_err(|_| Error::Usage("invalid feature level".into()))?;
        validate_storage_feature_level(name, value)?;
        if name == "eligible.leader.replicas.version" && value == 1 && level < 23 {
            return Err(Error::Usage(
                "eligible.leader.replicas.version=1 requires metadata.version >= 23 (4.0-IV1)"
                    .into(),
            ));
        }
        if name != "kraft.version" {
            feature_levels.insert(name, value);
        }
    }
    for (name, value) in feature_levels {
        if value > 0 {
            records.push(feature_record(name, value)?);
        }
    }
    let mut credentials = std::collections::HashSet::new();
    for argument in scram {
        let record = scram_record(argument)?;
        // The flexible name length and mechanism identify a credential; reject duplicates
        // before any filesystem mutation, including duplicates with different passwords.
        let body = argument
            .split_once('[')
            .map_or("", |(_, body)| body)
            .trim_end_matches(']');
        let name = body
            .split(',')
            .find_map(|f| f.strip_prefix("name="))
            .unwrap_or("")
            .trim_matches('"');
        let mechanism = argument
            .split_once('=')
            .map_or("", |(mechanism, _)| mechanism);
        if !credentials.insert((name.to_owned(), mechanism.to_owned())) {
            return Err(Error::Usage("duplicate SCRAM user and mechanism".into()));
        }
        records.push(record);
    }
    let count = i64::try_from(records.len())
        .map_err(|_| Error::Usage("too many bootstrap records".into()))?;
    let mut out = Vec::new();
    let mut header = vec![0, 0];
    header.extend_from_slice(&0_i64.to_be_bytes());
    header.push(0);
    append_batch(&mut out, 0, Some(3), vec![header])?;
    append_batch(&mut out, 1, None, records)?;
    append_batch(&mut out, count + 1, Some(4), vec![vec![0, 0, 0]])?;
    Ok(out)
}

fn scram_record(argument: &str) -> Result<Vec<u8>> {
    use base64::engine::general_purpose::STANDARD;
    use hmac::{Hmac, Mac};
    use sha2::{Digest, Sha256, Sha512};
    let invalid = || {
        Error::Usage("invalid --add-scram: expected SCRAM-SHA-256/512=[name=...,password=...], optional salt, saltedpassword and iterations".into())
    };
    let (mechanism, body) = argument.split_once('=').ok_or_else(invalid)?;
    let mechanism = match mechanism {
        "SCRAM-SHA-256" => 1,
        "SCRAM-SHA-512" => 2,
        _ => return Err(invalid()),
    };
    let body = body
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(invalid)?;
    let mut fields = HashMap::new();
    for field in body.split(',') {
        let (name, value) = field.split_once('=').ok_or_else(invalid)?;
        if !["name", "password", "salt", "saltedpassword", "iterations"].contains(&name)
            || fields.insert(name, value.trim_matches('"')).is_some()
        {
            return Err(invalid());
        }
    }
    let name = fields
        .get("name")
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?;
    let iterations = fields
        .get("iterations")
        .map_or(Ok(4096_u32), |s| s.parse().map_err(|_| invalid()))?;
    if !(4096..=16384).contains(&iterations) {
        return Err(invalid());
    }
    let salt = match fields.get("salt") {
        Some(value) => STANDARD.decode(value).map_err(|_| invalid())?,
        None => Uuid::new_v4().as_bytes().to_vec(),
    };
    if salt.is_empty() {
        return Err(invalid());
    }
    let mut salted = vec![0; if mechanism == 1 { 32 } else { 64 }];
    if let Some(value) = fields.get("saltedpassword") {
        if !fields.contains_key("salt") || fields.contains_key("password") {
            return Err(invalid());
        }
        salted = STANDARD.decode(value).map_err(|_| invalid())?;
        if salted.len() != if mechanism == 1 { 32 } else { 64 } {
            return Err(invalid());
        }
    } else {
        let password = fields.get("password").ok_or_else(invalid)?;
        if mechanism == 1 {
            pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, iterations, &mut salted);
        } else {
            pbkdf2::pbkdf2_hmac::<Sha512>(password.as_bytes(), &salt, iterations, &mut salted);
        }
    }
    let (stored, server) = if mechanism == 1 {
        let mut client = Hmac::<Sha256>::new_from_slice(&salted).map_err(|_| invalid())?;
        client.update(b"Client Key");
        let stored = Sha256::digest(client.finalize().into_bytes()).to_vec();
        let mut server = Hmac::<Sha256>::new_from_slice(&salted).map_err(|_| invalid())?;
        server.update(b"Server Key");
        (stored, server.finalize().into_bytes().to_vec())
    } else {
        let mut client = Hmac::<Sha512>::new_from_slice(&salted).map_err(|_| invalid())?;
        client.update(b"Client Key");
        let stored = Sha512::digest(client.finalize().into_bytes()).to_vec();
        let mut server = Hmac::<Sha512>::new_from_slice(&salted).map_err(|_| invalid())?;
        server.update(b"Server Key");
        (stored, server.finalize().into_bytes().to_vec())
    };
    let mut record = vec![1, 11, 0];
    compact_bytes(&mut record, name.as_bytes())?;
    record.push(mechanism);
    for value in [&salt, &stored, &server] {
        compact_bytes(&mut record, value)?;
    }
    record.extend_from_slice(&iterations.to_be_bytes());
    record.push(0);
    Ok(record)
}

fn peek_file_prefix(path: &Path, n: usize) -> Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut buf = vec![0_u8; n];
    let read = file.read(&mut buf)?;
    buf.truncate(read);
    Ok(buf)
}

fn looks_like_text_or_json(bytes: &[u8]) -> bool {
    let trimmed: Vec<u8> = bytes
        .iter()
        .copied()
        .skip_while(u8::is_ascii_whitespace)
        .collect();
    matches!(trimmed.first(), Some(b'{' | b'[' | b'"' | b'#' | b'/'))
        || trimmed
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MetaProperties {
    version: i32,
    cluster_id: Option<String>,
    node_id: Option<i32>,
    directory_id: Option<String>,
}

fn print_meta(meta: &MetaProperties) {
    println!("  version={}", meta.version);
    if let Some(cluster_id) = &meta.cluster_id {
        println!("  cluster.id={cluster_id}");
    }
    if let Some(node_id) = meta.node_id {
        println!("  node.id={node_id}");
    }
    if let Some(directory_id) = &meta.directory_id {
        println!("  directory.id={directory_id}");
    }
}

fn read_meta_properties(path: &Path) -> Result<MetaProperties> {
    let mut text = String::new();
    File::open(path)?.read_to_string(&mut text)?;
    let mut version = 0;
    let mut cluster_id = None;
    let mut node_id = None;
    let mut directory_id = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "version" => {
                version = value.trim().parse().map_err(|error| {
                    Error::Config(format!("invalid version in meta.properties: {error}"))
                })?;
            }
            "cluster.id" => cluster_id = Some(value.trim().to_owned()),
            "node.id" | "broker.id" => {
                node_id = Some(
                    value
                        .trim()
                        .parse()
                        .map_err(|error| Error::Config(format!("invalid node.id: {error}")))?,
                );
            }
            "directory.id" => directory_id = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    if version >= 1 {
        if cluster_id.is_none() {
            return Err(Error::Config(
                "cluster.id was not found in meta.properties".into(),
            ));
        }
        if node_id.is_none() {
            return Err(Error::Config(
                "node.id was not found in meta.properties".into(),
            ));
        }
    }
    Ok(MetaProperties {
        version,
        cluster_id,
        node_id,
        directory_id,
    })
}

fn write_meta_properties(path: &Path, meta: &MetaProperties) -> Result<()> {
    let temporary = path.with_extension("properties.tmp");
    let mut file = File::create(&temporary)?;
    writeln!(file, "#")?;
    writeln!(file, "# generated by kafka-cli storage format")?;
    writeln!(file, "version={}", meta.version)?;
    if let Some(cluster_id) = &meta.cluster_id {
        writeln!(file, "cluster.id={cluster_id}")?;
    }
    if let Some(node_id) = meta.node_id {
        writeln!(file, "node.id={node_id}")?;
    }
    if let Some(directory_id) = &meta.directory_id {
        writeln!(file, "directory.id={directory_id}")?;
    }
    file.sync_all()?;
    fs::rename(temporary, path)?;
    Ok(())
}

fn load_server_config(path: &Path) -> Result<HashMap<String, String>> {
    crate::config::load_properties(path)
}

fn unstable_features_enabled(props: &HashMap<String, String>) -> Result<bool> {
    match props.get("unstable.feature.versions.enable") {
        None => Ok(false),
        Some(value) if value.trim().eq_ignore_ascii_case("true") => Ok(true),
        Some(value) if value.trim().eq_ignore_ascii_case("false") => Ok(false),
        Some(_) => Err(Error::Config(
            "unstable.feature.versions.enable must be true or false".into(),
        )),
    }
}

fn process_roles(props: &HashMap<String, String>) -> Vec<String> {
    props
        .get("process.roles")
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|role| !role.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn log_directories(props: &HashMap<String, String>) -> Vec<String> {
    let mut directories = Vec::new();
    if let Some(log_dirs) = props.get("log.dirs").or_else(|| props.get("log.dir")) {
        for dir in log_dirs.split(',') {
            let dir = dir.trim();
            if !dir.is_empty() {
                directories.push(dir.to_owned());
            }
        }
    }
    if let Some(metadata) = props.get("metadata.log.dir") {
        let metadata = metadata.trim();
        if !metadata.is_empty() && !directories.iter().any(|dir| dir == metadata) {
            directories.push(metadata.to_owned());
        }
    }
    let mut seen = std::collections::HashSet::new();
    directories.retain(|directory| seen.insert(directory.clone()));
    directories
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn scram_invalid_inputs_are_rejected_without_exposing_secrets() {
        for argument in [
            "SCRAM-SHA-256=[name=u,password=secret,iterations=4095]",
            "SCRAM-SHA-512=[name=u,password=secret,iterations=16385]",
            "SCRAM-SHA-256=[name=u,password=secret,salt=%%%]",
            "SCRAM-SHA-256=[name=u,saltedpassword=%%%]",
            "SCRAM-SHA-256=[name=u,password=secret,password=secret]",
            "SCRAM-SHA-999=[name=u,password=secret]",
        ] {
            let error = scram_record(argument).expect_err("invalid credential");
            assert!(!error.to_string().contains("secret"));
        }
        let duplicate = vec![
            "SCRAM-SHA-256=[name=u,password=x]".into(),
            "SCRAM-SHA-256=[password=y,name=u]".into(),
        ];
        assert!(
            bootstrap_checkpoint(None, &[], &duplicate)
                .expect_err("duplicate")
                .to_string()
                .contains("duplicate")
        );
        assert!(
            bootstrap_checkpoint(
                None,
                &[],
                &[
                    "SCRAM-SHA-256=[name=u,password=x]".into(),
                    "SCRAM-SHA-512=[name=u,password=y]".into()
                ]
            )
            .is_ok()
        );
    }

    #[test]
    fn checkpoint_write_failure_does_not_publish_meta_properties() {
        let temp = TempDir::new().unwrap();
        let log = temp.path().join("log");
        fs::create_dir_all(log.join("bootstrap.checkpoint.tmp")).unwrap();
        let config = temp.path().join("server.properties");
        fs::write(
            &config,
            format!(
                "process.roles=broker\nnode.id=1\nlog.dirs={}\n",
                log.display()
            ),
        )
        .unwrap();
        storage(StorageAction::Format {
            config,
            cluster_id: "test".into(),
            ignore_formatted: false,
            release_version: None,
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec![],
        })
        .expect_err("write fails");
        assert!(!log.join(META_PROPERTIES).exists());
    }

    #[test]
    fn random_uuid_action_should_succeed() {
        storage(StorageAction::RandomUuid).expect("uuid");
    }

    #[test]
    fn format_and_info_should_round_trip_meta_properties() {
        let dir = TempDir::new().expect("temp");
        let log_dir = dir.path().join("kafka-logs");
        fs::create_dir_all(&log_dir).expect("mkdir");
        let config_path = dir.path().join("server.properties");
        let mut config = File::create(&config_path).expect("config");
        writeln!(config, "process.roles=broker,controller").unwrap();
        writeln!(config, "node.id=1").unwrap();
        writeln!(config, "log.dirs={}", log_dir.display()).unwrap();
        writeln!(config, "metadata.log.dir={}", log_dir.display()).unwrap();
        writeln!(config, "controller.quorum.voters=1@localhost:9093").unwrap();
        drop(config);

        storage(StorageAction::Format {
            config: config_path.clone(),
            cluster_id: "test-cluster".into(),
            ignore_formatted: false,
            release_version: Some("3.7-IV0".into()),
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec![],
        })
        .expect("format");

        let meta = read_meta_properties(&log_dir.join(META_PROPERTIES)).expect("read meta");
        assert_eq!(meta.version, 1);
        assert_eq!(meta.cluster_id.as_deref(), Some("test-cluster"));
        assert_eq!(meta.node_id, Some(1));
        assert!(meta.directory_id.is_some());

        let checkpoint = fs::read(log_dir.join(KAFKA_BOOTSTRAP_CHECKPOINT)).expect("checkpoint");
        assert!(!looks_like_text_or_json(&checkpoint));
        assert!(!log_dir.join(NATIVE_BOOTSTRAP_RESIDUAL).exists());

        storage(StorageAction::Info {
            config: config_path,
        })
        .expect("info");
    }

    #[test]
    fn broker_only_format_should_not_write_controller_bootstrap_artifacts() {
        let dir = TempDir::new().expect("temp");
        let log_dir = dir.path().join("data");
        fs::create_dir_all(&log_dir).expect("mkdir");
        let config_path = dir.path().join("server.properties");
        let mut config = File::create(&config_path).expect("config");
        writeln!(config, "process.roles=broker").unwrap();
        writeln!(config, "node.id=2").unwrap();
        writeln!(config, "log.dirs={}", log_dir.display()).unwrap();
        drop(config);

        storage(StorageAction::Format {
            config: config_path,
            cluster_id: "broker-cluster".into(),
            ignore_formatted: false,
            release_version: None,
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec![],
        })
        .expect("format broker");

        assert!(log_dir.join(META_PROPERTIES).is_file());
        assert!(log_dir.join(KAFKA_BOOTSTRAP_CHECKPOINT).exists());
        assert!(!log_dir.join(NATIVE_BOOTSTRAP_RESIDUAL).exists());
        assert!(!log_dir.join(CLUSTER_METADATA_DIR).exists());
    }

    #[test]
    fn format_should_refuse_existing_text_bootstrap_checkpoint() {
        let dir = TempDir::new().expect("temp");
        let log_dir = dir.path().join("kafka-logs");
        fs::create_dir_all(&log_dir).expect("mkdir");
        // Simulate a bad prior run that wrote JSON under the reserved name.
        fs::write(
            log_dir.join(KAFKA_BOOTSTRAP_CHECKPOINT),
            "{\n  \"bad\": true\n}\n",
        )
        .expect("write bad checkpoint");
        let config_path = dir.path().join("server.properties");
        let mut config = File::create(&config_path).expect("config");
        writeln!(config, "process.roles=controller").unwrap();
        writeln!(config, "node.id=1").unwrap();
        writeln!(config, "log.dirs={}", log_dir.display()).unwrap();
        writeln!(config, "metadata.log.dir={}", log_dir.display()).unwrap();
        writeln!(config, "controller.quorum.voters=1@localhost:9093").unwrap();
        drop(config);

        let error = storage(StorageAction::Format {
            config: config_path,
            cluster_id: "refuse-cluster".into(),
            ignore_formatted: false,
            release_version: None,
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec![],
        })
        .expect_err("must refuse text bootstrap.checkpoint");
        assert!(
            error.to_string().contains("bootstrap.checkpoint"),
            "error: {error}"
        );
    }

    #[test]
    fn looks_like_text_or_json_should_detect_common_markers() {
        assert!(looks_like_text_or_json(b"  {\"a\":1}"));
        assert!(looks_like_text_or_json(b"[1,2]"));
        assert!(looks_like_text_or_json(b"# comment"));
        assert!(looks_like_text_or_json(b"partial-native"));
        assert!(!looks_like_text_or_json(&[0x00, 0x01, 0x02, 0xff]));
    }

    #[test]
    fn process_roles_and_log_directories_should_parse_server_properties() {
        let mut props = HashMap::new();
        assert!(process_roles(&props).is_empty());
        props.insert("process.roles".into(), " broker , controller , ".into());
        assert_eq!(
            process_roles(&props),
            vec!["broker".to_owned(), "controller".to_owned()]
        );

        props.insert("log.dirs".into(), "/a,/b".into());
        props.insert("metadata.log.dir".into(), "/meta".into());
        let dirs = log_directories(&props);
        assert!(dirs.contains(&"/a".to_owned()));
        assert!(dirs.contains(&"/b".to_owned()));
        assert!(dirs.contains(&"/meta".to_owned()));
        assert_eq!(dirs.len(), 3);
    }

    #[test]
    fn format_should_reject_legacy_non_kraft_config() {
        let dir = TempDir::new().expect("temp");
        let log_dir = dir.path().join("logs");
        fs::create_dir_all(&log_dir).expect("mkdir");
        let config_path = dir.path().join("server.properties");
        let mut config = File::create(&config_path).expect("config");
        // No process.roles => legacy ZK mode
        writeln!(config, "broker.id=1").unwrap();
        writeln!(config, "log.dirs={}", log_dir.display()).unwrap();
        drop(config);
        let err = storage(StorageAction::Format {
            config: config_path,
            cluster_id: "legacy".into(),
            ignore_formatted: false,
            release_version: None,
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec![],
        })
        .expect_err("legacy");
        assert!(
            err.to_string().contains("KRaft") || err.to_string().contains("legacy"),
            "{err}"
        );
    }

    #[test]
    fn format_should_reject_add_scram_and_missing_controller_flags() {
        let dir = TempDir::new().expect("temp");
        let log_dir = dir.path().join("logs");
        fs::create_dir_all(&log_dir).expect("mkdir");
        let config_path = dir.path().join("server.properties");
        let mut config = File::create(&config_path).expect("config");
        writeln!(config, "process.roles=controller").unwrap();
        writeln!(config, "node.id=1").unwrap();
        writeln!(config, "log.dirs={}", log_dir.display()).unwrap();
        writeln!(config, "metadata.log.dir={}", log_dir.display()).unwrap();
        // no controller.quorum.voters
        drop(config);

        let err = storage(StorageAction::Format {
            config: config_path.clone(),
            cluster_id: "c".into(),
            ignore_formatted: false,
            release_version: None,
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec!["SCRAM-SHA-256=[password=x]".into()],
        })
        .expect_err("scram");
        assert!(
            err.to_string().contains("SCRAM") || err.to_string().contains("add-scram"),
            "{err}"
        );

        let err = storage(StorageAction::Format {
            config: config_path,
            cluster_id: "c".into(),
            ignore_formatted: false,
            release_version: None,
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec![],
        })
        .expect_err("voters required");
        assert!(
            err.to_string().contains("standalone")
                || err.to_string().contains("initial-controllers")
                || err.to_string().contains("voters"),
            "{err}"
        );
    }

    #[test]
    fn version_mapping_and_feature_dependencies_actions_should_succeed() {
        storage(StorageAction::VersionMapping {
            release_version: Some("3.7-IV0".into()),
        })
        .expect("version-mapping");
        storage(StorageAction::FeatureDependencies {
            feature: vec!["metadata.version=20".into()],
        })
        .expect("feature-dependencies");
        let err = storage(StorageAction::FeatureDependencies { feature: vec![] })
            .expect_err("feature required");
        assert!(err.to_string().contains("feature"), "{err}");
    }

    #[test]
    fn mapping_and_bootstrap_use_the_same_streams_release_boundary() {
        assert!(
            version_mapping(Some("4.2-IV0"))
                .unwrap()
                .contains("streams.version=0\n")
        );
        assert!(
            version_mapping(Some("4.2-IV1"))
                .unwrap()
                .contains("streams.version=1\n")
        );
        assert!(
            version_mapping(None)
                .unwrap()
                .starts_with("metadata.version=33 (4.4-IV2)\n")
        );
        assert!(
            feature_dependencies(&["eligible.leader.replicas.version=1".into()])
                .unwrap()
                .contains("metadata.version=23 (4.0-IV1)")
        );
        assert_eq!(
            feature_dependencies(&["streams.version=1".into()]).unwrap(),
            "streams.version=1 has no dependencies.\n"
        );
        // A feature's default activation release is not an explicit dependency.
        assert!(
            bootstrap_checkpoint(
                Some("3.9-IV0"),
                &["streams.version=1".into(), "group.version=1".into()],
                &[]
            )
            .is_ok()
        );
        assert!(
            bootstrap_checkpoint(
                Some("4.0-IV0"),
                &["eligible.leader.replicas.version=1".into()],
                &[]
            )
            .is_err()
        );
        assert!(metadata_release(i16::MIN).is_err());
        assert!(feature_dependencies(&["metadata.version=-32768".into()]).is_err());
        assert!(feature_dependencies(&["streams.version=2".into()]).is_err());
        assert!(version_mapping(Some("not-a-release")).is_err());
    }

    #[test]
    fn info_should_report_unformatted_directory() {
        let dir = TempDir::new().expect("temp");
        let log_dir = dir.path().join("empty-logs");
        fs::create_dir_all(&log_dir).expect("mkdir");
        let config_path = dir.path().join("server.properties");
        let mut config = File::create(&config_path).expect("config");
        writeln!(config, "process.roles=broker").unwrap();
        writeln!(config, "node.id=1").unwrap();
        writeln!(config, "log.dirs={}", log_dir.display()).unwrap();
        drop(config);
        let err = storage(StorageAction::Info {
            config: config_path,
        })
        .expect_err("unformatted");
        assert!(
            err.to_string().contains("problem") || err.to_string().contains("formatted"),
            "{err}"
        );
    }

    #[test]
    fn format_ignore_formatted_should_skip_existing_meta() {
        let dir = TempDir::new().expect("temp");
        let log_dir = dir.path().join("data");
        fs::create_dir_all(&log_dir).expect("mkdir");
        let config_path = dir.path().join("server.properties");
        let mut config = File::create(&config_path).expect("config");
        writeln!(config, "process.roles=broker").unwrap();
        writeln!(config, "node.id=9").unwrap();
        writeln!(config, "log.dirs={}", log_dir.display()).unwrap();
        drop(config);

        storage(StorageAction::Format {
            config: config_path.clone(),
            cluster_id: "first".into(),
            ignore_formatted: false,
            release_version: None,
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec![],
        })
        .expect("first format");
        storage(StorageAction::Format {
            config: config_path,
            cluster_id: "second".into(),
            ignore_formatted: true,
            release_version: None,
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec![],
        })
        .expect("ignore formatted");
        let meta = read_meta_properties(&log_dir.join(META_PROPERTIES)).expect("meta");
        assert_eq!(meta.cluster_id.as_deref(), Some("first"));
    }

    #[test]
    fn invalid_release_does_not_publish_format_completion_marker() {
        let dir = TempDir::new().unwrap();
        let log_dir = dir.path().join("logs");
        let config_path = dir.path().join("server.properties");
        fs::write(
            &config_path,
            format!(
                "process.roles=broker\nnode.id=1\nlog.dirs={}\n",
                log_dir.display()
            ),
        )
        .unwrap();
        let error = storage(StorageAction::Format {
            config: config_path,
            cluster_id: "test".into(),
            ignore_formatted: false,
            release_version: Some("3.7-\"IV0\"".into()),
            feature: vec![],
            standalone: false,
            no_initial_controllers: false,
            initial_controllers: None,
            add_scram: vec![],
        })
        .expect_err("invalid release");
        assert!(error.to_string().contains("release-version"));
        assert!(!log_dir.join(META_PROPERTIES).exists());
    }

    #[test]
    fn read_meta_properties_should_require_cluster_and_node_for_v1() {
        let dir = TempDir::new().expect("temp");
        let path = dir.path().join("meta.properties");
        fs::write(&path, "version=1\n").expect("write");
        let err = read_meta_properties(&path).expect_err("missing fields");
        assert!(err.to_string().contains("cluster.id"), "{err}");
    }
}
