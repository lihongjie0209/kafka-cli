#!/bin/bash
# Exercise replica loss and recovery against three actual Kafka nodes.
set -euo pipefail
binary=$(realpath "${1:?usage: test-multi-broker.sh KAFKA_BINARY}")
root=$(cd "$(dirname "$0")/.." && pwd)
project="kafka-cli-multi-$$"
compose=(docker compose --project-name "$project" --file "$root/tests/fixtures/kafka-multi/compose.yml")
fixture_dir=$(mktemp -d)
cleanup() {
    result=$?
    if [[ "$result" -ne 0 ]]; then "${compose[@]}" logs --no-color >&2; fi
    "${compose[@]}" down --volumes --remove-orphans
    rm -rf -- "$fixture_dir"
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
cli topics create --topic migration --replica-assignment '1:2' >/dev/null
wait_for '.data | length == 1 and all(.[]; (.isr | length) == 2)' topics describe --topic migration
printf '%s\n' '{"version":1,"partitions":[{"topic":"migration","partition":0,"replicas":[2,3]}]}' > "$fixture_dir/reassign.json"
cli reassign execute --reassignment-json-file "$fixture_dir/reassign.json" --disallow-replication-factor-change --throttle 1048576 --execute >/dev/null
wait_for '.data | length == 1 and all(.[]; .replicas == [2,3] and (.isr | sort) == [2,3])' topics describe --topic migration
cli reassign verify --reassignment-json-file "$fixture_dir/reassign.json" --preserve-throttles >/dev/null
cli configs describe --entity-type topics --entity-name migration | jq -e 'tostring | contains("leader.replication.throttled.replicas")' >/dev/null
cli reassign verify --reassignment-json-file "$fixture_dir/reassign.json" >/dev/null
wait_for 'tostring | contains("leader.replication.throttled.replicas") | not' configs describe --entity-type topics --entity-name migration
for broker_id in 1 2 3; do
    wait_for 'tostring | contains("leader.replication.throttled.rate") | not' configs describe --entity-type brokers --entity-name "$broker_id"
done
cli leader-election --election-type preferred --topic migration --partition 0 --execute >/dev/null
wait_for '.data | length == 1 and all(.[]; .leader == 2 and (.isr | length) == 2)' topics describe --topic migration
echo 'Replica migration, throttle preservation/cleanup, and preferred election passed.'
printf 'replica-check-1\nreplica-check-2\n' | cli produce --topic migration --sync >/dev/null
verification_status=0
timeout --signal=INT --kill-after=5 15 "$binary" \
    --bootstrap-server 127.0.0.1:19092,127.0.0.1:29092,127.0.0.1:39092 \
    --timeout-ms 5000 replica-verification --topics-include migration \
    --time -2 --report-interval-ms 1000 \
    > "$fixture_dir/verification.log" 2>&1 || verification_status=$?
if [[ "$verification_status" -ne 0 && "$verification_status" -ne 124 ]]; then
    cat "$fixture_dir/verification.log" >&2
    exit "$verification_status"
fi
grep -q 'verification process is started' "$fixture_dir/verification.log"
grep -q 'max lag is 0' "$fixture_dir/verification.log"
if grep -Eq 'unmatched checksum|doesn.t match' "$fixture_dir/verification.log"; then
    cat "$fixture_dir/verification.log" >&2
    exit 1
fi
echo 'Replica verification fetched actual RF=2 records and reported zero lag.'
