//! Optional broker data plane for controller-routed reassignment operations.
use crate::{
    cli::ReassignAction,
    config,
    controller::Session,
    error::{Error, Result},
    output::OutputFormat,
};
use krafka::protocol::{
    ApiKey, MetadataRequest, MetadataResponse, VersionedDecode, VersionedEncode,
};
use std::{path::Path, time::Duration};

pub(super) async fn execute(
    controller: &Session,
    broker_bootstrap: &str,
    broker_config: Option<&Path>,
    timeout: Duration,
    format: OutputFormat,
    action: &ReassignAction,
) -> Result<()> {
    // This builder receives only explicit broker input, never controller topology.
    let broker = config::protocol_admin(broker_bootstrap, timeout, broker_config).await?;
    let controller_id = controller.cluster_id().await?;
    let mut cluster = None;
    let mut last = None;
    for address in broker_bootstrap
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let result = async {
            let connection = broker.pool().get_connection(address).await?;
            let request = MetadataRequest::all_topics();
            let version = connection
                .negotiate_api_version(ApiKey::Metadata, 8, 2)
                .await
                .ok_or_else(|| {
                    Error::Unsupported("broker requires Metadata v2+ for cluster identity".into())
                })?;
            let mut bytes = connection
                .send_request(ApiKey::Metadata, version, |b| {
                    request.encode_versioned(version, b)
                })
                .await?;
            drop(connection);
            Ok::<_, Error>(MetadataResponse::decode_versioned(version, &mut bytes)?)
        }
        .await;
        match result {
            Ok(response) => {
                validate_cluster_ids(
                    &controller_id,
                    response.cluster_id.as_deref().unwrap_or_default(),
                )?;
                cluster = Some(response);
                break;
            }
            Err(
                error @ Error::Krafka(
                    krafka::KrafkaError::Auth { .. } | krafka::KrafkaError::Config { .. },
                ),
            ) => return Err(error),
            Err(error) => last = Some(error),
        }
    }
    let cluster = cluster.ok_or_else(|| {
        last.unwrap_or_else(|| Error::Config("no broker bootstrap endpoints".into()))
    })?;
    // Pin subsequent native clients to the validated broker membership rather
    // than reusing an unchecked, potentially mixed-cluster seed list.
    let mut membership = cluster
        .brokers
        .iter()
        .map(|b| {
            (
                b.node_id,
                super::reassignment_transport::broker_address(&b.host, b.port),
            )
        })
        .collect::<Vec<_>>();
    membership.sort();
    let bootstrap = membership
        .iter()
        .map(|(_, address)| address.as_str())
        .collect::<Vec<_>>()
        .join(",");
    controller.set_broker_membership(membership)?;
    drop(broker);
    if bootstrap.is_empty() {
        return Err(Error::Config(
            "validated cluster returned no broker endpoints".into(),
        ));
    }
    let config = config::client_config(&bootstrap, broker_config)?;
    Box::pin(super::reassign(
        &config,
        &bootstrap,
        broker_config,
        timeout,
        format,
        action,
        Some(controller),
    ))
    .await
}

fn validate_cluster_ids(controller: &str, broker: &str) -> Result<()> {
    if controller.is_empty() || broker.is_empty() {
        return Err(Error::Config(
            "both controller and broker must return a nonempty cluster ID before reassignment"
                .into(),
        ));
    }
    if controller != broker {
        return Err(Error::Usage(format!(
            "controller and broker belong to different Kafka clusters ({controller} vs {broker}); refusing all reassignment mutations"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cluster_identity_must_match_before_any_broker_or_controller_mutation() {
        assert!(validate_cluster_ids("a", "a").is_ok());
        assert!(validate_cluster_ids("a", "b").is_err());
        assert!(validate_cluster_ids("", "a").is_err());
        assert!(validate_cluster_ids("a", "").is_err());
    }
}
