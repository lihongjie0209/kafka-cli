//! Native counterparts of Kafka's finite built-in console formatter classes.
use std::io;

use serde_json::{Value, json};

use crate::{
    dump_log::offline_decoder,
    error::{Error, Result},
};

#[path = "console_formatter_legacy.rs"]
mod legacy;
#[path = "console_formatter_mirror.rs"]
mod mirror;
#[path = "console_formatter_remote.rs"]
mod remote;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formatter {
    Default,
    Logging,
    NoOp,
    Offsets,
    GroupMetadata,
    Transaction,
    ShareGroup,
    ShareState,
    LegacyDefault,
    LegacyLogging,
    LegacyOffsets,
    LegacyGroup,
    LegacyTransaction,
    Checkpoint,
    Heartbeat,
    OffsetSync,
    RemoteMetadata,
}

impl Formatter {
    pub fn parse(class: &str) -> Result<Self> {
        match class {
            "org.apache.kafka.server.log.remote.metadata.storage.serialization.RemoteLogMetadataSerde$RemoteLogMetadataFormatter" => {
                Ok(Self::RemoteMetadata)
            }
            "org.apache.kafka.connect.mirror.formatters.CheckpointFormatter" => {
                Ok(Self::Checkpoint)
            }
            "org.apache.kafka.connect.mirror.formatters.HeartbeatFormatter" => Ok(Self::Heartbeat),
            "org.apache.kafka.connect.mirror.formatters.OffsetSyncFormatter" => {
                Ok(Self::OffsetSync)
            }
            "kafka.tools.DefaultMessageFormatter" => Ok(Self::LegacyDefault),
            "kafka.tools.LoggingMessageFormatter" => Ok(Self::LegacyLogging),
            "kafka.tools.NoOpMessageFormatter"
            | "org.apache.kafka.tools.consumer.NoOpMessageFormatter" => Ok(Self::NoOp),
            "kafka.coordinator.group.GroupMetadataManager$OffsetsMessageFormatter" => {
                Ok(Self::LegacyOffsets)
            }
            "kafka.coordinator.group.GroupMetadataManager$GroupMetadataMessageFormatter" => {
                Ok(Self::LegacyGroup)
            }
            "kafka.coordinator.transaction.TransactionLog$TransactionLogMessageFormatter" => {
                Ok(Self::LegacyTransaction)
            }
            "org.apache.kafka.tools.consumer.DefaultMessageFormatter" => Ok(Self::Default),
            "org.apache.kafka.tools.consumer.LoggingMessageFormatter" => Ok(Self::Logging),
            "org.apache.kafka.tools.consumer.OffsetsMessageFormatter" => Ok(Self::Offsets),
            "org.apache.kafka.tools.consumer.GroupMetadataMessageFormatter" => {
                Ok(Self::GroupMetadata)
            }
            "org.apache.kafka.tools.consumer.TransactionLogMessageFormatter" => {
                Ok(Self::Transaction)
            }
            "org.apache.kafka.tools.consumer.ShareGroupMessageFormatter" => Ok(Self::ShareGroup),
            "org.apache.kafka.tools.consumer.group.share.ShareGroupStateMessageFormatter" => {
                Ok(Self::ShareState)
            }
            _ => Err(Error::Unsupported(format!(
                "Java formatter class {class} cannot be loaded by the native client"
            ))),
        }
    }

    pub const fn uses_default(self) -> bool {
        matches!(
            self,
            Self::Default | Self::Logging | Self::LegacyDefault | Self::LegacyLogging
        )
    }

    pub const fn is_legacy_default(self) -> bool {
        matches!(self, Self::LegacyDefault | Self::LegacyLogging)
    }

    pub const fn is_logging(self) -> bool {
        matches!(self, Self::Logging | Self::LegacyLogging)
    }

