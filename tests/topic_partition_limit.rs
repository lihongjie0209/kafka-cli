//! Explicit pagination options must have an effect or fail clearly.
use assert_cmd::Command;
use predicates::str::contains;
use std::time::Duration;

#[test]
fn nonpositive_topic_partition_limit_is_rejected_before_connecting() {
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
            "0",
        ])
        .timeout(Duration::from_secs(2))
        .assert()
        .code(2)
        .stderr(contains("partition-size-limit-per-response"));
}
