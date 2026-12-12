//! Real Rust HTTP/OpenSSL transport acceptance for the public OAuth foundation.
use std::{
    collections::{BTreeMap, VecDeque},
    ffi::OsString,
    fmt,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    process::Command,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use kafka_cli::oauth_http::{AuthMethod, HttpClient, HttpConfig, HttpError};
use openssl::{
    asn1::Asn1Time,
    bn::{BigNum, MsbOption},
    hash::MessageDigest,
    pkey::{PKey, Private},
    rsa::Rsa,
    ssl::{SslAcceptor, SslMethod, SslVerifyMode, SslVersion},
    x509::{
        X509, X509NameBuilder,
        extension::{BasicConstraints, ExtendedKeyUsage, KeyUsage, SubjectAlternativeName},
    },
};
use zeroize::Zeroizing;

const MARKER: &str = "OAUTH_HTTP_UNIQUE_SECRET_82d6a197";
const SECRET: &str = "OAUTH_HTTP_UNIQUE_SECRET_82d6a197:+& 中文";
const CLIENT: &str = "client +&";
const SCOPE: &str = "scope-82d6a197 +&/中";
const TOKEN: &str = "unique-opaque-token-82d6a197._~+/";
const ASSERTION: &str = "eyJ.OAUTH_HTTP_UNIQUE_SECRET_82d6a197.signature";
const BODY_LIMIT: usize = 2 * 1024 * 1024;

struct Environment(BTreeMap<OsString, OsString>);

fn environment() -> Environment {
    Environment(std::env::vars_os().collect())
}

fn unchanged(before: &Environment) {
    assert!(
        before.0 == std::env::vars_os().collect(),
        "OAuth transport changed process environment"
    );
}

impl Drop for Environment {
    fn drop(&mut self) {
        // Declared first in every test: also verify after clients, key owners,
        // native handles and owned server threads have been cleaned up.
        if !thread::panicking() {
            unchanged(self);
        }
    }
}

fn safe_error(error: &HttpError) {
    let diagnostic = format!("{error:?} {error}");
    for value in [MARKER, SECRET, SCOPE, TOKEN, ASSERTION, "BEGIN PRIVATE KEY"] {
        assert!(
            !diagnostic.contains(value),
            "sensitive material in OAuth error diagnostic"
        );
    }
    let basic = STANDARD.encode(format!("{CLIENT}:{SECRET}"));
    assert!(
        !diagnostic.contains(&basic),
        "encoded credential in OAuth diagnostic"
    );
}

fn token_json() -> Vec<u8> {
    serde_json::to_vec(
        &serde_json::json!({"access_token":TOKEN,"token_type":"bEaReR",
        "expires_in":120,"scope":SCOPE,"refresh_token":MARKER}),
    )
    .unwrap()
}

fn config(endpoint: String, method: AuthMethod) -> HttpConfig {
    HttpConfig {
        endpoint,
        client_id: CLIENT.into(),
        client_secret: Zeroizing::new(SECRET.into()),
        scope: Some(SCOPE.into()),
        auth_method: method,
        timeout: Duration::from_secs(2),
        connect_timeout: Duration::from_secs(1),
        ca_pem: None,
        client_certificate_pem: None,
        client_key_pem: None,
        cipher_list: None,
    }
}

fn flag() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

struct Identity {
    certificate: X509,
    key: PKey<Private>,
}
struct Pki {
    ca: Identity,
    other_ca: Identity,
    server: Identity,
    client: Identity,
    wrong_client: Identity,
}

fn certificate(name: &str, issuer: Option<&Identity>, server: bool) -> Identity {
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut subject = X509NameBuilder::new().unwrap();
    subject.append_entry_by_text("CN", name).unwrap();
    let subject = subject.build();
    let mut builder = X509::builder().unwrap();
    builder.set_version(2).unwrap();
    let mut serial = BigNum::new().unwrap();
    serial.rand(128, MsbOption::MAYBE_ZERO, false).unwrap();
    builder
        .set_serial_number(&serial.to_asn1_integer().unwrap())
        .unwrap();
    builder.set_subject_name(&subject).unwrap();
    builder
        .set_issuer_name(issuer.map_or(&subject, |issuer| issuer.certificate.subject_name()))
        .unwrap();
    builder.set_pubkey(&key).unwrap();
    builder
        .set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    builder
        .set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    if issuer.is_none() {
        builder
            .append_extension(BasicConstraints::new().critical().ca().build().unwrap())
            .unwrap();
        builder
            .append_extension(KeyUsage::new().key_cert_sign().crl_sign().build().unwrap())
            .unwrap();
    } else {
        builder
            .append_extension(BasicConstraints::new().critical().build().unwrap())
            .unwrap();
        builder
            .append_extension(
                KeyUsage::new()
                    .digital_signature()
                    .key_encipherment()
                    .build()
                    .unwrap(),
            )
            .unwrap();
        let mut usage = ExtendedKeyUsage::new();
        if server {
            usage.server_auth();
        } else {
            usage.client_auth();
        }
        builder.append_extension(usage.build().unwrap()).unwrap();
        if server {
            let san = SubjectAlternativeName::new()
                .dns("localhost")
                .build(
                    &builder.x509v3_context(issuer.map(|issuer| issuer.certificate.as_ref()), None),
                )
                .unwrap();
            builder.append_extension(san).unwrap();
        }
    }
    builder
        .sign(
            issuer.map_or(&key, |issuer| &issuer.key),
            MessageDigest::sha256(),
        )
        .unwrap();
    Identity {
        certificate: builder.build(),
        key,
    }
}

fn pki() -> &'static Pki {
    static MATERIAL: OnceLock<Pki> = OnceLock::new();
    MATERIAL.get_or_init(|| {
        let ca = certificate("OAuth owned CA", None, false);
        let other_ca = certificate("OAuth wrong CA", None, false);
        let server = certificate("localhost", Some(&ca), true);
        let client = certificate("OAuth client", Some(&ca), false);
        let wrong_client = certificate("untrusted OAuth client", Some(&other_ca), false);
        Pki {
            ca,
            other_ca,
            server,
            client,
            wrong_client,
        }
    })
}

