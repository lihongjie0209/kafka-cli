//! Bounded Share acknowledgement callbacks, driven by the consumer event loop.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::Duration,
};

use futures::{FutureExt, StreamExt, future::BoxFuture, stream::FuturesUnordered};
#[cfg(test)]
use krafka::share_consumer::ShareCommitHandle;
use krafka::share_consumer::{ShareCommitOutcome, ShareCommitResultsHandle};
use serde_json::{Value, json};

use crate::error::{Error, Result};

pub type SharePartitions = BTreeMap<(String, i32), BTreeSet<i64>>;
pub type ShareAckTypes = BTreeMap<(String, i32, i64), String>;
const MAX_PENDING: usize = 8;

pub struct ShareAckBatch {
    pub partitions: SharePartitions,
    pub ack_types: Option<ShareAckTypes>,
}

impl ShareAckBatch {
    fn count(&self) -> usize {
        self.partitions.values().map(BTreeSet::len).sum()
    }
}

pub struct ShareCompletion {
    pub fields: Value,
    pub result: Result<()>,
}

enum CommitResult {
    #[cfg(test)]
    Whole(krafka::Result<()>),
    Detailed(krafka::Result<ShareCommitOutcome>),
}
type Pending = BoxFuture<'static, (ShareAckBatch, CommitResult)>;

#[derive(Default)]
pub struct ShareCompletions {
    pending: FuturesUnordered<Pending>,
    ready: VecDeque<ShareCompletion>,
    pending_records: usize,
    // Merge adjacent successful offsets into ranges instead of retaining every record.
    confirmed: BTreeMap<(String, i32), BTreeMap<i64, i64>>,
    acknowledged: i64,
}

