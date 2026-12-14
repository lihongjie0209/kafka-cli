//! Native callback ownership tests; no Kafka/Java/HTTP oracle is required here.
use rdkafka::{
    ClientConfig,
    admin::AdminClient,
    client::{Client, ClientContext},
    config::NativeClientConfig,
    consumer::{BaseConsumer, Consumer, ConsumerContext},
    oauth::{OAuthBearerToken, OAuthTokenProvider, OAuthTokenRequest},
    producer::{BaseProducer, DeliveryResult, Producer, ProducerContext},
    types::RDKafkaType,
};
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct Context;
impl ClientContext for Context {
    fn log(&self, _: rdkafka::config::RDKafkaLogLevel, _: &str, _: &str) {}
    fn error(&self, _: rdkafka::error::KafkaError, _: &str) {}
}
impl ConsumerContext for Context {}
impl ProducerContext for Context {
    type DeliveryOpaque = ();
    fn delivery(&self, _: &DeliveryResult<'_>, (): ()) {}
}

fn token() -> OAuthBearerToken {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    OAuthBearerToken::new(
        "synthetic-provider-token",
        "synthetic-principal",
        i64::try_from(now).unwrap() + 60000,
    )
}

fn configured(provider: impl OAuthTokenProvider + 'static) -> ClientConfig {
    let mut config = ClientConfig::new();
    config
        .set("bootstrap.servers", "127.0.0.1:1")
        .set("security.protocol", "SASL_PLAINTEXT")
        .set("sasl.mechanisms", "OAUTHBEARER")
        .set("group.id", "oauth-provider-sdk")
        .set("socket.timeout.ms", "200")
        .set("socket.connection.setup.timeout.ms", "1000")
        .set("reconnect.backoff.ms", "100")
        .set("reconnect.backoff.max.ms", "100")
        .set_oauth_token_provider(provider);
    config
}

fn wait_for(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !predicate() {
        assert!(
            Instant::now() < deadline,
            "native callback did not complete its bounded test phase"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[allow(unsafe_code)] // Read-only native opaque identity check; no dereference.
fn context_unchanged(client: &Client<Context>) {
    let actual = unsafe { rdkafka_sys::rd_kafka_opaque(client.native_ptr()) };
    let expected = Arc::as_ptr(client.context()).cast_mut().cast();
    assert!(
        std::ptr::eq(actual, expected),
        "OAuth changed the original ClientContext opaque"
    );
}

#[test]
fn all_client_types_refresh_without_application_poll_and_keep_context_opaque() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let config = configured(move |_: &OAuthTokenRequest| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(token())
    });
    let admin: AdminClient<Context> = config.create_with_context(Context).unwrap();
    wait_for(|| calls.load(Ordering::SeqCst) >= 1);
    context_unchanged(admin.inner());
    drop(admin);
    let producer: BaseProducer<Context> = config.create_with_context(Context).unwrap();
    wait_for(|| calls.load(Ordering::SeqCst) >= 2);
    context_unchanged(producer.client());
    drop(producer);
    let consumer: BaseConsumer<Context> = config.create_with_context(Context).unwrap();
    wait_for(|| calls.load(Ordering::SeqCst) >= 3);
    context_unchanged(consumer.client());
}

#[test]
fn native_background_refresh_repeats_after_expiry_window_without_application_poll() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let first = Arc::new(Mutex::new(None::<Instant>));
    let scheduled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let observed = scheduled.clone();
    let mut config = configured(move |_: &OAuthTokenRequest| {
        counted.fetch_add(1, Ordering::SeqCst);
        let elapsed = {
            let mut first = first.lock().unwrap();
            first.get_or_insert_with(Instant::now).elapsed()
        };
        if elapsed >= Duration::from_secs(1) {
            observed.store(true, Ordering::Release);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        Ok(OAuthBearerToken::new(
            "synthetic-native-refresh-token",
            "fixture",
            i64::try_from(now).unwrap() + 1500,
        ))
    });
    config.set(
        "bootstrap.servers",
        listener.local_addr().unwrap().to_string(),
    );
    let admin: AdminClient<Context> = config.create_with_context(Context).unwrap();
    // No metadata request, consumer/producer poll, or application event callback.
    // This must include a subsequent scheduled refresh, not only initialization.
    wait_for(|| scheduled.load(Ordering::Acquire));
    assert!(calls.load(Ordering::SeqCst) >= 2);
    context_unchanged(admin.inner());
}

struct DropProbe(Arc<AtomicUsize>);
impl Drop for DropProbe {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn client(config: &ClientConfig, native: NativeClientConfig) -> Client<Context> {
    Client::new(config, native, RDKafkaType::RD_KAFKA_PRODUCER, Context).unwrap()
}

#[test]
fn native_duplicates_recover_owned_provider_and_have_independent_cancellation() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let probe = DropProbe(dropped.clone());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    let mut config = configured(move |request: &OAuthTokenRequest| {
        let _keep = &probe;
        seen.lock().unwrap().push(request.clone());
        Ok(token())
    });
    let first = client(&config, config.create_native_config().unwrap());
    wait_for(|| requests.lock().unwrap().len() == 1);
    // This path must recover typed owner metadata from the actual native
    // rd_kafka_conf_dup(), rather than a ClientConfig-only Arc clone.
    let native = first.duplicate_native_config();
    let second_native = native.clone();
    config.clear_oauth_token_provider();
    drop(first);
    assert_eq!(dropped.load(Ordering::SeqCst), 0);
    let second = client(&config, native);
    wait_for(|| requests.lock().unwrap().len() == 2);
    let third = client(&config, second_native);
    wait_for(|| requests.lock().unwrap().len() == 3);
    context_unchanged(&second);
    context_unchanged(&third);
    drop(second);
    let flags = requests.lock().unwrap();
    assert!(flags[0].is_cancelled());
    assert!(flags[1].is_cancelled());
    assert!(
        !flags[2].is_cancelled(),
        "one client cancelled its native duplicate"
    );
    drop(flags);
    drop(third);
    wait_for(|| dropped.load(Ordering::SeqCst) == 1);
}

#[test]
fn separate_clients_keep_provider_credentials_and_failure_cancellation_isolated() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let first_calls = calls.clone();
    let first = configured(move |request: &OAuthTokenRequest| {
        first_calls.lock().unwrap().push((1, request.clone()));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        Ok(OAuthBearerToken::new(
            "credential-for-first-client",
            "first",
            i64::try_from(now).unwrap() + 60000,
        ))
    });
    let second_calls = calls.clone();
    let second = configured(move |request: &OAuthTokenRequest| {
        second_calls.lock().unwrap().push((2, request.clone()));
        Err("PRIVATE-PROVIDER-FAILURE".into())
    });
    let first = client(&first, first.create_native_config().unwrap());
    let second = client(&second, second.create_native_config().unwrap());
    wait_for(|| {
        let calls = calls.lock().unwrap();
        calls.iter().any(|(id, _)| *id == 1) && calls.iter().any(|(id, _)| *id == 2)
    });
    drop(second);
    let states = calls.lock().unwrap();
    assert!(
        states
            .iter()
            .filter(|(id, _)| *id == 2)
            .all(|(_, request)| request.is_cancelled())
    );
    assert!(
        states
            .iter()
            .filter(|(id, _)| *id == 1)
            .all(|(_, request)| !request.is_cancelled())
    );
    drop(states);
    context_unchanged(&first);
    drop(first);
}

#[test]
fn replacing_provider_and_failed_native_construction_release_owners() {
    let first_drop = Arc::new(AtomicUsize::new(0));
    let first_probe = DropProbe(first_drop.clone());
    let mut config = configured(move |_: &OAuthTokenRequest| {
        let _keep = &first_probe;
        Ok(token())
    });
    let second_drop = Arc::new(AtomicUsize::new(0));
    let second_probe = DropProbe(second_drop.clone());
    config.set_oauth_token_provider(move |_: &OAuthTokenRequest| {
        let _keep = &second_probe;
        Ok(token())
    });
    assert_eq!(first_drop.load(Ordering::SeqCst), 1);
    config
        .set("security.protocol", "SASL_SSL")
        .set("ssl.ca.location", "/nonexistent/oauth-provider-sdk-ca.pem");
    let result = Client::new(
        &config,
        config.create_native_config().unwrap(),
        RDKafkaType::RD_KAFKA_PRODUCER,
        Context,
    );
    assert!(
        result.is_err(),
        "missing CA unexpectedly created a native client"
    );
    drop(result);
    config.clear_oauth_token_provider();
    drop(config);
    wait_for(|| second_drop.load(Ordering::SeqCst) == 1);
}

#[derive(Default)]
struct Gate {
    entered: Mutex<Option<OAuthTokenRequest>>,
    release: Mutex<bool>,
    wake: Condvar,
}
impl Gate {
    fn release(&self) {
        *self.release.lock().unwrap() = true;
        self.wake.notify_all();
    }
}
struct ReleaseOnDrop(Arc<Gate>);
impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[test]
fn native_destroy_waits_for_inflight_callback_before_releasing_provider() {
    let gate = Arc::new(Gate::default());
    let worker_gate = gate.clone();
    let dropped = Arc::new(AtomicUsize::new(0));
    let probe = DropProbe(dropped.clone());
    let mut config = configured(move |request: &OAuthTokenRequest| {
        let _keep = &probe;
        *worker_gate.entered.lock().unwrap() = Some(request.clone());
        let mut release = worker_gate.release.lock().unwrap();
        while !*release {
            release = worker_gate.wake.wait(release).unwrap();
        }
        drop(release);
        Err("synthetic callback failure; must not be formatted".into())
    });
    let native = client(&config, config.create_native_config().unwrap());
    let _release_on_failure = ReleaseOnDrop(gate.clone());
    wait_for(|| gate.entered.lock().unwrap().is_some());
    config.clear_oauth_token_provider();
    drop(config);
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        drop(native);
        done_tx.send(()).unwrap();
    });
    wait_for(|| {
        gate.entered
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .is_cancelled()
    });
    assert!(
        done_rx.try_recv().is_err(),
        "native destroy returned while callback still ran"
    );
    assert_eq!(dropped.load(Ordering::SeqCst), 0);
    gate.release();
    done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    worker.join().unwrap();
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
}
