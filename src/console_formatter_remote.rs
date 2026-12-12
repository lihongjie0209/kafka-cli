//! Standard remote metadata formatter domain validation and deterministic text.
use super::record_error;
use crate::{dump_log::offline_decoder, error::Result};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::collections::BTreeMap;

fn number(data: &Value, name: &str, offset: i64) -> Result<i64> {
    data[name]
        .as_i64()
        .ok_or_else(|| record_error(offset, format!("missing remote metadata {name}").as_str()))
}
fn text<'a>(data: &'a Value, name: &str, offset: i64) -> Result<&'a str> {
    data[name]
        .as_str()
        .ok_or_else(|| record_error(offset, format!("missing remote metadata {name}").as_str()))
}
fn topic_partition(data: &Value, offset: i64) -> Result<String> {
    Ok(format!(
        "{}:{}-{}",
        text(data, "id", offset)?,
        text(data, "name", offset)?,
        number(data, "partition", offset)?
    ))
}
fn segment_id(data: &Value, offset: i64) -> Result<String> {
    Ok(format!(
        "RemoteLogSegmentId{{topicIdPartition={}, id={}}}",
        topic_partition(&data["topicIdPartition"], offset)?,
        text(data, "id", offset)?
    ))
}
fn custom(data: &Value, offset: i64) -> Result<String> {
    if data["customMetadata"].is_null() {
        return Ok("Optional.empty".into());
    }
    let bytes = STANDARD
        .decode(text(data, "customMetadata", offset)?)
        .map_err(|_| record_error(offset, "invalid remote custom metadata bytes"))?;
    Ok(format!("Optional[CustomMetadata{{{} bytes}}]", bytes.len()))
}
fn segment_state(data: &Value, offset: i64) -> Result<&'static str> {
    match number(data, "remoteLogSegmentState", offset)? {
        0 => Ok("COPY_SEGMENT_STARTED"),
        1 => Ok("COPY_SEGMENT_FINISHED"),
        2 => Ok("DELETE_SEGMENT_STARTED"),
        3 => Ok("DELETE_SEGMENT_FINISHED"),
        _ => Err(record_error(offset, "unknown remote segment state")),
    }
}
fn epochs(data: &Value, offset: i64) -> Result<String> {
    let values = data["segmentLeaderEpochs"]
        .as_array()
        .ok_or_else(|| record_error(offset, "missing remote leader epochs"))?;
    let mut map = BTreeMap::new();
    for value in values {
        map.insert(
            number(value, "leaderEpoch", offset)?,
            number(value, "offset", offset)?,
        );
    }
    if map.is_empty() {
        return Err(record_error(offset, "remote leader epochs cannot be empty"));
    }
    Ok(map
        .into_iter()
        .map(|(epoch, start)| format!("{epoch}={start}"))
        .collect::<Vec<_>>()
        .join(", "))
}

pub fn record(value: Option<&[u8]>, partition: i32, offset: i64) -> Result<Vec<u8>> {
    let value = value.ok_or_else(|| record_error(offset, "remote metadata requires a value"))?;
    let decoded = offline_decoder::decode_console("remote", None, Some(value))
        .map_err(|error| record_error(offset, &error.to_string()))?;
    let data = &decoded["data"];
    let rendered = match decoded["type"].as_str() {
        Some("RemoteLogSegmentMetadataRecord") => {
            let state = segment_state(data, offset)?;
            let epochs = epochs(data, offset)?;
            let start = number(data, "startOffset", offset)?;
            let end = number(data, "endOffset", offset)?;
            if start < 0 || end < start {
                return Err(record_error(offset, "invalid remote segment offsets"));
            }
            format!(
                "RemoteLogSegmentMetadata{{remoteLogSegmentId={}, startOffset={start}, endOffset={end}, brokerId={}, maxTimestampMs={}, eventTimestampMs={}, segmentLeaderEpochs={{{epochs}}}, segmentSizeInBytes={}, customMetadata={}, state={state}, txnIdxEmpty={}}}",
                segment_id(&data["remoteLogSegmentId"], offset)?,
                number(data, "brokerId", offset)?,
                number(data, "maxTimestampMs", offset)?,
                number(data, "eventTimestampMs", offset)?,
                number(data, "segmentSizeInBytes", offset)?,
                custom(data, offset)?,
                data["txnIndexEmpty"].as_bool().unwrap_or(false)
            )
        }
        Some("RemoteLogSegmentMetadataSnapshotRecord") => {
            let state = segment_state(data, offset)?;
            let epochs = epochs(data, offset)?;
            format!(
                "RemoteLogSegmentMetadataSnapshot{{segmentId={}, startOffset={}, endOffset={}, maxTimestampMs={}, segmentLeaderEpochs={{{epochs}}}, segmentSizeInBytes={}, customMetadata={}, state={state}, txnIdxEmpty={}}}",
                text(data, "segmentId", offset)?,
                number(data, "startOffset", offset)?,
                number(data, "endOffset", offset)?,
                number(data, "maxTimestampMs", offset)?,
                number(data, "segmentSizeInBytes", offset)?,
                custom(data, offset)?,
                data["txnIndexEmpty"].as_bool().unwrap_or(false)
            )
        }
        Some("RemoteLogSegmentMetadataUpdateRecord") => format!(
            "RemoteLogSegmentMetadataUpdate{{remoteLogSegmentId={}, customMetadata={}, state={}, eventTimestampMs={}, brokerId={}}}",
            segment_id(&data["remoteLogSegmentId"], offset)?,
            custom(data, offset)?,
            segment_state(data, offset)?,
            number(data, "eventTimestampMs", offset)?,
            number(data, "brokerId", offset)?
        ),
        Some("RemotePartitionDeleteMetadataRecord") => {
            let state = match number(data, "remotePartitionDeleteState", offset)? {
                0 => "DELETE_PARTITION_MARKED",
                1 => "DELETE_PARTITION_STARTED",
                2 => "DELETE_PARTITION_FINISHED",
                _ => {
                    return Err(record_error(
                        offset,
                        "unknown remote partition delete state",
                    ));
                }
            };
            format!(
                "RemotePartitionDeleteMetadata{{topicPartition={}, state={state}, eventTimestampMs={}, brokerId={}}}",
                topic_partition(&data["topicIdPartition"], offset)?,
                number(data, "eventTimestampMs", offset)?,
                number(data, "brokerId", offset)?
            )
        }
        _ => return Err(record_error(offset, "unknown remote metadata record type")),
    };
    Ok(format!("partition: {partition}, offset: {offset}, value: {rendered}\n").into_bytes())
}
