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
    if [[ "$result" -ne 0 ]]; then
        "${compose[@]}" logs --no-color >&2
        echo "Failed fixture evidence retained: $fixture_dir" >&2
    fi
    "${compose[@]}" down --volumes --remove-orphans
    if [[ "$result" -eq 0 && "${KAFKA_TEST_KEEP_EVIDENCE:-0}" != 1 ]]; then
        rm -rf -- "$fixture_dir"
    else
        echo "Fixture evidence: $fixture_dir" >&2
    fi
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
wait_for '.data | length == 3' cluster list-endpoints
cli api-versions --broker 1 | jq -e '.data | length > 0 and all(.[]; .broker == 1)' >/dev/null
if cli api-versions --broker 999 > "$fixture_dir/missing-broker.json" 2>&1; then
    echo 'Explicit missing broker incorrectly returned success.' >&2
    exit 1
fi
grep -q 'broker 999' "$fixture_dir/missing-broker.json"
if [[ "${KAFKA_TEST_UNCLEAN_ONLY:-0}" != 1 ]]; then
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
fi

# Keep controller3 alive while broker2 is stale and broker1 disappears. A clean
# election must not promote the stale replica; explicit unclean election may.
cli topics create --topic unclean-proof --replica-assignment '1:2' \
    --config unclean.leader.election.enable=false >/dev/null
wait_for '.data | length == 1 and all(.[]; .leader == 1 and (.isr | length) == 2)' topics describe --topic unclean-proof
printf 'retained-before-loss\n' | cli produce --topic unclean-proof --sync --command-property acks=all >/dev/null
wait_for '.data | length == 1 and all(.[]; (.isr | length) == 2)' topics describe --topic unclean-proof
"${compose[@]}" stop broker2
wait_for '.data | length == 1 and all(.[]; .isr == [1])' topics describe --topic unclean-proof
printf 'lost-on-stale-replica\n' | cli produce --topic unclean-proof --sync >/dev/null
cli offsets --topic unclean-proof --time latest > "$fixture_dir/unclean-before-offset.json"
jq -e '.data | length == 1 and .[0].offset == 2' "$fixture_dir/unclean-before-offset.json" >/dev/null
"${compose[@]}" stop broker1
"${compose[@]}" start broker2
wait_for '.data | length == 1 and all(.[]; .leader == -1)' topics describe --topic unclean-proof
wait_for '.data | any(.[]; .id == 2 and .fenced == false)' cluster list-endpoints
"$binary" --bootstrap-server 127.0.0.1:39092 --timeout-ms 30000 --output json \
    leader-election --election-type unclean --topic unclean-proof --partition 0 --execute \
    > "$fixture_dir/unclean-election.json" || { cat "$fixture_dir/unclean-election.json" >&2; exit 1; }
jq -e '.errors == []' "$fixture_dir/unclean-election.json" >/dev/null
wait_for '.data | length == 1 and all(.[]; .leader == 2 and .isr == [2])' topics describe --topic unclean-proof
cli topics describe --topic unclean-proof > "$fixture_dir/unclean-after.json"
cli offsets --topic unclean-proof --time latest > "$fixture_dir/unclean-offset.json"
jq -e '.data | length == 1 and .[0].offset == 1' "$fixture_dir/unclean-offset.json" >/dev/null
echo 'Explicit unclean election promoted a real out-of-ISR replica; acknowledged data loss is possible.'
