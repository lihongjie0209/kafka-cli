//! Known Scala-era formatter text, not arbitrary JVM toString execution.
use serde_json::Value;

use super::{Formatter, record_error, transaction_status};
use crate::{dump_log::offline_decoder, error::Result};

fn string(value: &Value) -> &str {
    value.as_str().unwrap_or("null")
}
fn integer(value: &Value) -> i64 {
    value.as_i64().unwrap_or(-1)
}
fn optional(value: &Value) -> String {
    if value.is_null() {
        "None".into()
    } else {
        format!("Some({})", string(value))
    }
}

pub fn record(
    formatter: Formatter,
    key: Option<&[u8]>,
    value: Option<&[u8]>,
    offset: i64,
) -> Result<Option<Vec<u8>>> {
    let Some(key) = key else { return Ok(None) };
    let kind = key
        .get(..2)
        .and_then(|bytes| <[u8; 2]>::try_from(bytes).ok())
        .map(i16::from_be_bytes)
        .ok_or_else(|| record_error(offset, "truncated record type"))?;
    let allowed = match formatter {
        Formatter::LegacyOffsets => matches!(kind, 0 | 1),
        Formatter::LegacyGroup => kind == 2,
        Formatter::LegacyTransaction => kind == 0,
        _ => false,
    };
    // Scala-era formatters filter keys before deserializing the value.
    if !allowed {
        return Ok((formatter == Formatter::LegacyTransaction)
            .then(|| format!("unknown::version={kind}\n").into_bytes()));
    }
    let group = if formatter == Formatter::LegacyTransaction {
        "transaction"
    } else {
        "offsets"
    };
    let mut revised;
    let decode_key = if formatter == Formatter::LegacyOffsets && kind == 0 {
        // The old readOffsetMessageValue did not restrict the value version
        // based on the legacy key variant.
        revised = key.to_vec();
        revised[..2].copy_from_slice(&1_i16.to_be_bytes());
        &revised
    } else {
        key
    };
    let decoded = offline_decoder::decode_console(group, Some(decode_key), value)
        .map_err(|error| record_error(offset, &error.to_string()))?;
    let key = &decoded["key"]["data"];
    let value = &decoded["value"];
    let rendered = match formatter {
        Formatter::LegacyOffsets => {
            let text = if value.is_null() {
                "NULL".into()
            } else {
                offsets(&value["data"], integer(&value["version"]))
            };
            format!(
                "[{},{},{}]::{text}\n",
                string(&key["group"]),
                string(&key["topic"]),
                integer(&key["partition"])
            )
        }
        Formatter::LegacyGroup => {
            let name = string(&key["group"]);
            let text = if value.is_null() {
                "NULL".into()
            } else {
                group_metadata(name, &value["data"], integer(&value["version"]))
            };
            format!("{name}::{text}\n")
        }
        Formatter::LegacyTransaction => {
            let name = string(&key["transactionalId"]);
            let text = if value.is_null() {
                "NULL".into()
            } else {
                transaction(name, &value["data"], offset)?
            };
            format!("{name}::{text}\n")
        }
        _ => return Ok(None),
    };
    Ok(Some(rendered.into_bytes()))
}

fn offsets(data: &Value, version: i64) -> String {
    let leader = integer(&data["leaderEpoch"]);
    let leader = if leader < 0 {
        "Optional.empty".into()
    } else {
        format!("Optional[{leader}]")
    };
    let expire = if version == 1 {
        format!("Some({})", integer(&data["expireTimestamp"]))
    } else {
        "None".into()
    };
    format!(
        "OffsetAndMetadata(offset={}, leaderEpoch={leader}, metadata={}, commitTimestamp={}, expireTimestamp={expire})",
        integer(&data["offset"]),
        string(&data["metadata"]),
        integer(&data["commitTimestamp"])
    )
}

fn group_metadata(name: &str, data: &Value, version: i64) -> String {
    let members = data["members"].as_array().map_or(&[][..], Vec::as_slice);
    let mut formatted=members.iter().map(|member| {
        let rebalance=if version==0 {integer(&member["sessionTimeout"])}else{integer(&member["rebalanceTimeout"])};
        let id=string(&member["memberId"]);
        (id,format!("{id} -> MemberMetadata(memberId={id}, groupInstanceId={}, clientId={}, clientHost={}, sessionTimeoutMs={}, rebalanceTimeoutMs={rebalance}, supportedProtocols=List({}))",
            optional(&member["groupInstanceId"]),string(&member["clientId"]),string(&member["clientHost"]),integer(&member["sessionTimeout"]),string(&data["protocol"])))
    }).collect::<Vec<_>>();
    formatted.sort_by_key(|(id, _)| *id);
    let members_text = formatted
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "GroupMetadata(groupId={name}, generation={}, protocolType={}, currentState={}, members=HashMap({members_text}))",
        integer(&data["generation"]),
        optional(&data["protocolType"]),
        if members.is_empty() {
            "Empty"
        } else {
            "Stable"
        }
    )
}

fn transaction(name: &str, data: &Value, offset: i64) -> Result<String> {
    let status = integer(&data["transactionStatus"]);
    if !(0..=7).contains(&status) {
        return Err(record_error(offset, "unknown transaction status"));
    }
    let mut partitions = Vec::new();
    for topic in data["transactionPartitions"]
        .as_array()
        .into_iter()
        .flatten()
    {
        for partition in topic["partitionIds"].as_array().into_iter().flatten() {
            partitions.push(format!(
                "{}-{}",
                string(&topic["topic"]),
                integer(partition)
            ));
        }
    }
    partitions.sort();
    partitions.dedup();
    Ok(format!(
        "TransactionMetadata(transactionalId={name}, producerId={}, producerEpoch={}, txnTimeoutMs={}, state={}, pendingState=None, topicPartitions=HashSet({}), txnStartTimestamp={}, txnLastUpdateTimestamp={})",
        integer(&data["producerId"]),
        integer(&data["producerEpoch"]),
        integer(&data["transactionTimeoutMs"]),
        transaction_status(status),
        partitions.join(", "),
        integer(&data["transactionStartTimestampMs"]),
        integer(&data["transactionLastUpdateTimestampMs"])
    ))
}
