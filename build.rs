fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DEP_OPENSSL_VERSION_NUMBER");
    println!("cargo:rustc-check-cfg=cfg(kafka_openssl3)");
    // Public, non-secret Cargo metadata from openssl-sys. Runtime environment
    // and OpenSSL's process-wide provider configuration remain untouched.
    if std::env::var("DEP_OPENSSL_VERSION_NUMBER")
        .ok()
        .and_then(|version| u64::from_str_radix(&version, 16).ok())
        .is_some_and(|version| version >= 0x3000_0000)
    {
        println!("cargo:rustc-cfg=kafka_openssl3");
    }
    #[cfg(feature = "native-gssapi")]
    build_gss_cache_bridge();
}

#[cfg(feature = "native-gssapi")]
fn build_gss_cache_bridge() {
    println!("cargo:rerun-if-env-changed=DEP_RDKAFKA_KRB5_INCLUDE");
    println!("cargo:rerun-if-changed=src/gssapi/renew.c");
    println!("cargo:rerun-if-changed=src/gssapi/renew.h");
    let include = std::env::var_os("DEP_RDKAFKA_KRB5_INCLUDE")
        .map(std::path::PathBuf::from)
        .filter(|path| path.join("krb5.h").is_file())
        .unwrap_or_else(|| {
            panic!("native-gssapi requires headers from its selected static MIT dependency")
        });
    cc::Build::new()
        .file("src/gssapi/renew.c")
        .include(include)
        .flag_if_supported("-std=c11")
        .warnings(true)
        .extra_warnings(true)
        .compile("kafka_cli_gss_cache");
}
