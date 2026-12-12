//! Java-only JAAS diagnostics must never expose its embedded credentials.
use rdkafka::ClientConfig;
use std::{io::Write, process::Command};
use zeroize::Zeroize;

#[test]
fn cli_rejects_java_jaas_without_echoing_unique_credentials_on_both_paths() {
    for key in ["sasl.jaas.config", "SASL.JAAS.CONFIG"] {
        let sentinel = format!("jaas-private-{}", uuid::Uuid::new_v4());
        let jaas = format!(
            "org.apache.kafka.common.security.plain.PlainLoginModule required username=\"fixture\" password=\"{sentinel}\";"
        );
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(file, "security.protocol=SASL_PLAINTEXT\nsasl.mechanisms=PLAIN\nsasl.username=fixture\nsasl.password={sentinel}\n{key}={jaas}").unwrap();
        for args in [
            vec!["topics", "list"],
            vec![
                "configs",
                "describe",
                "--entity-type",
                "broker-loggers",
                "--entity-name",
                "1",
            ],
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
                .args([
                    "--bootstrap-server",
                    "127.0.0.1:1",
                    "--timeout-ms",
                    "100",
                    "--command-config",
                ])
                .arg(file.path())
                .args(args)
                .output()
                .unwrap();
            assert_eq!(
                output.status.code(),
                Some(2),
                "JAAS must fail as a configuration error"
            );
            for bytes in [&output.stdout, &output.stderr] {
                let text = String::from_utf8_lossy(bytes);
                assert!(
                    !text.contains(&sentinel),
                    "CLI diagnostic exposed JAAS credentials"
                );
                assert!(
                    !text.contains("PlainLoginModule"),
                    "CLI echoed Java login-module contents"
                );
            }
            assert!(String::from_utf8_lossy(&output.stderr).contains("sasl.jaas.config"));
        }
    }
}

#[test]
fn sdk_secret_debug_and_setter_errors_are_case_safe_while_explicit_values_stay_intact() {
    for key in [
        "sasl.jaas.config",
        "SASL.JAAS.CONFIG",
        "SASL.PASSWORD",
        "SSL.KEY.PEM",
        "SASL.OAUTHBEARER.CONFIG",
        "SSL.KEY.PASSWORD",
        "SASL.OAUTHBEARER.CLIENT.SECRET",
        "SASL.OAUTHBEARER.TOKEN",
        "SASL.OAUTHBEARER.TOKEN.ENDPOINT.URL",
        "SASL.OAUTHBEARER.SSL.KEY.PEM",
        "SASL.OAUTHBEARER.ASSERTION.PRIVATE.KEY.PEM",
        "SASL.OAUTHBEARER.ASSERTION.PRIVATE.KEY.PASSPHRASE",
        "VENDOR.SECRET",
    ] {
        let sentinel = format!("sdk-jaas-private-{}", uuid::Uuid::new_v4());
        let mut value = format!("PlainLoginModule required password=\"{sentinel}\";");
        let mut config = ClientConfig::new();
        config.set(key, &value);
        assert!(
            config.get(key) == Some(value.as_str()),
            "SDK get changed explicit JAAS data"
        );
        let copy = config.clone();
        assert!(
            copy.get(key) == Some(value.as_str()),
            "SDK clone changed JAAS data"
        );
        let explicit = config.config_map();
        assert!(
            explicit.get(key).copied() == Some(value.as_str()),
            "SDK config_map changed explicit JAAS data"
        );
        // This map borrows upstream-compatible values; formatting that explicit
        // view remains the caller's responsibility.
        drop(explicit);
        assert!(
            !format!("{config:?}").contains(&sentinel),
            "SDK Debug exposed JAAS credentials"
        );
        let Err(error) = config.create_native_config() else {
            panic!("native SDK unexpectedly accepted Java JAAS");
        };
        assert!(
            !error.to_string().contains(&sentinel),
            "SDK setter error exposed JAAS credentials"
        );
        config.remove(key);
        assert!(config.get(key).is_none());
        value.zeroize();
    }
}