impl ShareCompletions {
    pub const fn acknowledged(&self) -> i64 {
        self.acknowledged
    }
    pub const fn pending_records(&self) -> usize {
        self.pending_records
    }
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.ready.is_empty()
    }
    pub fn is_full(&self) -> bool {
        self.pending.len() >= MAX_PENDING
    }

    #[cfg(test)]
    pub fn push(
        &mut self,
        handle: ShareCommitHandle,
        batch: ShareAckBatch,
        timeout: Duration,
    ) -> Result<()> {
        let abort = match &handle {
            ShareCommitHandle::Task(task) => Some(task.abort_handle()),
            _ => None,
        };
        self.push_mapped(handle, abort, batch, timeout, CommitResult::Whole)
    }

    pub fn push_detailed(
        &mut self,
        handle: ShareCommitResultsHandle,
        batch: ShareAckBatch,
        timeout: Duration,
    ) -> Result<()> {
        let abort = handle.abort_handle();
        self.push_mapped(handle, abort, batch, timeout, CommitResult::Detailed)
    }

    fn push_mapped<
        T: Send + 'static,
        Handle: std::future::Future<Output = krafka::Result<T>> + Send + Unpin + 'static,
    >(
        &mut self,
        mut handle: Handle,
        abort: Option<tokio::task::AbortHandle>,
        batch: ShareAckBatch,
        timeout: Duration,
        map: fn(krafka::Result<T>) -> CommitResult,
    ) -> Result<()> {
        if self.is_full() {
            if let Some(task) = &abort {
                task.abort();
            }
            return Err(Error::Config(
                "Share acknowledgement callback queue is full".into(),
            ));
        }
        self.pending_records += batch.count();
        let deadline = tokio::time::Instant::now() + timeout;
        self.pending.push(
            async move {
                // commit_async spawns immediately; dropping its handle would detach it.
                // Keep it until completion, or explicitly abort and join it on timeout.
                let result =
                    if let Ok(result) = tokio::time::timeout_at(deadline, &mut handle).await {
                        result
                    } else {
                        if let Some(task) = &abort {
                            task.abort();
                        }
                        let _ = handle.await;
                        Err(krafka::KrafkaError::timeout(
                            "Share acknowledgement completion timed out",
                        ))
                    };
                (batch, map(result))
            }
            .boxed(),
        );
        Ok(())
    }

    pub async fn next(&mut self) -> Option<ShareCompletion> {
        if let Some(completion) = self.ready.pop_front() {
            return Some(completion);
        }
        let (batch, result) = self.pending.next().await?;
        self.pending_records -= batch.count();
        match result {
            #[cfg(test)]
            CommitResult::Whole(result) => Some(self.complete(batch, result)),
            CommitResult::Detailed(result) => {
                let callbacks = self.complete_detailed(batch, result);
                self.ready.extend(callbacks);
                self.ready.pop_front()
            }
        }
    }

    pub fn complete_detailed(
        &mut self,
        batch: ShareAckBatch,
        result: krafka::Result<ShareCommitOutcome>,
    ) -> Vec<ShareCompletion> {
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => return vec![self.complete(batch, Err(error))],
        };
        let mut accepted = SharePartitions::new();
        let mut failures = BTreeMap::<String, (SharePartitions, krafka::KrafkaError)>::new();
        for ((topic, partition), offsets) in &batch.partitions {
            for offset in offsets {
                let item = outcome.acknowledgements.iter().find(|item| {
                    item.topic == *topic
                        && item.partition == *partition
                        && item.first_offset <= *offset
                        && *offset <= item.last_offset
                });
                let error = item.map_or_else(
                    || {
                        Some(outcome.error.clone().unwrap_or_else(|| {
                            krafka::KrafkaError::invalid_state(
                                "Share commit omitted requested offset",
                            )
                        }))
                    },
                    |item| item.error.clone(),
                );
                let target = error.map_or(&mut accepted, |error| {
                    &mut failures
                        .entry(error.to_string())
                        .or_insert_with(|| (SharePartitions::new(), error))
                        .0
                });
                target
                    .entry((topic.clone(), *partition))
                    .or_default()
                    .insert(*offset);
            }
        }
        let mut callbacks = Vec::new();
        if !accepted.is_empty() || failures.is_empty() {
            callbacks.push(self.complete(
                ShareAckBatch {
                    partitions: accepted,
                    ack_types: batch.ack_types,
                },
                Ok(()),
            ));
        }
        for (_, (partitions, error)) in failures {
            callbacks.push(self.complete(
                ShareAckBatch {
                    partitions,
                    ack_types: None,
                },
                Err(error),
            ));
        }
        callbacks
    }

    pub fn complete(
        &mut self,
        batch: ShareAckBatch,
        result: krafka::Result<()>,
    ) -> ShareCompletion {
        let success = result.is_ok();
        let mut partitions = Vec::new();
        let mut count = 0;
        let mut ack_counts = BTreeMap::<String, usize>::new();
        for ((topic, partition), offsets) in batch.partitions {
            let ranges = self
                .confirmed
                .entry((topic.clone(), partition))
                .or_default();
            let offsets: Vec<_> = offsets
                .into_iter()
                .filter(|offset| !success || insert_confirmed(ranges, *offset))
                .collect();
            for offset in &offsets {
                if let Some(kind) = batch
                    .ack_types
                    .as_ref()
                    .and_then(|types| types.get(&(topic.clone(), partition, *offset)))
                {
                    *ack_counts.entry(kind.clone()).or_default() += 1;
                }
            }
            count += offsets.len();
            if !offsets.is_empty() {
                partitions.push(json!({"topic": topic, "partition": partition, "count": offsets.len(), "offsets": offsets}));
            }
        }
        if success {
            self.acknowledged = self
                .acknowledged
                .saturating_add(i64::try_from(count).unwrap_or(i64::MAX));
        }
        let mut fields = json!({"count": count, "partitions": partitions, "success": success});
        if let Err(error) = &result {
            fields["error"] = error.to_string().into();
        }
        if success && batch.ack_types.is_some() {
            fields["ackTypeCounts"] = json!(ack_counts);
        }
        ShareCompletion {
            fields,
            result: result.map_err(Error::from),
        }
    }
}

