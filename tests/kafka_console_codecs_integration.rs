//! Real console key/value/header deserialization through the executable.
use std::{
    process::{Command, Output},
    time::Duration,
};

use rdkafka::{
    ClientConfig,
    message::{Header, OwnedHeaders},
    producer::{FutureProducer, FutureRecord},
};
use testcontainers::{core::ImageExt, runners::SyncRunner};
use testcontainers_modules::kafka::apache;

fn cli(bootstrap: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kafka"))
        .args(["--bootstrap-server", bootstrap, "--timeout-ms", "15000"])
        .args(args)
        .output()
        .expect("run native console")
}

#[test]
#[ignore = "requires Docker with apache/kafka:4.3.1"]
fn scalar_key_encoded_value_and_header_reach_real_console() {
    let broker = apache::Kafka::default()
        .with_jvm_image()
        .with_tag("4.3.1")
        .with_env_var("KAFKA_HEAP_OPTS", "-Xms128m -Xmx384m")
        .with_env_var("KAFKA_OPTS", "-XX:ActiveProcessorCount=2")
        .start()
        .expect("start broker");
    let bootstrap = format!(
        "127.0.0.1:{}",
        broker.get_host_port_ipv4(apache::KAFKA_PORT).unwrap()
    );
    let output = cli(
        &bootstrap,
        &[
            "topics",
            "create",
            "--topic",
            "console-codecs",
            "--partitions",
            "1",
            "--replication-factor",
            "1",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let producer: FutureProducer = ClientConfig::new()
            .set("bootstrap.servers", &bootstrap)
            .set("message.timeout.ms", "15000")
            .set("acks", "all")
            .create()
            .unwrap();
        let key = 42_i32.to_be_bytes();
        let value = [0x2d_u8, 0x4e];
        let counter = (-2_i64).to_be_bytes();
        producer
            .send(
                FutureRecord::to("console-codecs")
                    .partition(0)
                    .key(key.as_slice())
                    .payload(value.as_slice())
                    .headers(OwnedHeaders::new().insert(Header {
                        key: "counter",
                        value: Some(counter.as_slice()),
                    })),
                Duration::from_secs(15),
            )
            .await
            .expect("produce typed record");
        producer
            .send(
                FutureRecord::to("console-codecs")
                    .partition(0)
                    .key(b"x".as_slice())
                    .payload(b"invalid-key".as_slice()),
                Duration::from_secs(15),
            )
            .await
            .expect("produce invalid-width record");
    });
    let args = [
        "consume",
        "--topic",
        "console-codecs",
        "--partition",
        "0",
        "--offset",
        "0",
        "--max-messages",
        "1",
        "--key-deserializer",
        "org.apache.kafka.common.serialization.IntegerDeserializer",
        "--value-deserializer",
        "org.apache.kafka.common.serialization.StringDeserializer",
        "--formatter-property",
        "print.key=true",
        "--formatter-property",
        "print.headers=true",
        "--formatter-property",
        "headers.deserializer=org.apache.kafka.common.serialization.LongDeserializer",
        "--formatter-property",
        "value.deserializer.deserializer.encoding=UTF-16LE",
    ];
    let output = cli(&bootstrap, &args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, "counter:-2\t42\t中\n".as_bytes());
    let output = cli(
        &bootstrap,
        &[
            "consume",
            "--topic",
            "console-codecs",
            "--partition",
            "0",
            "--offset",
            "1",
            "--max-messages",
            "1",
            "--key-deserializer",
            "org.apache.kafka.common.serialization.IntegerDeserializer",
            "--formatter-property",
            "print.key=true",
        ],
    );
    assert!(
        !output.status.success(),
        "invalid key width must not silently pass"
    );
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("exactly 4 bytes"));
    let output = cli(
        &bootstrap,
        &[
            "consume",
            "--topic",
            "console-codecs",
            "--partition",
            "0",
            "--offset",
            "1",
            "--max-messages",
            "1",
            "--key-deserializer",
            "org.apache.kafka.common.serialization.IntegerDeserializer",
            "--formatter-property",
            "print.key=true",
            "--skip-message-on-error",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("skipping this message"));
}