fn acceptor(mutual: bool) -> Arc<SslAcceptor> {
    let material = pki();
    let mut builder = SslAcceptor::mozilla_intermediate(SslMethod::tls_server()).unwrap();
    builder
        .set_min_proto_version(Some(SslVersion::TLS1_2))
        .unwrap();
    builder
        .set_certificate(&material.server.certificate)
        .unwrap();
    builder.set_private_key(&material.server.key).unwrap();
    builder.check_private_key().unwrap();
    if mutual {
        builder
            .cert_store_mut()
            .add_cert(material.ca.certificate.clone())
            .unwrap();
        builder.set_verify(SslVerifyMode::PEER | SslVerifyMode::FAIL_IF_NO_PEER_CERT);
    }
    Arc::new(builder.build())
}

fn tls_config(endpoint: String, identity: Option<&Identity>) -> HttpConfig {
    let mut cfg = config(endpoint, AuthMethod::Post);
    cfg.ca_pem = Some(pki().ca.certificate.to_pem().unwrap());
    if let Some(identity) = identity {
        cfg.client_certificate_pem = Some(identity.certificate.to_pem().unwrap());
        cfg.client_key_pem = Some(Zeroizing::new(
            identity.key.private_key_to_pem_pkcs8().unwrap(),
        ));
    }
    cfg
}

enum Reply {
    Json(u16, Vec<u8>),
    Headers(String),
    Redirect(String),
    Hold,
}

struct Request {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
    peer_certificate: bool,
}
trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

fn read_request(stream: &mut dyn Stream, peer_certificate: bool) -> std::io::Result<Request> {
    let mut header = Vec::new();
    let mut byte = [0];
    while !header.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte)?;
        header.push(byte[0]);
        if header.len() > 32 * 1024 {
            return Err(std::io::Error::other("oversized fixture request header"));
        }
    }
    let text =
        String::from_utf8(header).map_err(|_| std::io::Error::other("invalid request header"))?;
    let mut lines = text.lines();
    let mut first = lines.next().unwrap().split_whitespace();
    let method = first.next().unwrap().to_owned();
    let target = first.next().unwrap().to_owned();
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.to_ascii_lowercase(), value.trim().to_owned()))
        .collect::<BTreeMap<_, _>>();
    let length = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > 8 * 1024 * 1024 {
        return Err(std::io::Error::other("oversized fixture request body"));
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    Ok(Request {
        method,
        target,
        headers,
        body,
        peer_certificate,
    })
}

struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    accepted: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<Request>>>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    fn new(tls: Option<Arc<SslAcceptor>>, replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let accepted = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (worker_stop, worker_accepted, captured) =
            (stop.clone(), accepted.clone(), requests.clone());
        let replies = Arc::new(Mutex::new(VecDeque::from(replies)));
        let worker = thread::spawn(move || {
            let mut connections = Vec::new();
            while !worker_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((socket, _)) => {
                        worker_accepted.fetch_add(1, Ordering::AcqRel);
                        let (tls, stop, captured, replies) = (
                            tls.clone(),
                            worker_stop.clone(),
                            captured.clone(),
                            replies.clone(),
                        );
                        connections.push(thread::spawn(move || {
                            serve(socket, tls.as_deref(), &stop, &captured, &replies);
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
            for connection in connections {
                connection.join().unwrap();
            }
        });
        Self {
            address,
            stop,
            accepted,
            requests,
            worker: Some(worker),
        }
    }

    fn endpoint(&self, tls: bool) -> String {
        if tls {
            format!("https://localhost:{}/oauth/token", self.address.port())
        } else {
            format!("http://{}/oauth/token", self.address)
        }
    }

    fn wait_requests(&self, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.requests.lock().unwrap().len() < count {
            assert!(
                Instant::now() < deadline,
                "fixture did not observe expected HTTP request"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.worker.take().unwrap().join().unwrap();
    }
}

fn serve(
    socket: TcpStream,
    tls: Option<&SslAcceptor>,
    stop: &AtomicBool,
    requests: &Mutex<Vec<Request>>,
    replies: &Mutex<VecDeque<Reply>>,
) {
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let (mut stream, peer): (Box<dyn Stream>, bool) = if let Some(tls) = tls {
        let Ok(stream) = tls.accept(socket) else {
            return;
        };
        let peer = stream.ssl().peer_certificate().is_some();
        (Box::new(stream), peer)
    } else {
        (Box::new(socket), false)
    };
    let Ok(request) = read_request(&mut *stream, peer) else {
        return;
    };
    let reply = replies
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or(Reply::Json(500, Vec::new()));
    requests.lock().unwrap().push(request);
    let (status, body, extra) = match reply {
        Reply::Json(status, body) => (status, body, String::new()),
        Reply::Headers(headers) => (200, token_json(), headers),
        Reply::Redirect(url) => (302, Vec::new(), format!("Location: {url}\r\n")),
        Reply::Hold => {
            while !stop.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(2));
            }
            return;
        }
    };
    let header = format!(
        "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",
        body.len()
    );
    if stream.write_all(header.as_bytes()).is_ok() {
        let _ = stream.write_all(&body);
    }
}

fn decode_form(input: &[u8]) -> BTreeMap<String, String> {
    fn decode(text: &str) -> String {
        let bytes = text.as_bytes();
        let (mut output, mut at) = (Vec::new(), 0);
        while at < bytes.len() {
            match bytes[at] {
                b'+' => output.push(b' '),
                b'%' => {
                    output.push(u8::from_str_radix(&text[at + 1..at + 3], 16).unwrap());
                    at += 2;
                }
                value => output.push(value),
            }
            at += 1;
        }
        String::from_utf8(output).unwrap()
    }
    std::str::from_utf8(input)
        .unwrap()
        .split('&')
        .map(|part| {
            let (key, value) = part.split_once('=').unwrap();
            (decode(key), decode(value))
        })
        .collect()
}

#[test]
fn five_auth_methods_send_exact_form_and_basic_headers_without_env_mutation() {
    let before = environment();
    for kind in 0..5 {
        let server = Server::new(None, vec![Reply::Json(200, token_json())]);
        let method = match kind {
            0 => AuthMethod::Basic,
            1 => AuthMethod::BasicUrlEncoded,
            2 => AuthMethod::Post,
            3 => AuthMethod::ClientAssertion(Zeroizing::new(ASSERTION.into())),
            _ => AuthMethod::JwtBearer(Zeroizing::new(ASSERTION.into())),
        };
        let cfg = config(server.endpoint(false), method);
        let debug = format!("{cfg:?}");
        assert!(
            !debug.contains(MARKER) && !debug.contains(SCOPE) && !debug.contains(CLIENT),
            "config Debug exposed credentials"
        );
        let client = HttpClient::new(cfg).unwrap();
        let debug = format!("{client:?}");
        assert!(
            !debug.contains(MARKER) && !debug.contains(SCOPE) && !debug.contains(CLIENT),
            "client Debug exposed credentials"
        );
        let token = client.fetch_token(flag()).unwrap();
        assert!(token.access_token.as_str() == TOKEN && token.scope.as_deref() == Some(SCOPE));
        assert_eq!(token.expires_in, Some(120));
        let debug = format!("{token:?}");
        assert!(
            !debug.contains(TOKEN) && !debug.contains(SCOPE),
            "token Debug exposed credential or scope"
        );
        server.wait_requests(1);
        let requests = server.requests.lock().unwrap();
        assert_eq!(requests.len(), 1, "unexpected automatic HTTP retry");
        check_auth_request(kind, &requests[0]);
        drop(requests);
    }
    unchanged(&before);
}

fn check_auth_request(kind: u8, request: &Request) {
    assert!(request.method == "POST" && request.target == "/oauth/token");
    assert!(
        request
            .headers
            .get("content-type")
            .is_some_and(|value| value == "application/x-www-form-urlencoded")
    );
    let form = decode_form(&request.body);
    assert_eq!(
        request.body.split(|byte| *byte == b'&').count(),
        form.len(),
        "duplicate form field"
    );
    assert!(
        form.get("scope").is_some_and(|value| value == SCOPE),
        "incorrect scope encoding"
    );
    if kind < 2 {
        let credentials = if kind == 0 {
            format!("{CLIENT}:{SECRET}")
        } else {
            "client+%2B%26:OAUTH_HTTP_UNIQUE_SECRET_82d6a197%3A%2B%26+%E4%B8%AD%E6%96%87".into()
        };
        let expected = format!("Basic {}", STANDARD.encode(credentials));
        assert!(
            request.headers.get("authorization") == Some(&expected),
            "incorrect Basic authentication bytes"
        );
        assert_eq!(form.len(), 2);
    } else {
        assert!(
            !request.headers.contains_key("authorization"),
            "unexpected Basic header for body/assertion grant"
        );
        match kind {
            2 => {
                assert!(form.get("client_id").is_some_and(|value| value == CLIENT));
                assert!(
                    form.get("client_secret")
                        .is_some_and(|value| value == SECRET)
                );
                assert_eq!(form.len(), 4);
            }
            3 => {
                assert!(
                    form.get("client_assertion")
                        .is_some_and(|value| value == ASSERTION)
                );
                assert!(form.get("client_assertion_type").is_some_and(
                    |value| value == "urn:ietf:params:oauth:client-assertion-type:jwt-bearer"
                ));
                assert!(form.get("client_id").is_some_and(|value| value == CLIENT));
                assert_eq!(form.len(), 5);
            }
            _ => {
                assert!(
                    form.get("assertion")
                        .is_some_and(|value| value == ASSERTION)
                );
                assert_eq!(form.len(), 3);
            }
        }
    }
    let grant = if kind == 4 {
        "urn:ietf:params:oauth:grant-type:jwt-bearer"
    } else {
        "client_credentials"
    };
    assert!(form.get("grant_type").is_some_and(|value| value == grant));
}

#[test]
fn openssl_https_verifies_real_ca_hostname_and_mtls_identity() {
    let before = environment();
    let server = Server::new(Some(acceptor(false)), vec![Reply::Json(200, token_json())]);
    let client = HttpClient::new(tls_config(server.endpoint(true), None)).unwrap();
    assert!(client.fetch_token(flag()).unwrap().access_token.as_str() == TOKEN);
    server.wait_requests(1);
    for wrong_hostname in [false, true] {
        let server = Server::new(Some(acceptor(false)), vec![Reply::Json(200, token_json())]);
        let mut cfg = tls_config(server.endpoint(true), None);
        if wrong_hostname {
            cfg.endpoint = format!("https://127.0.0.1:{}/oauth/token", server.address.port());
        } else {
            cfg.ca_pem = Some(pki().other_ca.certificate.to_pem().unwrap());
        }
        let error = HttpClient::new(cfg)
            .unwrap()
            .fetch_token(flag())
            .unwrap_err();
        assert!(
            matches!(error, HttpError::Transport(_)),
            "verification refusal was not a transport error"
        );
        safe_error(&error);
        assert_eq!(
            server.accepted.load(Ordering::Acquire),
            1,
            "verification failure retried connection"
        );
        assert!(
            server.requests.lock().unwrap().is_empty(),
            "verification failure reached HTTP application"
        );
    }
    for identity in [None, Some(&pki().wrong_client)] {
        let server = Server::new(Some(acceptor(true)), vec![Reply::Json(200, token_json())]);
        let error = HttpClient::new(tls_config(server.endpoint(true), identity))
            .unwrap()
            .fetch_token(flag())
            .unwrap_err();
        assert!(
            matches!(error, HttpError::Transport(_)),
            "missing/wrong mTLS identity was accepted"
        );
        safe_error(&error);
        assert_eq!(server.accepted.load(Ordering::Acquire), 1);
        assert!(server.requests.lock().unwrap().is_empty());
    }
    unchanged(&before);
}

#[test]
fn mtls_config_key_owner_is_reusable_after_success_failure_success() {
    let before = environment();
    let server = Server::new(
        Some(acceptor(true)),
        vec![
            Reply::Json(200, token_json()),
            Reply::Json(
                503,
                serde_json::to_vec(&serde_json::json!({"error_description":SECRET})).unwrap(),
            ),
            Reply::Json(200, token_json()),
        ],
    );
    let cfg = tls_config(server.endpoint(true), Some(&pki().client));
    let debug = format!("{cfg:?}");
    assert!(!debug.contains("PRIVATE KEY") && !debug.contains(SECRET));
    let client = HttpClient::new(cfg).unwrap();
    assert!(client.fetch_token(flag()).unwrap().access_token.as_str() == TOKEN);
    let error = client.fetch_token(flag()).unwrap_err();
    assert_eq!(error, HttpError::Status(503));
    safe_error(&error);
    assert!(client.fetch_token(flag()).unwrap().access_token.as_str() == TOKEN);
    server.wait_requests(3);
    let requests = server.requests.lock().unwrap();
    assert_eq!(requests.len(), 3, "failure caused an automatic HTTP retry");
    assert!(
        requests.iter().all(|request| request.peer_certificate),
        "mTLS peer certificate missing"
    );
    drop(requests);
    unchanged(&before);
}

#[test]
fn pre_and_inflight_cancel_and_500ms_total_budget_are_bounded() {
    let before = environment();
    let server = Server::new(None, vec![Reply::Hold]);
    let client =
        Arc::new(HttpClient::new(config(server.endpoint(false), AuthMethod::Post)).unwrap());
    let cancelled = Arc::new(AtomicBool::new(true));
    let started = Instant::now();
    assert_eq!(
        client.fetch_token(cancelled).unwrap_err(),
        HttpError::Cancelled
    );
    assert!(started.elapsed() < Duration::from_millis(100));
    assert_eq!(
        server.accepted.load(Ordering::Acquire),
        0,
        "pre-cancel contacted endpoint"
    );
    let cancelled = flag();
    let worker = {
        let cancelled = cancelled.clone();
        thread::spawn(move || client.fetch_token(cancelled))
    };
    server.wait_requests(1);
    let started = Instant::now();
    cancelled.store(true, Ordering::Release);
    assert_eq!(worker.join().unwrap().unwrap_err(), HttpError::Cancelled);
    let cancel_elapsed = started.elapsed();
    assert!(
        cancel_elapsed < Duration::from_millis(350),
        "inflight cancel took {}ms",
        cancel_elapsed.as_millis()
    );
    drop(server);
    let server = Server::new(None, vec![Reply::Hold]);
    let mut cfg = config(server.endpoint(false), AuthMethod::Post);
    cfg.timeout = Duration::from_millis(500);
    cfg.connect_timeout = Duration::from_secs(3);
    let client = HttpClient::new(cfg).unwrap();
    let started = Instant::now();
    let error = client.fetch_token(flag()).unwrap_err();
    let elapsed = started.elapsed();
    assert_eq!(error, HttpError::Timeout);
    assert!(
        elapsed >= Duration::from_millis(450) && elapsed < Duration::from_millis(850),
        "500ms total request budget took {}ms",
        elapsed.as_millis()
    );
    safe_error(&error);
    println!(
        "OAuth HTTP measured cancel={}ms total-budget={}ms",
        cancel_elapsed.as_millis(),
        elapsed.as_millis()
    );
    unchanged(&before);
}

#[test]
fn concurrent_shared_client_cancellation_does_not_cancel_other_transfer() {
    let before = environment();
    let server = Server::new(
        Some(acceptor(true)),
        vec![Reply::Hold, Reply::Json(200, token_json())],
    );
    let client =
        Arc::new(HttpClient::new(tls_config(server.endpoint(true), Some(&pki().client))).unwrap());
    let cancelled = flag();
    let first = {
        let (client, cancelled) = (client.clone(), cancelled.clone());
        thread::spawn(move || client.fetch_token(cancelled))
    };
    server.wait_requests(1);
    let second = thread::spawn(move || client.fetch_token(flag()));
    let started = Instant::now();
    cancelled.store(true, Ordering::Release);
    assert_eq!(first.join().unwrap().unwrap_err(), HttpError::Cancelled);
    assert!(started.elapsed() < Duration::from_millis(350));
    let token = second.join().unwrap().unwrap();
    assert!(token.access_token.as_str() == TOKEN);
    server.wait_requests(2);
    assert!(
        server
            .requests
            .lock()
            .unwrap()
            .iter()
            .all(|request| request.peer_certificate)
    );
    unchanged(&before);
}

#[test]
fn invalid_bearer_json_expiry_type_and_token_are_rejected_without_secrets() {
    let before = environment();
    let invalid = [
        b"not-json".to_vec(),
        b"[]".to_vec(),
        b"{}".to_vec(),
        br#"{"access_token":""}"#.to_vec(),
        br#"{"access_token":17}"#.to_vec(),
        br#"{"access_token":"bad token"}"#.to_vec(),
        br#"{"access_token":"bad\u0000token"}"#.to_vec(),
        "{\"access_token\":\"非ASCII\"}".as_bytes().to_vec(),
        br#"{"access_token":"valid","token_type":"MAC"}"#.to_vec(),
        br#"{"access_token":"valid","token_type":5}"#.to_vec(),
        br#"{"access_token":"valid","expires_in":0}"#.to_vec(),
        br#"{"access_token":"valid","expires_in":-1}"#.to_vec(),
        br#"{"access_token":"valid","expires_in":1.5}"#.to_vec(),
        br#"{"access_token":"valid","expires_in":"60"}"#.to_vec(),
        br#"{"access_token":"valid","expires_in":18446744073709551616}"#.to_vec(),
        br#"{"access_token":"valid","scope":7}"#.to_vec(),
        serde_json::to_vec(&serde_json::json!({"access_token":"x".repeat(1024 * 1024 + 1)}))
            .unwrap(),
    ];
    for body in invalid {
        let server = Server::new(None, vec![Reply::Json(200, body)]);
        let client = HttpClient::new(config(server.endpoint(false), AuthMethod::Post)).unwrap();
        let error = client.fetch_token(flag()).unwrap_err();
        assert_eq!(error, HttpError::InvalidResponse);
        safe_error(&error);
        assert_eq!(server.requests.lock().unwrap().len(), 1);
    }
    let server = Server::new(
        None,
        vec![Reply::Json(
            401,
            serde_json::to_vec(
                &serde_json::json!({"error_description":SECRET,"access_token":TOKEN,"scope":SCOPE}),
            )
            .unwrap(),
        )],
    );
    let cfg = config(
        format!("{}?secret={MARKER}", server.endpoint(false)),
        AuthMethod::Basic,
    );
    let error = HttpClient::new(cfg)
        .unwrap()
        .fetch_token(flag())
        .unwrap_err();
    assert_eq!(error, HttpError::Status(401));
    safe_error(&error);
    let mut cfg = config(
        format!("http://user:{MARKER}@localhost:1/token"),
        AuthMethod::Post,
    );
    cfg.scope = Some(SCOPE.into());
    let Err(error) = HttpClient::new(cfg) else {
        panic!("userinfo configuration accepted");
    };
    safe_error(&error);
    unchanged(&before);
}

#[test]
fn response_and_header_caps_and_redirect_refusal_are_actual_http_boundaries() {
    let before = environment();
    let mut headers = String::new();
    for number in 0..70 {
        use fmt::Write as _;
        write!(headers, "X-Limit-{number}: {}\r\n", "x".repeat(1000)).unwrap();
    }
    for (reply, expected) in [
        (
            Reply::Json(200, vec![b'x'; BODY_LIMIT + 1]),
            HttpError::Limit("response"),
        ),
        (Reply::Headers(headers), HttpError::Limit("headers")),
    ] {
        let server = Server::new(None, vec![reply]);
        let client = HttpClient::new(config(server.endpoint(false), AuthMethod::Post)).unwrap();
        let error = client.fetch_token(flag()).unwrap_err();
        assert_eq!(error, expected);
        safe_error(&error);
        assert_eq!(server.requests.lock().unwrap().len(), 1);
    }
    let destination = TcpListener::bind("127.0.0.1:0").unwrap();
    destination.set_nonblocking(true).unwrap();
    let server = Server::new(
        None,
        vec![Reply::Redirect(format!(
            "http://{}/credential-sink",
            destination.local_addr().unwrap()
        ))],
    );
    let client = HttpClient::new(config(server.endpoint(false), AuthMethod::Post)).unwrap();
    let error = client.fetch_token(flag()).unwrap_err();
    assert_eq!(error, HttpError::Status(302));
    assert_eq!(
        destination.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(server.requests.lock().unwrap().len(), 1);
    safe_error(&error);
    unchanged(&before);
}

#[test]
fn environment_proxy_is_not_contacted_and_parent_environment_stays_unchanged() {
    let before = environment();
    let server = Server::new(None, vec![Reply::Json(200, token_json())]);
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let proxy_url = format!("http://proxy-user:{MARKER}@{}", proxy.local_addr().unwrap());
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "oauth_http_environment_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("OAUTH_HTTP_ENV_CHILD_ENDPOINT", server.endpoint(false))
        .env("http_proxy", &proxy_url)
        .env("HTTP_PROXY", &proxy_url)
        .env("https_proxy", &proxy_url)
        .env("HTTPS_PROXY", &proxy_url)
        .env("ALL_PROXY", &proxy_url)
        .env("all_proxy", &proxy_url)
        .env("NO_PROXY", "")
        .env("no_proxy", "")
        .output()
        .unwrap();
    for bytes in [&output.stdout, &output.stderr] {
        assert!(
            !String::from_utf8_lossy(bytes).contains(MARKER),
            "isolated child exposed proxy credentials"
        );
    }
    assert!(
        output.status.success(),
        "isolated Rust environment test failed"
    );
    server.wait_requests(1);
    assert_eq!(
        proxy.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    unchanged(&before);
}

#[test]
#[ignore = "only launched by the isolated proxy-environment parent test"]
fn oauth_http_environment_child() {
    let Ok(endpoint) = std::env::var("OAUTH_HTTP_ENV_CHILD_ENDPOINT") else {
        return;
    };
    let before = environment();
    let client = HttpClient::new(config(endpoint, AuthMethod::Post)).unwrap();
    assert!(client.fetch_token(flag()).unwrap().access_token.as_str() == TOKEN);
    unchanged(&before);
}
