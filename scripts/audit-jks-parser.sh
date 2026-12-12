#!/usr/bin/env bash
# Isolated audit reproducer, never linked into the CLI or its dependency graph.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
mkdir "$fixture/src"
cat > "$fixture/Cargo.toml" <<'TOML'
[package]
name = "kafka-jks-audit"
version = "0.0.0"
edition = "2024"

[dependencies]
jks = { version = "=0.3.3", default-features = false }
sha1 = "0.10"
TOML
cp "$root/tests/fixtures/jks-audit/malformed_key.rs" "$fixture/src/main.rs"
CARGO_TARGET_DIR="${JKS_AUDIT_TARGET_DIR:-$fixture/target}" cargo run --manifest-path "$fixture/Cargo.toml"
cargo tree --manifest-path "$fixture/Cargo.toml" --edges normal
