use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

use super::*;

fn server(response: Vec<u8>, delay: Duration) -> (String, thread::JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let target = listener.local_addr().unwrap().to_string();
    let worker = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut request = Vec::new();
        let mut byte = [0];
        while !request.ends_with(b"\r\n\r\n") {
            socket.read_exact(&mut byte).unwrap();
            request.push(byte[0]);
            assert!(request.len() <= 64 * 1024);
        }
        let length = String::from_utf8_lossy(&request)
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .map(|value| value.trim().parse::<usize>().unwrap())
            })
            .unwrap_or(0);
        let header = request.len();
        request.resize(header + length, 0);
        socket.read_exact(&mut request[header..]).unwrap();
        thread::sleep(delay);
        let _ = socket.write_all(&response);
        request
    });
    (target, worker)
}

fn response(status: &str, body: &[u8], headers: &str) -> Vec<u8> {
    let mut bytes = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n",
        body.len()
    )
    .into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

#[test]
fn raw_dot_request_targets_are_not_normalized() {
    for suffix in [".", "..", "name%2Fpart%3F%23"] {
        let path = format!("/coordinator/tasks/{suffix}");
        let (target, worker) = server(response("200 OK", b"{}", ""), Duration::ZERO);
        request(&target, "GET", &path, None, Duration::from_secs(3)).unwrap();
        let bytes = worker.join().unwrap();
        assert!(bytes.starts_with(format!("GET {path} HTTP/1.1\r\n").as_bytes()));
    }
}

#[test]
fn callback_upload_preserves_exact_post_and_put_json() {
    let body = serde_json::json!({"text":"中\u{0}文", "long": "x".repeat(70_000)});
    for method in ["POST", "PUT"] {
        let (target, worker) = server(response("200 OK", b"{}", ""), Duration::ZERO);
        request(
            &target,
            method,
            "/test",
            Some(&body),
            Duration::from_secs(3),
        )
        .unwrap();
        let bytes = worker.join().unwrap();
        let at = bytes
            .windows(4)
            .position(|bytes| bytes == b"\r\n\r\n")
            .unwrap()
            + 4;
        assert_eq!(serde_json::from_slice::<Value>(&bytes[at..]).unwrap(), body);
        assert!(bytes.starts_with(format!("{method} /test HTTP/1.1\r\n").as_bytes()));
    }
}

#[test]
fn redirects_are_typed_errors_without_a_second_connection() {
    let destination = TcpListener::bind("127.0.0.1:0").unwrap();
    destination.set_nonblocking(true).unwrap();
    let location = format!(
        "Location: http://{}/unexpected\r\n",
        destination.local_addr().unwrap()
    );
    let (target, worker) = server(response("302 Found", b"{}", &location), Duration::ZERO);
    assert!(matches!(
        request(&target, "GET", "/test", None, Duration::from_secs(3)),
        Err(Failure::Http {
            status: 302,
            category: "RedirectRefused"
        })
    ));
    worker.join().unwrap();
    assert_eq!(
        destination.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn invalid_json_and_response_and_header_limits_fail_closed() {
    let mut headers = String::new();
    for number in 0..80 {
        use std::fmt::Write as _;
        write!(headers, "X-{number}: {}\r\n", "x".repeat(1000)).unwrap();
    }
    for (reply, kind) in [
        (response("200 OK", b"not-json", ""), "json"),
        (
            response("200 OK", &vec![b'x'; RESPONSE_LIMIT + 1], ""),
            "response",
        ),
        (response("200 OK", b"{}", &headers), "headers"),
    ] {
        let (target, worker) = server(reply, Duration::ZERO);
        let result = request(&target, "GET", "/test", None, Duration::from_secs(3));
        assert!(
            matches!(
                (&result, kind),
                (Err(Failure::Json), "json")
                    | (Err(Failure::Limit("response")), "response")
                    | (Err(Failure::Limit("headers")), "headers")
            ),
            "{kind}"
        );
        worker.join().unwrap();
    }
}

#[test]
fn oversize_upload_is_refused_before_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let body = serde_json::json!({"oversize": "x".repeat(REQUEST_LIMIT)});
    assert!(matches!(
        request(
            &listener.local_addr().unwrap().to_string(),
            "POST",
            "/test",
            Some(&body),
            Duration::from_secs(3)
        ),
        Err(Failure::Limit("request"))
    ));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn transfer_uses_one_total_deadline() {
    let (target, worker) = server(response("200 OK", b"{}", ""), Duration::from_millis(500));
    let started = Instant::now();
    assert!(matches!(
        request(&target, "GET", "/test", None, Duration::from_millis(100)),
        Err(Failure::Deadline)
    ));
    assert!(started.elapsed() < Duration::from_millis(400));
    worker.join().unwrap();
}
