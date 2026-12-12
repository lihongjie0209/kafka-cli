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
        .args([
            "--bootstrap-server",
            &endpoint,
            "consume",
            "--topic",
            "retry-deadline",
            "--partition",
            "0",
            "--offset",
            "earliest",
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
    assert!(!output.status.success(), "unrecovered transport must fail");
    assert!(
        stderr.contains("BrokerTransportFailure") || stderr.contains("AllBrokersDown"),
        "{stderr}"
    );
    assert!(output.stdout.is_empty());
}
