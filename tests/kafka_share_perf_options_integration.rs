//! Share performance configuration boundaries and opt-in real wire/socket proof.
use krafka::share_consumer::ShareConsumer;
use std::process::Command;

#[tokio::test]
async fn share_buffer_setters_reject_invalid_values_before_connecting() {
    for bytes in [0, -1] {
        let error = ShareConsumer::builder()
            .bootstrap_servers("127.0.0.1:1")
            .group_id("invalid-options")
            .fetch_max_bytes(bytes)
            .build()
            .await
            .expect_err("invalid fetch size");
        assert!(
            error
                .to_string()
                .contains("fetch_max_bytes must be positive")
        );
    }
    let error = ShareConsumer::builder()
        .bootstrap_servers("127.0.0.1:1")
        .group_id("invalid-options")
        .recv_buffer_size(0)
        .build()
        .await
        .expect_err("invalid socket buffer");
    assert!(
        error
            .to_string()
            .contains("recv_buffer_size must fit a positive u32")
    );
}

#[test]
#[ignore = "requires Kafka 4.3.1, Python and strace; set KAFKA_OPERATIONS_TEST_HOME and KAFKA_TEST_STRACE"]
fn share_performance_options_against_original_wire_and_sockets() {
    let home = std::env::var_os("KAFKA_OPERATIONS_TEST_HOME").expect("Kafka distribution");
    let strace = std::env::var_os("KAFKA_TEST_STRACE").expect("strace executable");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_share_perf_options.py"
        ))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_kafka"))
        .arg("--kafka-home")
        .arg(home)
        .arg("--strace")
        .arg(strace)
        .status()
        .expect("real Share performance configuration fixture");
    assert!(
        status.success(),
        "Share performance configuration fixture: {status}"
    );
}
