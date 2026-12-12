#!/bin/bash
# Exercise replica loss and recovery against three actual Kafka nodes.
set -euo pipefail
binary=$(realpath "${1:?usage: test-multi-broker.sh KAFKA_BINARY}")
root=$(cd "$(dirname "$0")/.." && pwd)
project="kafka-cli-multi-$$"
compose=(docker compose --project-name "$project" --file "$root/tests/fixtures/kafka-multi/compose.yml")
cleanup() {
    result=$?
    if [[ "$result" -ne 0 ]]; then "${compose[@]}" logs --no-color >&2; fi
    "${compose[@]}" down --volumes --remove-orphans
    exit "$result"
}
trap cleanup EXIT
timeout 300 "${compose[@]}" pull
"${compose[@]}" up --detach --pull never
cli() {
    "$binary" --bootstrap-server 127.0.0.1:19092,127.0.0.1:29092,127.0.0.1:39092 --timeout-ms 5000 --output json "$@"
}
wait_for() {
    local predicate=$1
    shift
    local output=''
    for ((attempt=0; attempt<90; attempt++)); do
        if output=$(cli "$@" 2>/dev/null) && jq --exit-status "$predicate" <<<"$output" >/dev/null; then
            return 0
        fi
        sleep 2
    done
    echo "Timed out: $*; last response: $output" >&2
    return 1
}
wait_for '.errors == []' topics list
cli topics create --topic replica-recovery --replica-assignment '1:2:3' >/dev/null
wait_for '.data | length == 1 and all(.[]; (.isr | length) == 3)' topics describe --topic replica-recovery
"${compose[@]}" stop broker3
wait_for '.data | length == 1 and all(.[]; (.replicas | length) == 3 and (.isr | length) == 2 and (.isr | index(3)) == null)' topics describe --topic replica-recovery --under-replicated-partitions
"${compose[@]}" start broker3
wait_for '.data | length == 1 and all(.[]; (.isr | length) == 3)' topics describe --topic replica-recovery
wait_for '.data | length == 0' topics describe --topic replica-recovery --under-replicated-partitions
echo 'Three-broker replica loss, filtering, and ISR recovery passed.'
