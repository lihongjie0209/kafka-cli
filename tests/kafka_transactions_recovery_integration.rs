//! Real abort/fencing/orphan recovery; Java is only an independent test oracle.
use std::process::Command;

#[test]
#[ignore = "requires Docker apache/kafka:4.3.1 and Python test fixture"]
fn real_transaction_abort_fencing_and_hanging_recovery() {
    let status = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_transactions_recovery.py"
        ))
        .args(["--binary", env!("CARGO_BIN_EXE_kafka")])
        .status()
        .expect("run isolated transaction recovery fixture");
    assert!(
        status.success(),
        "transaction recovery fixture failed: {status}"
    );
}
