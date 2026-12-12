//! Bounded real group authorization and coordinator/rebalance acceptance.
use std::process::Command;

#[test]
#[ignore = "requires Kafka 4.4 and JDK; set KAFKA_OPERATIONS_TEST_HOME"]
fn mixed_group_and_topic_authorization_preserves_per_item_results() {
    run_fixture("verify_group_faults.py");
}

#[test]
#[ignore = "requires Kafka 4.4 and JDK; starts three dedicated dynamic-port nodes"]
fn actual_coordinator_loss_preserves_one_mutation_deadline_and_final_state() {
    run_fixture("verify_group_coordinator.py");
}

#[test]
#[ignore = "requires Kafka 4.4 and JDK; starts two actual KIP848 native members"]
fn actual_consumer_epochs_assignments_and_commits_converge_after_rebalance() {
    run_fixture("verify_group_epochs.py");
}

fn run_fixture(script: &str) {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("official Kafka 4.4 home");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(script),
        )
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .status()
        .expect("run finite dedicated group failure fixture");
    assert!(status.success(), "group failure fixture {script}: {status}");
}
