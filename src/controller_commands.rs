//! Controller-specific command routing. No librdkafka client or Metadata bootstrap.
use super::*;
use crate::controller::Session;

pub(super) async fn execute(
    command: &Command,
    bootstrap: &str,
    path: Option<&Path>,
    timeout: Duration,
    format: OutputFormat,
) -> Result<()> {
    let session = Session::connect(bootstrap, true, timeout, path).await?;
    match command {
        Command::Features(args) => features(&session, format, &args.action).await,
        Command::Cluster(args) => cluster(&session, format, &args.action).await,
        Command::Configs(args) => configs(&session, format, &args.action).await,
        Command::Reassign(args) => {
            if let Some(broker) = &args.broker_bootstrap_server {
                Box::pin(controller_brokers::execute(
                    &session,
                    broker,
                    args.broker_command_config.as_deref(),
                    timeout,
                    format,
                    &args.action,
                ))
                .await
            } else {
                reassign(&session, timeout, format, &args.action).await
            }
        }
        Command::Acls(args) => acl_protocol::execute(&session, format, &args.action).await,
        _ => Err(Error::Usage(
            "command does not accept controller bootstrap".into(),
        )),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "mirrors feature discovery and mutation output contracts"
)]
async fn features(session: &Session, format: OutputFormat, action: &FeatureAction) -> Result<()> {
    if matches!(
        action,
        FeatureAction::VersionMapping { .. } | FeatureAction::FeatureDependencies { .. }
    ) {
        return features_local(format, action);
    }
    if let FeatureAction::Describe { node_id } = action {
        if node_id.is_some_and(|id| id < 0) {
            return Err(Error::Usage("node ID must be non-negative".into()));
        }
        let request =
            ApiVersionsRequest::new().with_client_software("kafka-cli", env!("CARGO_PKG_VERSION"));
        let mut bytes = if let Some(id) = node_id {
            // An explicit node selector must retain that node rather than fail over.
            let connection = session.node_connection(*id).await?;
            let version = connection
                .negotiate_api_version(ApiKey::ApiVersions, 3, 3)
                .await
                .ok_or_else(|| {
                    Error::Unsupported(
                        "controller feature discovery requires ApiVersions v3".into(),
                    )
                })?;
            let bytes = connection
                .send_request(ApiKey::ApiVersions, version, |buf| request.encode_v3(buf))
                .await?;
            drop(connection);
            bytes
        } else {
            session
                .request(ApiKey::ApiVersions, 3, 3, |buf, _| request.encode_v3(buf))
                .await?
                .1
        };
        let response = krafka::protocol::ApiVersionsResponse::decode_v3(&mut bytes)?;
        check_error(response.error_code, None)?;
        let finalized = response
            .finalized_features
            .into_iter()
            .map(|f| (f.name, f.max_version_level))
            .collect::<BTreeMap<_, _>>();
        let mut rows = response
            .supported_features
            .into_iter()
            .map(|f| FeatureDescriptionRow {
                finalized_version_level: finalized.get(&f.name).copied().unwrap_or(0),
                feature: f.name,
                supported_min_version: f.min_version,
                supported_max_version: f.max_version,
                epoch: (response.finalized_features_epoch >= 0)
                    .then_some(response.finalized_features_epoch),
            })
            .collect::<Vec<_>>();
        rows.sort_by(|a, b| a.feature.cmp(&b.feature));
        return output::write_value(format, "features.describe", &rows, |rows| {
            output::table(
                [
                    "FEATURE",
                    "SUPPORTED_MIN_VERSION",
                    "SUPPORTED_MAX_VERSION",
                    "FINALIZED_VERSION_LEVEL",
                    "EPOCH",
                ],
                rows.iter().map(|r| {
                    [
                        r.feature.clone(),
                        feature_level_display(&r.feature, r.supported_min_version),
                        feature_level_display(&r.feature, r.supported_max_version),
                        feature_level_display(&r.feature, r.finalized_version_level),
                        r.epoch.map_or_else(|| "-".into(), |v| v.to_string()),
                    ]
                }),
            )
        });
    }
    let (operation, updates, dry_run) = feature_updates(action)?;
    let requested = updates
        .iter()
        .map(|u| (u.feature.clone(), u.max_version_level))
        .collect::<BTreeMap<_, _>>();
    let request = krafka::protocol::UpdateFeaturesRequest::new(updates).with_validate_only(dry_run);
    let (version, mut bytes) = session
        .request(
            ApiKey::UpdateFeatures,
            versions::UPDATE_FEATURES_MAX,
            i16::from(dry_run),
            |b, v| request.encode_versioned(v, b),
        )
        .await?;
    let response = krafka::protocol::UpdateFeaturesResponse::decode_versioned(version, &mut bytes)?;
    check_error(response.error_code.to_i16(), response.error_message)?;
    let rows = response
        .results
        .into_iter()
        .map(|r| MutationRow {
            resource: r.feature.clone(),
            status: if !r.error_code.is_ok() {
                "FAILED".into()
            } else if dry_run {
                format!(
                    "CAN {} TO {}",
                    operation.to_ascii_uppercase(),
                    requested[&r.feature]
                )
            } else if operation == "disable" {
                "DISABLED".into()
            } else {
                format!(
                    "{}D TO {}",
                    operation.to_ascii_uppercase(),
                    requested[&r.feature]
                )
            },
            error: (!r.error_code.is_ok()).then(|| {
                r.error_message
                    .unwrap_or_else(|| format!("{:?}", r.error_code))
            }),
        })
        .collect::<Vec<_>>();
    mutations(format, &format!("features.{operation}"), &rows)
}