fn insert_confirmed(ranges: &mut BTreeMap<i64, i64>, offset: i64) -> bool {
    let mut start = offset;
    let mut end = offset;
    if let Some((&previous, &last)) = ranges.range(..=offset).next_back() {
        if last >= offset {
            return false;
        }
        if last.checked_add(1) == Some(offset) {
            start = previous;
            ranges.remove(&previous);
        }
    }
    if let Some(next) = offset.checked_add(1)
        && let Some(last) = ranges.remove(&next)
    {
        end = last;
    }
    ranges.insert(start, end);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_results_count_only_confirmed_offsets_and_keep_failure_separate() {
        use krafka::share_consumer::ShareAcknowledgementResult;
        let mut callbacks = ShareCompletions::default();
        let error = krafka::KrafkaError::config("partition refused");
        let outcome = ShareCommitOutcome {
            acknowledgements: vec![
                ShareAcknowledgementResult {
                    topic: "events".into(),
                    partition: 0,
                    first_offset: 0,
                    last_offset: 1,
                    error: None,
                },
                ShareAcknowledgementResult {
                    topic: "events".into(),
                    partition: 0,
                    first_offset: 2,
                    last_offset: 2,
                    error: Some(error.clone()),
                },
            ],
            error: Some(error),
        };
        let events = callbacks.complete_detailed(batch(&[0, 1, 2]), Ok(outcome));
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].fields["success"], true);
        assert_eq!(events[0].fields["count"], 2);
        assert_eq!(events[1].fields["success"], false);
        assert_eq!(events[1].fields["partitions"][0]["offsets"], json!([2]));
        assert_eq!(callbacks.acknowledged(), 2);
        // Re-delivering a confirmed outcome never increments the successful total again.
        callbacks.complete(batch(&[0, 1]), Ok(())).result.unwrap();
        assert_eq!(callbacks.acknowledged(), 2);
        let missing = callbacks.complete_detailed(batch(&[3]), Ok(ShareCommitOutcome::default()));
        assert!(missing[0].result.is_err());
        assert_eq!(callbacks.acknowledged(), 2);
    }

    fn batch(offsets: &[i64]) -> ShareAckBatch {
        ShareAckBatch {
            partitions: BTreeMap::from([(("events".into(), 0), offsets.iter().copied().collect())]),
            ack_types: Some(
                offsets
                    .iter()
                    .map(|offset| (("events".into(), 0, *offset), "ACCEPT".into()))
                    .collect(),
            ),
        }
    }

    #[tokio::test]
    async fn callbacks_are_deferred_bounded_and_driven_without_blocking_submission() {
        let mut callbacks = ShareCompletions::default();
        let (send, recv) = tokio::sync::oneshot::channel();
        callbacks
            .push(
                ShareCommitHandle::Task(tokio::spawn(async { recv.await.unwrap() })),
                batch(&[0]),
                Duration::from_secs(5),
            )
            .unwrap();
        for offset in 1..MAX_PENDING {
            callbacks
                .push(
                    ShareCommitHandle::Ready(std::future::ready(Ok(()))),
                    batch(&[i64::try_from(offset).unwrap()]),
                    Duration::from_secs(5),
                )
                .unwrap();
        }
        assert!(callbacks.is_full());
        assert_eq!(callbacks.acknowledged(), 0);
        assert!(
            callbacks
                .push(
                    ShareCommitHandle::Ready(std::future::ready(Ok(()))),
                    batch(&[9]),
                    Duration::from_secs(5)
                )
                .is_err()
        );
        // A later completed batch is delivered while the first broker result is pending.
        assert!(callbacks.next().await.unwrap().result.is_ok());
        assert_eq!(callbacks.acknowledged(), 1);
        send.send(Ok(())).unwrap();
        while let Some(completion) = callbacks.next().await {
            completion.result.unwrap();
        }
        assert_eq!(callbacks.acknowledged(), 8);
        assert_eq!(callbacks.pending_records(), 0);
    }

    #[test]
    fn duplicate_and_out_of_order_offsets_only_count_success_once() {
        let mut callbacks = ShareCompletions::default();
        callbacks.complete(batch(&[0, 2]), Ok(())).result.unwrap();
        let duplicate = callbacks.complete(batch(&[2, 1, 0, 3]), Ok(()));
        assert_eq!(duplicate.fields["count"], 2);
        assert_eq!(duplicate.fields["ackTypeCounts"]["ACCEPT"], 2);
        assert_eq!(callbacks.acknowledged(), 4);
        assert_eq!(
            callbacks.confirmed.values().next().unwrap(),
            &BTreeMap::from([(0, 3)])
        );
        let failure =
            callbacks.complete(batch(&[4]), Err(krafka::KrafkaError::config("ACL denied")));
        assert_eq!(failure.fields["success"], false);
        assert_eq!(failure.fields["count"], 1);
        assert!(failure.fields.get("ackTypeCounts").is_none());
        assert!(failure.result.is_err());
        assert_eq!(callbacks.acknowledged(), 4);
    }

    #[tokio::test]
    async fn shutdown_drain_times_out_emits_failure_and_cancels_background_task() {
        let task = tokio::spawn(std::future::pending());
        let aborted = task.abort_handle();
        let mut callbacks = ShareCompletions::default();
        callbacks
            .push(
                ShareCommitHandle::Task(task),
                batch(&[42]),
                Duration::from_millis(10),
            )
            .unwrap();
        let completion = callbacks.next().await.unwrap();
        assert!(completion.result.is_err());
        assert_eq!(completion.fields["success"], false);
        assert_eq!(completion.fields["partitions"][0]["offsets"], json!([42]));
        assert!(
            completion.fields["error"]
                .as_str()
                .unwrap()
                .contains("timed out")
        );
        assert!(aborted.is_finished());
        assert_eq!(callbacks.acknowledged(), 0);
        assert!(callbacks.is_empty());
    }
}
