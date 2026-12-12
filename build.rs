fn main() {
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
}
