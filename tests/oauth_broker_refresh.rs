//! Invoked only by the owned OAuth fixture, with its private evidence directory
//! as cwd. No credential environment variables or external runtime helpers.
use kafka_cli::config::{client_config, protocol_admin};
use rdkafka::admin::{AdminClient, AdminOptions, NewTopic, TopicReplication};
use rdkafka::client::DefaultClientContext;
use serde::Deserialize;
use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

type NativeAdmin = AdminClient<DefaultClientContext>;

#[derive(Deserialize)]
struct Info {
    bootstrap: String,
    native: PathBuf,
    protocol: PathBuf,
    events: PathBuf,
    control: PathBuf,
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
    matches!(result, Ok(Ok(items)) if items.len() == 1 && items.iter().all(std::result::Result::is_ok))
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
        .create()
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
    assert!(native_topic(&native, "oauth-refresh-after-native").await);
    assert!(protocol_topic(&protocol, "oauth-refresh-after-protocol").await);
    std::fs::write(&info.control, b"deny").unwrap();
    // The broker has zero JWT clock skew and one-second maximum sessions. All
    // credentials already returned by the 32-second issuer must now expire.
    tokio::time::sleep(Duration::from_millis(33200)).await;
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
        .create()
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