    const fn group(self) -> Option<&'static str> {
        match self {
            Self::Offsets | Self::GroupMetadata | Self::ShareGroup => Some("offsets"),
            Self::Transaction => Some("transaction"),
            Self::ShareState => Some("share"),
            _ => None,
        }
    }

    /// Returns the specialized formatter bytes, or no bytes for filtered records.
    /// Default/Logging output is provided by the caller's configured field writer.
    #[cfg(test)]
    pub fn record(
        self,
        key: Option<&[u8]>,
        value: Option<&[u8]>,
        offset: i64,
    ) -> Result<Option<Vec<u8>>> {
        self.record_at(key, value, offset, 0)
    }

    pub fn record_at(
        self,
        key: Option<&[u8]>,
        value: Option<&[u8]>,
        offset: i64,
        partition: i32,
    ) -> Result<Option<Vec<u8>>> {
        if self == Self::RemoteMetadata {
            return remote::record(value, partition, offset).map(Some);
        }
        if matches!(self, Self::Checkpoint | Self::Heartbeat | Self::OffsetSync) {
            return mirror::record(self, key, value, offset).map(Some);
        }
        if matches!(
            self,
            Self::LegacyOffsets | Self::LegacyGroup | Self::LegacyTransaction
        ) {
            return legacy::record(self, key, value, offset);
        }
        let Some(group) = self.group() else {
            return Ok(None);
        };
        let Some(key) = key else { return Ok(None) };
        let kind = key
            .get(..2)
            .and_then(|bytes| <[u8; 2]>::try_from(bytes).ok())
            .map(i16::from_be_bytes)
            .ok_or_else(|| record_error(offset, "truncated record type"))?;
        if !offline_decoder::known_coordinator_type(group, kind)? {
            return Ok(None);
        }
        // The official serde decodes a known record before applying the
        // formatter's allowlist; malformed filtered records are still errors.
        let decoded = offline_decoder::decode_console(group, Some(key), value)
            .map_err(|error| record_error(offset, &error.to_string()))?;
        let allowed = match self {
            Self::Offsets => matches!(kind, 0 | 1),
            Self::GroupMetadata => kind == 2,
            Self::ShareGroup => (10..=15).contains(&kind),
            Self::Transaction | Self::ShareState => true,
            _ => false,
        };
        if !allowed {
            return Ok(None);
        }
        let mut value = decoded["value"].clone();
        if self == Self::Transaction
            && !value.is_null()
            && let Some(status) = value["data"]["transactionStatus"].as_i64()
        {
            value["data"]["transactionStatus"] = Value::String(transaction_status(status));
        }
        let output = json!({
            "key": {"type": kind, "data": decoded["key"]["data"]},
            "value": if value.is_null() { Value::Null } else {
                json!({"version": value["version"], "data": value["data"]})
            },
        });
        // CoordinatorRecordMessageFormatter deliberately has no line separator.
        Ok(Some(serde_json::to_vec(&output)?))
    }
}

fn record_error(offset: i64, message: &str) -> Error {
    Error::Io(io::Error::new(
        io::ErrorKind::InvalidData,
        format!("Could not read record at offset {offset} due to: {message}"),
    ))
}

fn transaction_status(status: i64) -> String {
    match status {
        0 => "Empty",
        1 => "Ongoing",
        2 => "PrepareCommit",
        3 => "PrepareAbort",
        4 => "CompleteCommit",
        5 => "CompleteAbort",
        6 => "Dead",
        7 => "PrepareEpochFence",
        _ => return status.to_string(),
    }
    .to_owned()
}

