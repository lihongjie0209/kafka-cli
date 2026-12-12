//! Actual librdkafka snapshots, deliberately separate from Java sensor names.
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use rdkafka::{client::ClientContext, consumer::ConsumerContext, statistics::Statistics};

#[derive(Clone, Debug, Default)]
pub struct NativePerfMetrics(Arc<Mutex<Option<Statistics>>>);

impl NativePerfMetrics {
    pub(crate) fn record(&self, statistics: Statistics) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(statistics);
    }

    pub(crate) fn print(&self, client_id: &str) {
        let snapshot = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(stats) = snapshot.as_ref() else {
            // Short tests can finish before the first asynchronous stats event.
            // Absence is not a zero-valued measurement.
            eprintln!(
                "Native librdkafka statistics unavailable: no snapshot received before test end"
            );
            return;
        };
        for (name, value) in [
            ("snapshot-time-seconds", stats.time),
            ("snapshot-age-microseconds", stats.age),
            ("requests-sent-total", stats.tx),
            ("responses-received-total", stats.rx),
            ("wire-bytes-sent-total", stats.tx_bytes),
            ("wire-bytes-received-total", stats.rx_bytes),
            ("messages-produced-total", stats.txmsgs),
            ("message-bytes-produced-total", stats.txmsg_bytes),
            ("messages-consumed-total", stats.rxmsgs),
            ("message-bytes-consumed-total", stats.rxmsg_bytes),
            ("callback-queue-length", stats.replyq),
        ] {
            println!("native-librdkafka.{name}:client-id={client_id}: {value}");
        }
        // These gauges are unsigned in librdkafka; retain their full range.
        println!(
            "native-librdkafka.producer-queue-messages:client-id={client_id}: {}",
            stats.msg_cnt
        );
        println!(
            "native-librdkafka.producer-queue-bytes:client-id={client_id}: {}",
            stats.msg_size
        );
        // Keep native names and units: broker RTT, queue, rebalance, partition
        // lag and histogram fields are not equivalent to Java sensor names.
        match serde_json::to_value(stats) {
            Ok(value) => {
                for (path, number) in numeric_snapshot(&value) {
                    println!("native-librdkafka.raw{path}:client-id={client_id}: {number}");
                }
            }
            Err(error) => eprintln!("Native librdkafka raw statistics unavailable: {error}"),
        }
        drop(snapshot);
    }
}

impl ClientContext for NativePerfMetrics {
    fn stats(&self, statistics: Statistics) {
        self.record(statistics);
    }
}
impl ConsumerContext for NativePerfMetrics {}

fn numeric_snapshot(value: &serde_json::Value) -> BTreeMap<String, serde_json::Number> {
    fn visit(
        value: &serde_json::Value,
        path: &str,
        rows: &mut BTreeMap<String, serde_json::Number>,
    ) {
        match value {
            serde_json::Value::Number(number) => {
                rows.insert(path.to_owned(), number.clone());
            }
            serde_json::Value::Object(entries) => {
                for (key, child) in entries {
                    // RFC6901 escaping retains broker/topic keys unambiguously.
                    let key = key.replace('~', "~0").replace('/', "~1");
                    visit(child, &format!("{path}/{key}"), rows);
                }
            }
            serde_json::Value::Array(entries) => {
                for (index, child) in entries.iter().enumerate() {
                    visit(child, &format!("{path}/{index}"), rows);
                }
            }
            _ => {}
        }
    }
    let mut rows = BTreeMap::new();
    visit(value, "", &mut rows);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_snapshot_should_preserve_unsigned_range_and_escape_paths() {
        let value = serde_json::json!({"brokers": {"a/b~c": {"bytes": u64::MAX}}, "missing": null, "state": "UP"});
        let rows = numeric_snapshot(&value);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows["/brokers/a~1b~0c/bytes"].as_u64(), Some(u64::MAX));
    }

    #[test]
    fn raw_snapshot_should_include_nested_histogram_values_in_stable_order() {
        let value = serde_json::json!({"z": [5, {"p99": 2.5}], "a": -1});
        let rows = numeric_snapshot(&value);
        assert_eq!(
            rows.keys().map(String::as_str).collect::<Vec<_>>(),
            ["/a", "/z/0", "/z/1/p99"]
        );
    }
}
