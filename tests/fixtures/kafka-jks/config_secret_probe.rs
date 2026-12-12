// Standalone upstream/patched comparison. Reports booleans, never secret values.
use rdkafka::config::ClientConfig;
fn main() {
    let upstream = std::env::args().nth(1).as_deref() == Some("upstream");
    for key in [
        "ssl.key.pem",
        "ssl.keystore.password",
        "ssl.truststore.password",
        "ssl.key.password",
        "sasl.password",
    ] {
        let marker = "SYNTHETIC-SECRET-MARKER";
        let mut config = ClientConfig::new();
        config.set(key, marker);
        let debug_leak = format!("{config:?}").contains(marker);
        let map_leak = format!("{:?}", config.config_map()).contains(marker);
        config.set(key, format!("{marker}\0invalid"));
        let error = config
            .create_native_config()
            .err()
            .expect("invalid CString");
        let error_leak = format!("{error:?}").contains(marker);
        assert_eq!(debug_leak, upstream && key == "ssl.key.pem");
        assert_eq!(map_leak, key == "ssl.key.pem");
        // Upstream KafkaError already masks NUL's Display/Debug. Preserve that
        // error variant; the native setter failure is a separate leak below.
        assert!(!error_leak);
        println!(
            "{key}: Debug_leak={debug_leak} config_map_leak={map_leak} NUL_error_Debug_leak={error_leak}"
        );
    }
    let mut config = ClientConfig::new();
    config.set("ssl.truststore.password", "SYNTHETIC-STORE-MARKER");
    let error = config
        .create_native_config()
        .err()
        .expect("unknown native property");
    let leak = format!("{error:?} {error}").contains("SYNTHETIC-STORE-MARKER");
    assert_eq!(leak, upstream);
    println!("native setter error leak={leak}");
}