pub fn logging_line(
    timestamp: Option<(&str, i64)>,
    key: Option<&[u8]>,
    value: Option<&[u8]>,
    legacy: bool,
) -> String {
    let mut line = timestamp.map_or_else(String::new, |(kind, time)| format!("{kind}:{time}, "));
    match key {
        None => line.push_str(if legacy { "key:null, " } else { "key:null " }),
        Some(key) => {
            line.push_str("key:");
            line.push_str(&crate::console_deserializer::java_utf8(key));
            line.push_str(", ");
        }
    }
    line.push_str("value:");
    line.push_str(&value.map_or_else(|| "null".into(), crate::console_deserializer::java_utf8));
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    #[test]
    fn official_coordinator_formatter_corpus_matches_filtering_tombstones_and_errors() {
        let path = std::env::var_os("CONSOLE_FORMATTER_CORPUS").map_or_else(
            || {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/console_formatter_official_corpus.json")
            },
            std::path::PathBuf::from,
        );
        let corpus: Value =
            serde_json::from_slice(&std::fs::read(path).expect("formatter corpus")).unwrap();
        let mut failures = Vec::new();
        for case in corpus["cases"].as_array().unwrap() {
            let formatter = Formatter::parse(case["formatter"].as_str().unwrap()).unwrap();
            let decode = |name: &str| {
                case[name]
                    .as_str()
                    .map(|value| STANDARD.decode(value).unwrap())
            };
            let key = decode("key");
            let value = decode("value");
            let actual = formatter.record(key.as_deref(), value.as_deref(), 7);
            let expected = decode("stdout").unwrap();
            let label = format!("{} {}", case["name"], case["formatter"]);
            if case["error"] == true {
                if actual.is_ok() {
                    failures.push(format!("{label}: accepted {actual:?}"));
                }
                assert!(
                    expected.is_empty(),
                    "official formatter must not print a partial record"
                );
            } else {
                match actual {
                    Err(error) => failures.push(format!("{label}: {error}")),
                    Ok(None) if !expected.is_empty() => {
                        failures.push(format!("{label}: unexpectedly filtered"));
                    }
                    Ok(Some(bytes)) if expected.is_empty() => {
                        failures.push(format!("{label}: unexpected output {bytes:?}"));
                    }
                    Ok(Some(bytes)) => {
                        let actual: Value = serde_json::from_slice(&bytes).unwrap();
                        let expected: Value = serde_json::from_slice(&expected).unwrap();
                        if actual != expected {
                            failures.push(format!("{label}: {actual} != {expected}"));
                        }
                    }
                    Ok(None) => {}
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} differences:\n{}",
            failures.len(),
            failures
                .iter()
                .take(15)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn no_op_and_logging_preserve_null_and_timestamp_contracts() {
        assert_eq!(
            Formatter::NoOp.record(Some(&[0]), Some(&[0]), 7).unwrap(),
            None
        );
        assert_eq!(logging_line(None, None, None, false), "key:null value:null");
        assert_eq!(logging_line(None, None, None, true), "key:null, value:null");
        assert_eq!(
            logging_line(
                Some(("CreateTime", 42)),
                Some(b"key"),
                Some(b"value"),
                false
            ),
            "CreateTime:42, key:key, value:value"
        );
        assert!(Formatter::parse("custom.OffsetsMessageFormatter").is_err());
    }

    #[test]
    fn legacy_coordinator_formatter_text_matches_official_kafka_36() {
        let path = std::env::var_os("CONSOLE_LEGACY_FORMATTER_CORPUS").map_or_else(
            || {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/console_formatter_legacy_official_corpus.json")
            },
            std::path::PathBuf::from,
        );
        assert_text_corpus(path);
    }

    #[test]
    fn mirror_maker_formatters_match_actual_official_records() {
        assert_text_corpus(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/console_formatter_mirror_official_corpus.json"),
        );
    }

    #[test]
    fn remote_metadata_formatter_matches_real_domain_serde_and_prefix_failures() {
        let path = std::env::var_os("CONSOLE_REMOTE_FORMATTER_CORPUS").map_or_else(
            || {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/console_formatter_remote_official_corpus.json")
            },
            std::path::PathBuf::from,
        );
        assert_text_corpus(path);
    }

    fn assert_text_corpus(path: std::path::PathBuf) {
        let corpus: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let mut differences = Vec::new();
        for case in corpus["cases"].as_array().unwrap() {
            let formatter = Formatter::parse(case["formatter"].as_str().unwrap()).unwrap();
            let decode = |name: &str| {
                case[name]
                    .as_str()
                    .map(|value| STANDARD.decode(value).unwrap())
            };
            let key = decode("key");
            let value = decode("value");
            let actual = formatter.record(key.as_deref(), value.as_deref(), 7);
            if case["error"] == true {
                if actual.is_ok() {
                    differences.push(format!("{} expected failure, got {actual:?}", case["name"]));
                }
            } else {
                match actual {
                    Err(error) => differences.push(format!("{}: {error}", case["name"])),
                    Ok(bytes) => {
                        let actual = bytes.unwrap_or_default();
                        let expected = decode("stdout").unwrap();
                        if actual != expected {
                            differences.push(format!(
                                "{} {}:\n{:?}\n!=\n{:?}",
                                case["formatter"],
                                case["name"],
                                String::from_utf8_lossy(&actual),
                                String::from_utf8_lossy(&expected)
                            ));
                        }
                    }
                }
            }
        }
        assert!(
            differences.is_empty(),
            "{} differences:\n{}",
            differences.len(),
            differences
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}
