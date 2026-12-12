//! Actual librdkafka snapshots, deliberately separate from Java sensor names.
use std::sync::{Arc, Mutex};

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
        drop(snapshot);
    }
}

impl ClientContext for NativePerfMetrics {
    fn stats(&self, statistics: Statistics) {
        self.record(statistics);
    }
}
impl ConsumerContext for NativePerfMetrics {}
