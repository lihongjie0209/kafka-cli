//! Invoked only by the owned OAuth fixture, with its private evidence directory
//! as cwd. No credential environment variables or external runtime helpers.
use kafka_cli::config::{client_config, protocol_admin};
use rdkafka::admin::{AdminClient, AdminOptions, NewTopic, TopicReplication};
use rdkafka::client::ClientContext;
use rdkafka::config::RDKafkaLogLevel;
use rdkafka::error::KafkaError;
use rdkafka::producer::{FutureProducer, FutureRecord};
use serde::Deserialize;
use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct DiagnosticContext;
impl ClientContext for DiagnosticContext {
    fn log(&self, _: RDKafkaLogLevel, facility: &str, message: &str) {
        // Only emit fixed stage labels, never native text or provider data.
        let stage = match facility {
            "REAUTH" => Some("reauth-requested"),
            "STATE" if message.contains(" -> REAUTH") => Some("reauth-start"),
            "STATE" if message.contains(" -> UP") => Some("connection-up"),
            "STATE" if message.contains(" -> DOWN") => Some("connection-down"),
            "AUTHFAIL" => Some("authentication-failed"),
            "OAUTHBEARER" if message.contains("authentication successful") => {
                Some("authentication-accepted")
            }
            "OAUTHBEARER" if message.contains("authentication failed") => {
                Some("authentication-rejected")
            }
            _ => None,
        };
        if let Some(stage) = stage {
            eprintln!("native session stage: {stage}");
        }
    }
    fn error(&self, error: KafkaError, _: &str) {
        report_error("client-event", &error);
    }
}
type NativeAdmin = AdminClient<DiagnosticContext>;

fn report_error(operation: &str, error: &KafkaError) {
    match error {
        KafkaError::AdminOp(code) => eprintln!("native {operation}: admin {code:?}"),
        KafkaError::AdminOpCreation(_) => eprintln!("native {operation}: admin-creation"),
        KafkaError::Canceled => eprintln!("native {operation}: canceled"),
        _ => eprintln!("native {operation}: {:?}", error.rdkafka_error_code()),
    }
}

async fn delivery(producer: &FutureProducer<DiagnosticContext>, phase: &str) -> bool {
    let result = producer
        .send(
            FutureRecord::to("oauth-refresh-healthy-native")
                .payload("synthetic-refresh-probe")
                .key("probe"),
            Duration::from_secs(1),
        )
        .await;
    match result {
        Ok(_) => {
            eprintln!("native delivery {phase}: accepted");
            true
        }
        Err((error, _)) => {
            report_error(phase, &error);
            false
        }
    }
}

