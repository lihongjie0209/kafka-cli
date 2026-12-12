//! Discover regex subscription names with Java semantics, not POSIX ERE.
use std::time::{Duration, Instant};

use rdkafka::{
    ClientConfig,
    consumer::{Consumer, ConsumerContext},
};

use crate::{
    error::{Error, Result},
    java_pattern::JavaPattern,
};

pub struct JavaSubscription {
    pattern: JavaPattern,
    topics: Vec<String>,
    refresh_interval: Duration,
    last_refresh: Instant,
    exclude_internal: bool,
}

impl JavaSubscription {
    pub fn new(pattern: &str, config: &ClientConfig) -> Result<Self> {
        let interval = config
            .get("metadata.max.age.ms")
            .or_else(|| config.get("topic.metadata.refresh.interval.ms"))
            .map_or(Ok(300_000_u64), |value| {
                value.parse().map_err(|_| {
                    Error::Config("metadata refresh interval must be a non-negative integer".into())
                })
            })?;
        Ok(Self {
            pattern: JavaPattern::new(pattern)?,
            topics: Vec::new(),
            refresh_interval: Duration::from_millis(interval.max(1)),
            last_refresh: Instant::now(),
            exclude_internal: config
                .get("exclude.internal.topics")
                .is_none_or(|value| value.eq_ignore_ascii_case("true")),
        })
    }

    pub fn refresh<C: ConsumerContext>(
        &mut self,
        consumer: &impl Consumer<C>,
        timeout: Duration,
        force: bool,
    ) -> Result<()> {
        if !force && self.last_refresh.elapsed() < self.refresh_interval {
            return Ok(());
        }
        let metadata = consumer.fetch_metadata(None, timeout)?;
        let mut names = Vec::new();
        for topic in metadata.topics() {
            if self.exclude_internal && topic.name().starts_with("__") {
                continue;
            }
            if self.pattern.is_match(topic.name())? {
                if let Some(error) = topic.error() {
                    return Err(Error::Config(format!(
                        "regex subscription topic {} metadata error: {error:?}",
                        topic.name()
                    )));
                }
                names.push(topic.name().to_owned());
            }
        }
        names.sort();
        names.dedup();
        drop(metadata);
        if names != self.topics {
            // Literal names are passed to librdkafka. No user regex is sent to
            // its POSIX engine; unchanged names do not cause a rebalance.
            let references: Vec<_> = names.iter().map(String::as_str).collect();
            consumer.subscribe(&references)?;
            self.topics = names;
        }
        self.last_refresh = Instant::now();
        Ok(())
    }
}
