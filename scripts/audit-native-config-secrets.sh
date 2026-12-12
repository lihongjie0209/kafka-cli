#!/usr/bin/env bash
# Regression comparison only. No credentials are printed or persisted.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
for mode in upstream patched; do
    mkdir -p "$fixture/$mode/src"
    cp "$root/tests/fixtures/kafka-jks/config_secret_probe.rs" "$fixture/$mode/src/main.rs"
    cat > "$fixture/$mode/Cargo.toml" <<TOML
[package]
name = "kafka-native-secret-probe"
version = "0.0.0"
edition = "2024"
[dependencies]
rdkafka = { version = "=0.39.0", features = ["ssl"] }
[patch.crates-io]
rdkafka-sys = { path = "$root/vendor/rdkafka-sys" }
TOML
    if [[ $mode == patched ]]; then
        printf 'rdkafka = { path = "%s/vendor/rdkafka" }\n' "$root" >> "$fixture/$mode/Cargo.toml"
    fi
    echo "VERIFY $mode rdkafka 0.39.0"
    CARGO_TARGET_DIR="${NATIVE_SECRET_AUDIT_TARGET_DIR:-$fixture/target}" \
        cargo run --manifest-path "$fixture/$mode/Cargo.toml" -- "$mode"
done
