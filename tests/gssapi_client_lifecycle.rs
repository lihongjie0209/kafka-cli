//! Real same-process `NativeClient` isolation. Only explicit fixture env is read.
#[cfg(feature = "native-gssapi")]
mod native {
    use rdkafka::{
        admin::{
            AdminClient, AdminOptions, ConfigResourceResult, OwnedResourceSpecifier,
            ResourceSpecifier,
        },
        client::DefaultClientContext,
        error::{KafkaResult, RDKafkaErrorCode},
    };
    use std::{
        fs::OpenOptions,
        io::Write,
        path::PathBuf,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    type Admin = AdminClient<DefaultClientContext>;

    fn property(name: &str) -> PathBuf {
        std::env::var_os(name).map_or_else(
            || panic!("required private fixture env missing"),
            PathBuf::from,
        )
    }
    fn stage(label: &str) {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(property("KAFKA_GSS_SDK_STAGE_FILE"))
            .unwrap_or_else(|_| panic!("private stage file unavailable"));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_else(|_| panic!("test clock invalid"))
            .as_millis();
        writeln!(
            file,
            "{{\"pid\":{},\"stage\":\"{}\",\"time_ms\":{now}}}",
            std::process::id(),
            label
        )
        .unwrap_or_else(|_| panic!("private stage file write failed"));
    }
    fn allowed(result: KafkaResult<Vec<ConfigResourceResult>>) {
        let rows = result.unwrap_or_else(|_| panic!("Alice DescribeConfigs top-level failure"));
        assert_eq!(rows.len(), 1, "Alice must have one resource result");
        let resource = rows
            .into_iter()
            .next()
            .unwrap()
            .unwrap_or_else(|_| panic!("Alice resource rejected"));
        assert!(
            matches!(resource.specifier, OwnedResourceSpecifier::Topic(ref topic) if topic=="gss-owned-topic")
        );
        assert!(
            resource
                .entries
                .iter()
                .any(|entry| entry.name == "cleanup.policy"),
            "Alice resource config readback missing"
        );
    }
    fn denied(result: KafkaResult<Vec<ConfigResourceResult>>) {
        let rows = result.unwrap_or_else(|_| {
            panic!("Bob must authenticate before per-resource authorization rejection")
        });
        assert!(
            matches!(
                rows.as_slice(),
                [Err(RDKafkaErrorCode::TopicAuthorizationFailed)]
            ),
            "Bob must receive exact per-topic authorization error"
        );
    }
    async fn pair(alice: &Admin, bob: &Admin) {
        let resources = [ResourceSpecifier::Topic("gss-owned-topic")];
        let options = AdminOptions::new().request_timeout(Some(Duration::from_secs(8)));
        let (first, second) = futures::future::join(
            alice.describe_configs(&resources, &options),
            bob.describe_configs(&resources, &options),
        )
        .await;
        allowed(first);
        denied(second);
    }

    #[test]
    #[ignore = "requires owned MIT KDC/Kafka and native-gssapi; run via verify_gssapi_native.py --sdk-lifecycle-only"]
    fn native_clients_preserve_credential_isolation() {
        let bootstrap = std::env::var("KAFKA_GSS_SDK_BOOTSTRAP")
            .unwrap_or_else(|_| panic!("private bootstrap missing"));
        let mut alice_config = kafka_cli::config::client_config(
            &bootstrap,
            Some(&property("KAFKA_GSS_SDK_ALICE_CONFIG")),
        )
        .unwrap_or_else(|_| panic!("Alice private config rejected"));
        let mut bob_config = kafka_cli::config::client_config(
            &bootstrap,
            Some(&property("KAFKA_GSS_SDK_BOB_CONFIG")),
        )
        .unwrap_or_else(|_| panic!("Bob private config rejected"));
        alice_config.set("client.id", format!("gss-sdk-{}-alice", std::process::id()));
        bob_config.set("client.id", format!("gss-sdk-{}-bob", std::process::id()));
        let alice: Admin = alice_config
            .create()
            .unwrap_or_else(|_| panic!("Alice NativeClient creation failed"));
        let bob: Admin = bob_config
            .create()
            .unwrap_or_else(|_| panic!("Bob NativeClient creation failed"));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap_or_else(|_| panic!("test runtime creation failed"));
        stage("pair-initial-begin");
        runtime.block_on(pair(&alice, &bob));
        stage("pair-initial-end");
        drop(alice);
        stage("alice-dropped");
        let mut fresh_config = alice_config.clone();
        fresh_config.set(
            "client.id",
            format!("gss-sdk-{}-fresh-alice", std::process::id()),
        );
        let fresh: Admin = fresh_config
            .create()
            .unwrap_or_else(|_| panic!("fresh Alice NativeClient creation failed"));
        stage("pair-fresh-begin");
        runtime.block_on(pair(&fresh, &bob));
        stage("pair-fresh-end");
        drop(fresh);
        drop(bob);
        drop(fresh_config);
        drop(alice_config);
        drop(bob_config);
        drop(runtime);
        stage("all-clients-dropped");
        println!("GSS_SDK_CLIENT_LIFECYCLE_OK");
    }
}
