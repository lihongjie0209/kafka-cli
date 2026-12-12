//! A real socket disconnect must not end consumption before its retry deadline.
use std::{
    io,
    net::TcpListener,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[test]
fn disconnected_consumer_retries_within_one_deadline_then_fails() {
    disconnected_subscription(&[
        "--topic",
        "retry-deadline",
        "--partition",
        "0",
        "--offset",
        "earliest",
    ]);
}

#[test]
fn disconnected_java_pattern_subscription_shares_the_same_single_deadline() {
    disconnected_subscription(&["--include", "(?=retry-deadline$)retry-(deadline)"]);
}

#[test]
fn posix_only_repetition_is_rejected_as_java_syntax_even_with_zero_messages() {
    let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args([
            "-b",
            "127.0.0.1:1",
            "consume",
            "--include",
            "integration-jso{,1}n",
            "--max-messages",
            "0",
            "--timeout-ms",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Illegal repetition"));
    assert!(output.stdout.is_empty());
}

fn disconnected_subscription(subscription: &[&str]) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = Arc::clone(&stop);
    let server = thread::spawn(move || {
        let mut accepted = 0;
        while !server_stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((socket, _)) => {
                    accepted += 1;
                    drop(socket);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(error) => panic!("disconnect fixture: {error}"),
            }
        }
        accepted
    });
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args(["--bootstrap-server", &endpoint, "consume"])
        .args(subscription)
        .args([
            "--max-messages",
            "1",
            "--timeout-ms",
            "500",
            "--command-property",
            "reconnect.backoff.ms=10",
            "--command-property",
            "reconnect.backoff.max.ms=10",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    while child.try_wait().unwrap().is_none() && started.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(10));
    }
    let hung = child.try_wait().unwrap().is_none();
    if hung {
        child.kill().unwrap();
    }
    let output = child.wait_with_output().unwrap();
    stop.store(true, Ordering::Relaxed);
    let accepted = server.join().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!hung, "retry deadline renewed indefinitely: {stderr}");
    assert!(
        accepted > 1,
        "must reconnect after initial socket failure: {stderr}"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(450),
        "failed prematurely: {stderr}"
    );
    assert!(
        started.elapsed() < Duration::from_millis(950),
        "receive budget doubled: {stderr}"
    );
    assert!(
        !output.status.success(),
        "unrecovered transport must fail: {stderr}"
    );
    assert!(
        stderr.contains("BrokerTransportFailure")
            || stderr.contains("AllBrokersDown")
            || (stderr.contains("Meta data fetch error") && stderr.contains("OperationTimedOut")),
        "{stderr}"
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn healthy_empty_topic_keeps_idle_timeout_success() {
    let cluster = rdkafka::mocking::MockCluster::new(1).unwrap();
    cluster.create_topic("empty-idle", 1, 1).unwrap();
    cluster
        .broker_round_trip_time(1, Duration::from_millis(50))
        .unwrap();
    let started = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args([
            "-b",
            &cluster.bootstrap_servers(),
            "consume",
            "--topic",
            "empty-idle",
            "--partition",
            "0",
            "--offset",
            "earliest",
            "--max-messages",
            "1",
            "--timeout-ms",
            "500",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stdout.is_empty());
    assert!(started.elapsed() >= Duration::from_millis(450));
    assert!(
        started.elapsed() < Duration::from_millis(950),
        "preflight must share receive budget"
    );
}

#[test]
fn zero_messages_zero_timeout_and_unbounded_zero_messages_do_not_preflight() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    // This socket never speaks Kafka: a forced metadata preflight would block.
    for subscription in [
        &["--topic", "unused", "--partition", "0"][..],
        &["--include", "(?=unused$)unused"][..],
    ] {
        for (messages, timeout) in [("0", "500"), ("1", "0"), ("0", "-1")] {
            let started = Instant::now();
            let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
                .args(["-b", &endpoint, "consume"])
                .args(subscription)
                .args(["--max-messages", messages, "--timeout-ms", timeout])
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{messages}/{timeout}: {:?}",
                output.stderr
            );
            assert!(
                started.elapsed() < Duration::from_millis(450),
                "unexpected network preflight"
            );
        }
    }
}
