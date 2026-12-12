#!/usr/bin/env bash
# Compose real SCRAM delegation tokens with mandatory client certificates.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
exec bash "$root/scripts/test-token-auth.sh" "${1:?usage: test-token-mtls.sh KAFKA_BINARY}" --mtls