async fn cluster(session: &Session, format: OutputFormat, action: &ClusterAction) -> Result<()> {
    match action {
        ClusterAction::Id => {
            let id = session.cluster_id().await?;
            output::write_value(format, "cluster.id", &id, |id| {
                output::table(["CLUSTER_ID"], [[id.clone()]])
            })
        }
        ClusterAction::ListEndpoints {
            include_fenced_brokers,
        } => {
            if *include_fenced_brokers {
                return Err(Error::Usage(
                    "--include-fenced-brokers requires --bootstrap-server".into(),
                ));
            }
            let rows = session
                .endpoints()
                .await?
                .into_iter()
                .map(|(id, address)| {
                    let (host, port) = address.rsplit_once(':').unwrap_or((&address, "0"));
                    BrokerRow {
                        id,
                        host: host.trim_matches(['[', ']']).into(),
                        port: port.parse().unwrap_or_default(),
                        rack: None,
                        fenced: false,
                        endpoint_type: "controller".into(),
                    }
                })
                .collect::<Vec<_>>();
            output::write_value(format, "cluster.list-endpoints", &rows, |rows| {
                broker_table(rows)
            })
        }
        ClusterAction::Unregister { id, execute } => {
            if *execute {
                let (_, mut bytes) = session
                    .request(ApiKey::UnregisterBroker, 0, 0, |b, _| {
                        id.try_encode(b)?;
                        TaggedFields::default().try_encode(b)
                    })
                    .await?;
                let _throttle = i32::decode(&mut bytes)?;
                let code = i16::decode(&mut bytes)?;
                check_error(code, decode_nullable_compact_string(&mut bytes)?)?;
            }
            write_mutation_rows(
                format,
                "cluster.unregister",
                &[MutationRow {
                    resource: format!("broker:{id}"),
                    status: if *execute { "UNREGISTERED" } else { "PREVIEW" }.into(),
                    error: None,
                }],
            )
        }
        ClusterAction::ApiVersions => {
            let request = ApiVersionsRequest::new()
                .with_client_software("kafka-cli", env!("CARGO_PKG_VERSION"));
            let (_, mut bytes) = session
                .request(ApiKey::ApiVersions, 3, 3, |b, _| request.encode_v3(b))
                .await?;
            let response = krafka::protocol::ApiVersionsResponse::decode_v3(&mut bytes)?;
            check_error(response.error_code, None)?;
            let rows = response.api_keys.iter().map(|api| serde_json::json!({"api_key": api.api_key.to_i16(), "min_version": api.min_version, "max_version": api.max_version})).collect::<Vec<_>>();
            output::write_value(format, "cluster.api-versions", &rows, |rows| {
                output::table(
                    ["API_KEY", "MIN_VERSION", "MAX_VERSION"],
                    rows.iter().map(|r| {
                        [
                            r["api_key"].to_string(),
                            r["min_version"].to_string(),
                            r["max_version"].to_string(),
                        ]
                    }),
                )
            })
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "mirrors config discovery and mutation output contracts"
)]
async fn configs(session: &Session, format: OutputFormat, action: &ConfigAction) -> Result<()> {
    let (entity, all) = match action {
        ConfigAction::Describe { entity, all } => (entity.clone(), *all),
        ConfigAction::Alter { entity, .. } => (entity.clone(), false),
    };
    let resolved = resolve_config_entities(entity)?;
    validate_config_entity_types(&resolved.types)?;
    validate_config_entity_names(
        &resolved.types,
        &resolved.names,
        matches!(action, ConfigAction::Alter { .. }),
        resolved.embedded_defaults,
    )?;
    if quota_entity_types(&resolved.types) {
        return quota_configs(session, format, action, &resolved).await;
    }
    let (kind, name) = single_resource_entity(
        &resolved.types,
        &resolved.names,
        resolved.entity_default,
        matches!(action, ConfigAction::Alter { .. }),
    )?;
    let resource_type = match kind {
        ConfigEntityType::Topic => krafka::protocol::ConfigResourceType::Topic,
        ConfigEntityType::Broker => krafka::protocol::ConfigResourceType::Broker,
        ConfigEntityType::Group => krafka::protocol::ConfigResourceType::Group,
        _ => protocol_config_resource_type(kind).ok_or_else(|| {
            Error::Unsupported(
                "controller quota/SCRAM routing is not implemented; use --bootstrap-server".into(),
            )
        })?,
    };
    let name = name.ok_or_else(|| {
        Error::Usage("controller config requests require an entity name or --entity-default".into())
    })?;
    match action {
        ConfigAction::Describe { .. } => {
            let request = DescribeConfigsRequest {
                resources: vec![DescribeConfigsResource {
                    resource_type,
                    resource_name: name,
                    config_names: None,
                }],
                include_synonyms: all,
                include_documentation: false,
            };
            let (v, mut bytes) = session
                .request(
                    ApiKey::DescribeConfigs,
                    versions::DESCRIBE_CONFIGS_MAX,
                    versions::DESCRIBE_CONFIGS_MIN,
                    |b, v| request.encode_versioned(v, b),
                )
                .await?;
            let response =
                krafka::protocol::DescribeConfigsResponse::decode_versioned(v, &mut bytes)?;
            let mut rows = Vec::new();
            for resource in response.results {
                check_error(resource.error_code.to_i16(), resource.error_message)?;
                rows.extend(
                    resource
                        .configs
                        .into_iter()
                        .filter(|e| all || !matches!(e.config_source, 0 | 4 | 5))
                        .map(|e| ConfigDescriptionRow {
                            entity_type: config_entity_type_name(kind).into(),
                            entity_name: resource.resource_name.clone(),
                            name: e.name,
                            value: e.value,
                            source: e.config_source.to_string(),
                            sensitive: e.is_sensitive,
                        }),
                );
            }
            output::write_value(format, "configs.describe", &rows, |rows| {
                output::table(
                    [
                        "ENTITY_TYPE",
                        "ENTITY_NAME",
                        "NAME",
                        "VALUE",
                        "SOURCE",
                        "SENSITIVE",
                    ],
                    rows.iter().map(|r| {
                        [
                            r.entity_type.clone(),
                            r.entity_name.clone(),
                            r.name.clone(),
                            r.value.clone().unwrap_or_else(|| "null".into()),
                            r.source.clone(),
                            r.sensitive.to_string(),
                        ]
                    }),
                )
            })
        }
        ConfigAction::Alter {
            add,
            add_file,
            delete,
            execute,
            ..
        } => {
            let pairs = if let Some(path) = add_file {
                config::load_properties(path)?.into_iter().collect()
            } else {
                parse_config_additions(add)?
            };
            let delete = normalize_config_deletions(delete.clone());
            validate_config_keys(&pairs)?;
            if pairs.is_empty() && delete.is_empty() {
                return Err(Error::Usage(
                    "provide --add-config, --add-config-file, or --delete-config".into(),
                ));
            }
            if !execute {
                return config_change_preview(format, "configs.alter.preview", &pairs, &delete);
            }
            let request = IncrementalAlterConfigsRequest {
                resources: vec![IncrementalAlterConfigsResource {
                    resource_type,
                    resource_name: name,
                    configs: pairs
                        .iter()
                        .map(|(k, v)| AlterableConfig {
                            name: k.clone(),
                            config_operation: AlterConfigOp::Set,
                            value: Some(v.clone()),
                        })
                        .chain(delete.iter().map(|k| AlterableConfig {
                            name: k.clone(),
                            config_operation: AlterConfigOp::Delete,
                            value: None,
                        }))
                        .collect(),
                }],
                validate_only: false,
            };
            let (v, mut bytes) = session
                .request(
                    ApiKey::IncrementalAlterConfigs,
                    versions::INCREMENTAL_ALTER_CONFIGS_MAX,
                    versions::INCREMENTAL_ALTER_CONFIGS_MIN,
                    |b, v| request.encode_versioned(v, b),
                )
                .await?;
            let response =
                krafka::protocol::IncrementalAlterConfigsResponse::decode_versioned(v, &mut bytes)?;
            let rows = response
                .results
                .into_iter()
                .map(|r| MutationRow {
                    resource: format!("{}:{}", config_entity_type_name(kind), r.resource_name),
                    status: if r.error_code.is_ok() {
                        "ALTERED"
                    } else {
                        "FAILED"
                    }
                    .into(),
                    error: (!r.error_code.is_ok()).then(|| {
                        r.error_message
                            .unwrap_or_else(|| format!("{:?}", r.error_code))
                    }),
                })
                .collect::<Vec<_>>();
            mutations(format, "configs.alter", &rows)
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "matches reassignment subcommands and validates broker-only options"
)]
async fn reassign(
    session: &Session,
    timeout: Duration,
    format: OutputFormat,
    action: &ReassignAction,
) -> Result<()> {
    use krafka::protocol::{
        AlterPartitionReassignmentsRequest, AlterPartitionReassignmentsResponse,
        ListPartitionReassignmentsRequest, ListPartitionReassignmentsResponse,
    };
    if matches!(action, ReassignAction::List) {
        let request = ListPartitionReassignmentsRequest {
            timeout_ms: duration_ms(timeout)?,
            topics: None,
        };
        let (_, mut bytes) = session
            .request(ApiKey::ListPartitionReassignments, 0, 0, |b, _| {
                request.encode_v0(b)
            })
            .await?;
        let response = ListPartitionReassignmentsResponse::decode_v0(&mut bytes)?;
        check_error(response.error_code.to_i16(), response.error_message)?;
        let rows = response
            .topics
            .into_iter()
            .flat_map(|t| {
                t.partitions.into_iter().map(move |p| ReassignmentStatus {
                    topic: t.name.clone(),
                    partition: p.partition_index,
                    replicas: p.replicas,
                    adding_replicas: p.adding_replicas,
                    removing_replicas: p.removing_replicas,
                    complete: false,
                })
            })
            .collect::<Vec<_>>();
        return output::write_value(format, "reassign.list", &rows, |rows| {
            reassignment_table(rows)
        });
    }
    let (path, cancel, execute) = match action {
        ReassignAction::Execute { reassignment_json_file, additional, disallow_replication_factor_change, throttle, replica_alter_log_dirs_throttle, execute } => {
            if *disallow_replication_factor_change || throttle.is_some() || replica_alter_log_dirs_throttle.is_some() { return Err(Error::Unsupported("replication-factor checks and throttle management require explicit --broker-bootstrap-server and optional --broker-command-config".into())); }
            if *execute && !additional {
                let request = ListPartitionReassignmentsRequest::all();
                let (_, mut bytes) = session.request(ApiKey::ListPartitionReassignments, 0, 0, |b,_| request.encode_v0(b)).await?;
                let response = ListPartitionReassignmentsResponse::decode_v0(&mut bytes)?;
                check_error(response.error_code.to_i16(), response.error_message)?;
                if !response.topics.is_empty() { return Err(Error::Usage("reassignment already active; use --additional".into())); }
            }
            (reassignment_json_file, false, *execute)
        }
        ReassignAction::Cancel { reassignment_json_file, preserve_throttles, execute } => {
            if *execute && !preserve_throttles { return Err(Error::Unsupported("controller-only cancellation requires --preserve-throttles; cleanup needs explicit --broker-bootstrap-server".into())); }
            (reassignment_json_file, true, *execute)
        }
        _ => return Err(Error::Unsupported("reassignment generation and verification require explicit --broker-bootstrap-server and optional --broker-command-config; controller topology is never treated as broker topology".into())),
    };
    let plan = read_reassignment(path)?;
    if plan
        .partitions
        .iter()
        .any(|p| p.log_dirs.iter().any(|dir| dir != "any"))
    {
        return Err(Error::Unsupported(
            "replica log-directory moves require explicit --broker-bootstrap-server".into(),
        ));
    }
    let command = if cancel {
        "reassign.cancel"
    } else {
        "reassign.execute"
    };
    if !execute {
        return write_reassignment_mutation_rows(
            format,
            command,
            &plan,
            if cancel {
                "PREVIEW CANCEL"
            } else {
                "PREVIEW EXECUTE"
            },
        );
    }
    let request = AlterPartitionReassignmentsRequest {
        timeout_ms: duration_ms(timeout)?,
        topics: reassignment_topics(&plan, cancel),
    };
    let (_, mut bytes) = session
        .request(ApiKey::AlterPartitionReassignments, 0, 0, |b, _| {
            request.encode_v0(b)
        })
        .await?;
    let response = AlterPartitionReassignmentsResponse::decode_v0(&mut bytes)?;
    check_error(response.error_code.to_i16(), response.error_message)?;
    let rows = response
        .responses
        .into_iter()
        .flat_map(|t| {
            t.partitions.into_iter().map(move |p| MutationRow {
                resource: format!("{}:{}", t.name, p.partition_index),
                status: if p.error_code.is_ok() {
                    if cancel { "CANCELLED" } else { "STARTED" }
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
        .collect::<Vec<_>>();
    mutations(format, command, &rows)
}

fn check_error(code: i16, message: Option<String>) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::Config(message.unwrap_or_else(|| {
            format!("controller returned Kafka error code {code}")
        })))
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "quota read and alteration use separate protocol result types"
)]
async fn quota_configs(
    session: &Session,
    format: OutputFormat,
    action: &ConfigAction,
    resolved: &ResolvedConfigEntities,
) -> Result<()> {
    use krafka::protocol::{
        AlterClientQuotasRequest, AlterClientQuotasResponse, AlterQuotaEntity, AlterQuotaEntry,
        AlterQuotaOp, DescribeClientQuotasRequest, DescribeClientQuotasResponse,
        QuotaFilterComponent,
    };
    let altering = matches!(action, ConfigAction::Alter { .. });
    let entities = quota_entities(
        &resolved.types,
        &resolved.names,
        resolved.entity_default,
        altering,
    )?;
    if !altering && resolved.types == [ConfigEntityType::User] && !resolved.entity_default {
        return describe_scram(session, format, &resolved.names).await;
    }
    match action {
        ConfigAction::Describe { .. } => {
            let request = DescribeClientQuotasRequest {
                components: entities
                    .iter()
                    .map(|(kind, name)| QuotaFilterComponent {
                        entity_type: (*kind).into(),
                        match_type: if resolved.entity_default
                            || (resolved.names.len() == resolved.types.len() && name.is_none())
                        {
                            1
                        } else if name.is_some() {
                            0
                        } else {
                            2
                        },
                        match_value: name.map(str::to_owned),
                    })
                    .collect(),
                strict: true,
            };
            let (v, mut bytes) = session
                .request(ApiKey::DescribeClientQuotas, 1, 0, |b, v| {
                    request.encode_versioned(v, b)
                })
                .await?;
            let response = DescribeClientQuotasResponse::decode_versioned(v, &mut bytes)?;
            check_error(response.error_code.to_i16(), response.error_message)?;
            let rows = response
                .entries
                .unwrap_or_default()
                .into_iter()
                .flat_map(|entry| {
                    let mut entity = entry
                        .entity
                        .iter()
                        .map(|e| {
                            format!(
                                "{}={}",
                                e.entity_type,
                                e.entity_name.as_deref().unwrap_or("<default>")
                            )
                        })
                        .collect::<Vec<_>>();
                    entity.sort();
                    entry.values.into_iter().map(move |v| QuotaConfigRow {
                        entity: entity.join(","),
                        config_type: "quota".into(),
                        name: v.key,
                        value: v.value.to_string(),
                    })
                })
                .collect::<Vec<_>>();
            output::write_value(format, "configs.describe-quota", &rows, |rows| {
                output::table(
                    ["ENTITY", "CONFIG_TYPE", "NAME", "VALUE"],
                    rows.iter().map(|r| {
                        [
                            r.entity.clone(),
                            r.config_type.clone(),
                            r.name.clone(),
                            r.value.clone(),
                        ]
                    }),
                )
            })
        }
        ConfigAction::Alter {
            add,
            add_file,
            delete,
            execute,
            ..
        } => {
            let pairs = if let Some(path) = add_file {
                config::load_properties(path)?.into_iter().collect()
            } else {
                parse_config_additions(add)?
            };
            let delete = normalize_config_deletions(delete.clone());
            validate_config_keys(&pairs)?;
            validate_quota_change_names(&resolved.types, &pairs, &delete)?;
            if only_scram_changes(&pairs, &delete) {
                let user = entities
                    .first()
                    .and_then(|(_, name)| *name)
                    .ok_or_else(|| Error::Usage("SCRAM alteration requires a named user".into()))?;
                return alter_scram(session, format, user, &pairs, &delete, *execute).await;
            }
            if pairs.is_empty() && delete.is_empty() {
                return Err(Error::Usage(
                    "provide --add-config, --add-config-file, or --delete-config".into(),
                ));
            }
            let mut ops = pairs
                .iter()
                .map(|(key, value)| {
                    let value = value
                        .parse::<f64>()
                        .map_err(|_| Error::Usage(format!("invalid quota value for {key}")))?;
                    if !value.is_finite() {
                        return Err(Error::Usage(format!(
                            "quota value for {key} must be finite"
                        )));
                    }
                    Ok(AlterQuotaOp {
                        key: key.clone(),
                        value,
                        remove: false,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            ops.extend(delete.iter().map(|key| AlterQuotaOp {
                key: key.clone(),
                value: 0.0,
                remove: true,
            }));
            if !execute {
                return config_change_preview(format, "configs.alter.preview", &pairs, &delete);
            }
            let request = AlterClientQuotasRequest {
                entries: vec![AlterQuotaEntry {
                    entity: entities
                        .iter()
                        .map(|(kind, name)| AlterQuotaEntity {
                            entity_type: (*kind).into(),
                            entity_name: name.map(str::to_owned),
                        })
                        .collect(),
                    ops,
                }],
                validate_only: false,
            };
            let (v, mut bytes) = session
                .request(ApiKey::AlterClientQuotas, 1, 0, |b, v| {
                    request.encode_versioned(v, b)
                })
                .await?;
            let response = AlterClientQuotasResponse::decode_versioned(v, &mut bytes)?;
            let rows = response
                .entries
                .into_iter()
                .map(|r| MutationRow {
                    resource: r
                        .entity
                        .iter()
                        .map(|e| {
                            format!(
                                "{}={}",
                                e.entity_type,
                                e.entity_name.as_deref().unwrap_or("<default>")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(","),
                    status: if r.error_code.is_ok() {
                        "ALTERED"
                    } else {
                        "FAILED"
                    }
                    .into(),
                    error: (!r.error_code.is_ok()).then(|| {
                        r.error_message
                            .unwrap_or_else(|| format!("{:?}", r.error_code))
                    }),
                })
                .collect::<Vec<_>>();
            mutations(format, "configs.alter-quota", &rows)
        }
    }
}

async fn describe_scram(session: &Session, format: OutputFormat, users: &[String]) -> Result<()> {
    let request = krafka::protocol::DescribeUserScramCredentialsRequest {
        users: if users.is_empty() {
            None
        } else {
            Some(users.to_vec())
        },
    };
    let (_, mut bytes) = session
        .request(ApiKey::DescribeUserScramCredentials, 0, 0, |b, _| {
            request.encode_v0(b)
        })
        .await?;
    let response = krafka::protocol::DescribeUserScramCredentialsResponse::decode_v0(&mut bytes)?;
    check_error(response.error_code.to_i16(), response.error_message)?;
    let mut rows = Vec::new();
    for user in response.results {
        check_error(user.error_code.to_i16(), user.error_message)?;
        rows.extend(
            user.credential_infos
                .into_iter()
                .map(|info| QuotaConfigRow {
                    entity: format!("user={}", user.user),
                    config_type: "scram".into(),
                    name: info.mechanism.mechanism_name().into(),
                    value: info.iterations.to_string(),
                }),
        );
    }
    output::write_value(format, "configs.describe-scram", &rows, |rows| {
        output::table(
            ["ENTITY", "CONFIG_TYPE", "NAME", "VALUE"],
            rows.iter().map(|r| {
                [
                    r.entity.clone(),
                    r.config_type.clone(),
                    r.name.clone(),
                    r.value.clone(),
                ]
            }),
        )
    })
}

async fn alter_scram(
    session: &Session,
    format: OutputFormat,
    user: &str,
    add: &[(String, String)],
    delete: &[String],
    execute: bool,
) -> Result<()> {
    let request = scram_request(user, add, delete)?;
    if !execute {
        // Never put the password-bearing config value into a preview row.
        return write_mutation_rows(
            format,
            "configs.alter-scram",
            &[MutationRow {
                resource: format!("user:{user}"),
                status: "PREVIEW".into(),
                error: None,
            }],
        );
    }
    let (_, mut bytes) = session
        .request(ApiKey::AlterUserScramCredentials, 0, 0, |b, _| {
            request.encode_v0(b)
        })
        .await?;
    let response = krafka::protocol::AlterUserScramCredentialsResponse::decode_v0(&mut bytes)?;
    let rows = response
        .results
        .into_iter()
        .map(|r| MutationRow {
            resource: format!("user:{}", r.user),
            status: if r.error_code.is_ok() {
                "ALTERED"
            } else {
                "FAILED"
            }
            .into(),
            error: (!r.error_code.is_ok()).then(|| {
                r.error_message
                    .unwrap_or_else(|| format!("{:?}", r.error_code))
            }),
        })
        .collect::<Vec<_>>();
    mutations(format, "configs.alter-scram", &rows)
}

#[expect(
    clippy::too_many_lines,
    reason = "validates secret-bearing fields before generating bounded PBKDF2 credential material"
)]
fn scram_request(
    user: &str,
    add: &[(String, String)],
    delete: &[String],
) -> Result<krafka::protocol::AlterUserScramCredentialsRequest> {
    use krafka::{
        auth::ScramMechanism,
        protocol::{
            AlterUserScramCredentialsRequest, ScramCredentialDeletion, ScramCredentialUpsertion,
        },
    };
    use ring::{
        pbkdf2,
        rand::{SecureRandom, SystemRandom},
    };
    if user.is_empty() || (add.is_empty() && delete.is_empty()) {
        return Err(Error::Usage(
            "SCRAM alteration requires a named user and credential changes".into(),
        ));
    }
    let mechanism = |name: &str| -> Result<ScramMechanism> {
        match name.to_ascii_uppercase().as_str() {
            "SCRAM-SHA-256" => Ok(ScramMechanism::Sha256),
            "SCRAM-SHA-512" => Ok(ScramMechanism::Sha512),
            _ => Err(Error::Usage("invalid SCRAM mechanism".into())),
        }
    };
    let mut seen = BTreeSet::new();
    let mut request = AlterUserScramCredentialsRequest {
        deletions: Vec::new(),
        upsertions: Vec::new(),
    };
    for (name, value) in add {
        let mechanism = mechanism(name)?;
        if !seen.insert(mechanism.to_wire_byte()) {
            return Err(Error::Usage("duplicate SCRAM mechanism".into()));
        }
        let body = value
            .strip_prefix('[')
            .and_then(|v| v.strip_suffix(']'))
            .ok_or_else(|| Error::Usage("SCRAM credentials must be enclosed in brackets".into()))?;
        let mut password = None;
        let mut iterations = 4096;
        let mut fields = BTreeSet::new();
        for item in body.split(',') {
            let (key, value) = item
                .split_once('=')
                .ok_or_else(|| Error::Usage("invalid SCRAM credential property".into()))?;
            if !fields.insert(key) {
                return Err(Error::Usage("duplicate SCRAM credential property".into()));
            }
            match key {
                "password" if !value.is_empty() => password = Some(value),
                "iterations" => {
                    iterations = value
                        .parse::<u32>()
                        .map_err(|_| Error::Usage("invalid SCRAM iteration count".into()))?;
                }
                _ => {
                    return Err(Error::Usage(
                        "SCRAM credentials require password and optional iterations".into(),
                    ));
                }
            }
        }
        if !(4096..=1_000_000).contains(&iterations) {
            return Err(Error::Usage(
                "SCRAM iterations must be between 4096 and 1000000".into(),
            ));
        }
        let password = password.ok_or_else(|| Error::Usage("SCRAM password is required".into()))?;
        let mut salt = vec![0; 32];
        SystemRandom::new()
            .fill(&mut salt)
            .map_err(|_| Error::Config("SCRAM salt generation failed".into()))?;
        let mut salted = vec![0; mechanism.hash_length()];
        let algorithm = if mechanism == ScramMechanism::Sha256 {
            pbkdf2::PBKDF2_HMAC_SHA256
        } else {
            pbkdf2::PBKDF2_HMAC_SHA512
        };
        pbkdf2::derive(
            algorithm,
            std::num::NonZeroU32::new(iterations)
                .ok_or_else(|| Error::Usage("invalid SCRAM iterations".into()))?,
            &salt,
            password.as_bytes(),
            &mut salted,
        );
        request.upsertions.push(ScramCredentialUpsertion {
            name: user.into(),
            mechanism,
            iterations: i32::try_from(iterations)
                .map_err(|_| Error::Usage("invalid SCRAM iterations".into()))?,
            salt: salt.into(),
            salted_password: salted.into(),
        });
    }
    for name in delete {
        let mechanism = mechanism(name)?;
        if !seen.insert(mechanism.to_wire_byte()) {
            return Err(Error::Usage("duplicate SCRAM mechanism".into()));
        }
        request.deletions.push(ScramCredentialDeletion {
            name: user.into(),
            mechanism,
        });
    }
    Ok(request)
}

fn mutations(format: OutputFormat, command: &str, rows: &[MutationRow]) -> Result<()> {
    write_mutation_rows(format, command, rows)?;
    let failed = rows.iter().filter(|r| r.error.is_some()).count();
    if failed == 0 {
        Ok(())
    } else {
        Err(Error::Partial {
            failed,
            total: rows.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_scram_without_disclosing_passwords() {
        for body in [
            "[iterations=1,password=secret-marker]",
            "[iterations=1000001,password=secret-marker]",
            "[iterations=no,password=secret-marker]",
            "[password=]",
            "[secret-marker]",
            "[password=secret-marker,extra=secret-marker]",
            "[password=secret-marker,password=secret-marker]",
        ] {
            let error = scram_request("alice", &[("SCRAM-SHA-256".into(), body.into())], &[])
                .expect_err("invalid credential");
            assert!(!error.to_string().contains("secret-marker"));
        }
    }
    #[test]
    fn scram_requests_redact_secrets_and_use_fresh_salts() {
        let args = [(
            "SCRAM-SHA-512".into(),
            "[iterations=4096,password=secret-marker]".into(),
        )];
        let first = scram_request("alice", &args, &[]).expect("valid credential");
        let second = scram_request("alice", &args, &[]).expect("valid credential");
        assert_eq!(first.upsertions[0].salted_password.len(), 64);
        assert_ne!(first.upsertions[0].salt, second.upsertions[0].salt);
        assert!(!format!("{first:?}").contains("secret-marker"));
    }
}