#[derive(Deserialize)]
struct Info {
    bootstrap: String,
    native: PathBuf,
    protocol: PathBuf,
    events: PathBuf,
    control: PathBuf,
    broker_events: PathBuf,
}
#[derive(Deserialize)]
struct Event {
    path: String,
    authorized: bool,
    unix_ms: u64,
}
fn epoch_ms() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}
fn events(path: &std::path::Path) -> Vec<Event> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}
fn broker_accepted_updated_tokens(path: &std::path::Path, roles: &[&str]) -> bool {
    let log = std::fs::read_to_string(path).unwrap_or_default();
    roles.iter().all(|role| {
        let mut starts = log
            .lines()
            .filter(|line| {
                line.starts_with("OAUTH_FIXTURE validator-accepted ")
                    && line.ends_with(&format!("role={role}"))
            })
            .filter_map(|line| {
                line.split_whitespace()
                    .find_map(|field| field.strip_prefix("start=")?.parse::<u64>().ok())
            });
        starts
            .next()
            .is_some_and(|first| starts.any(|start| start > first + 1000))
    })
}
async fn wait_for_broker_tokens(info: &Info, roles: &[&str]) {
    tokio::time::timeout(Duration::from_secs(12), async {
        while !broker_accepted_updated_tokens(&info.broker_events, roles) {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("official broker validator must accept updated tokens");
}
async fn native_topic(client: &NativeAdmin, name: &str) -> bool {
    let options = AdminOptions::new().request_timeout(Some(Duration::from_secs(5)));
    let result = tokio::time::timeout(
        Duration::from_secs(8),
        client.create_topics(
            &[NewTopic::new(name, 1, TopicReplication::Fixed(1))],
            &options,
        ),
    )
    .await;
    match result {
        Ok(Ok(items)) => {
            for item in &items {
                if let Err((_, code)) = item {
                    eprintln!("native fixture operation {name}: {code:?}");
                }
            }
            items.len() == 1 && items.iter().all(std::result::Result::is_ok)
        }
        Ok(Err(error)) => {
            report_error(name, &error);
            false
        }
        Err(_) => {
            eprintln!("native fixture operation {name}: outer deadline");
            false
        }
    }
}
async fn protocol_topic(client: &krafka::admin::AdminClient, name: &str) -> bool {
    let result = tokio::time::timeout(
        Duration::from_secs(8),
        client.create_topics(
            vec![krafka::admin::NewTopic::new(name, 1, 1).unwrap()],
            Duration::from_secs(5),
            false,
        ),
    )
    .await;
    matches!(result, Ok(Ok(items)) if items.len() == 1 && items.iter().all(|item| item.error.is_none()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires verify_oauth_native.py owned short-session broker and issuer"]
async fn real_broker_refresh_failure_expiry_and_shutdown_are_not_fake_success() {
    let info: Info =
        serde_json::from_slice(&std::fs::read("oauth-refresh-info.json").unwrap()).unwrap();
    let native: NativeAdmin = client_config(&info.bootstrap, Some(&info.native))
        .unwrap()
        .set("debug", "broker,security")
        .set_log_level(RDKafkaLogLevel::Debug)
        .create_with_context(DiagnosticContext)
        .unwrap();
    let protocol = protocol_admin(
        &info.bootstrap,
        Duration::from_secs(5),
        Some(&info.protocol),
    )
    .await
    .unwrap();
    assert!(native_topic(&native, "oauth-refresh-healthy-native").await);
    assert!(protocol_topic(&protocol, "oauth-refresh-healthy-protocol").await);
    let producer: FutureProducer<DiagnosticContext> =
        client_config(&info.bootstrap, Some(&info.native))
            .unwrap()
            .set("debug", "broker,security")
            .set_log_level(RDKafkaLogLevel::Debug)
            .set("message.timeout.ms", "5000")
            .create_with_context(DiagnosticContext)
            .unwrap();
    assert!(delivery(&producer, "healthy-before").await);
    let after = epoch_ms() + 1000;
    // Neither client performs application operations during this interval.
    tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            let observed = events(&info.events);
            if ["/refresh-native", "/refresh-protocol"].iter().all(|path| {
                observed
                    .iter()
                    .any(|event| event.path == *path && event.authorized && event.unix_ms >= after)
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("both SDKs must fetch fresh HTTP credentials without application polling");
    wait_for_broker_tokens(&info, &["native"]).await;
    let delivered = delivery(&producer, "healthy-after").await;
    let administered = native_topic(&native, "oauth-refresh-after-native").await;
    assert!(delivered && administered);
    assert!(protocol_topic(&protocol, "oauth-refresh-after-protocol").await);
    // The Rust protocol SDK reconnects/reauthenticates when an operation uses
    // its idle connection; background HTTP refresh alone does not send SASL.
    wait_for_broker_tokens(&info, &["native", "protocol"]).await;
    std::fs::write(&info.control, b"deny").unwrap();
    // The broker has zero JWT clock skew and five-second maximum sessions. All
    // credentials already returned by the 32-second issuer must now expire.
    tokio::time::sleep(Duration::from_millis(33200)).await;
    assert!(!delivery(&producer, "expired-refresh-rejected").await);
    assert!(!native_topic(&native, "oauth-refresh-rejected-native").await);
    assert!(!protocol_topic(&protocol, "oauth-refresh-rejected-protocol").await);
    let observed = events(&info.events);
    assert!(["/refresh-native", "/refresh-protocol"].iter().all(|path| {
        observed
            .iter()
            .any(|event| event.path == *path && !event.authorized)
    }));
    protocol.close().await;
    drop(protocol);
    drop(native);
    drop(producer);
    tokio::time::sleep(Duration::from_millis(250)).await;
    let stopped = events(&info.events).len();
    tokio::time::sleep(Duration::from_millis(1250)).await;
    assert_eq!(
        events(&info.events).len(),
        stopped,
        "closed clients kept issuing refresh requests"
    );
    std::fs::remove_file(&info.control).unwrap();
    let native: NativeAdmin = client_config(&info.bootstrap, Some(&info.native))
        .unwrap()
        .create_with_context(DiagnosticContext)
        .unwrap();
    let protocol = protocol_admin(
        &info.bootstrap,
        Duration::from_secs(5),
        Some(&info.protocol),
    )
    .await
    .unwrap();
    assert!(native_topic(&native, "oauth-refresh-recovered-native").await);
    assert!(protocol_topic(&protocol, "oauth-refresh-recovered-protocol").await);
    protocol.close().await;
    drop(protocol);
    drop(native);
    std::fs::write(
        "oauth-refresh-readback.json",
        serde_json::to_vec_pretty(&serde_json::json!({
            "native": {"successful_writes": 3, "expired_refresh_failure_rejected": 1},
            "protocol": {"successful_writes": 3, "expired_refresh_failure_rejected": 1},
            "background_http_without_application_poll": true,
            "shutdown_stopped_http": true,
        }))
        .unwrap(),
    )
    .unwrap();
}
