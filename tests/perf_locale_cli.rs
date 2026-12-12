//! Native CLI routing and pre-connect validation for explicit date locale options.
use std::process::Command;

#[test]
fn zero_record_classic_perf_formats_selected_locale_without_helpers_or_broker() {
    for locale in ["fr-FR", "ar-EG", "th-TH", "ja-JP-u-ca-japanese"] {
        let before = chrono::Utc::now().timestamp_millis();
        let result = Command::new(env!("CARGO_BIN_EXE_kafka"))
            .env("PATH", "")
            .args([
                "-b",
                "127.0.0.1:1",
                "consumer-perf-test",
                "--topic",
                "no-network-proof",
                "--num-records",
                "0",
                "--timeout",
                "0",
                "--date-format",
                "'date='G yyyy MMMM",
                "--date-locale",
                locale,
                "--date-timezone",
                "UTC",
            ])
            .output()
            .expect("native performance command");
        let after = chrono::Utc::now().timestamp_millis();
        assert!(
            result.status.success(),
            "{locale}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stdout = String::from_utf8(result.stdout).unwrap();
        let expected = [before, after].map(|timestamp| {
            kafka_cli::perf_date::format_with_locale(timestamp, "'date='G yyyy MMMM", locale, "UTC")
                .unwrap()
        });
        assert!(
            expected.iter().any(|value| stdout.contains(value)),
            "{locale}: {stdout}"
        );
    }
}

#[test]
fn both_perf_routes_validate_timezone_before_attempting_a_broker_connection() {
    for route in ["consumer-perf-test", "share-consumer-perf-test"] {
        let output = Command::new(env!("CARGO_BIN_EXE_kafka"))
            .env("PATH", "")
            .args([
                "-b",
                "127.0.0.1:1",
                route,
                "--topic",
                "no-network-proof",
                "--num-records",
                "0",
                "--date-locale",
                "ru-RU",
                "--date-timezone",
                "Not/A/Timezone",
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("unknown date timezone"), "{route}: {error}");
        assert!(
            !error.contains("BrokerTransportFailure"),
            "{route}: {error}"
        );
    }
}
