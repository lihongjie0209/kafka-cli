//! Explicit pagination options must have an effect or fail clearly.
use assert_cmd::Command;
use predicates::str::contains;
use std::time::Duration;

#[test]
fn explicit_topic_partition_limit_is_not_silently_ignored() {
    Command::cargo_bin("kafka")
        .expect("binary")
        .args([
            "-b",
            "127.0.0.1:1",
            "--timeout-ms",
            "20000",
            "topics",
            "describe",
            "--topic",
            "unused",
            "--partition-size-limit-per-response",
            "1",
        ])
        .timeout(Duration::from_secs(2))
        .assert()
        .code(1)
        .stderr(contains("requires DescribeTopicPartitions pagination"));
}
