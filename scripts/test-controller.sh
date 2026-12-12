#!/bin/bash
# Linux/WSL host networking keeps advertised controller endpoints reachable by
# both the native CLI and every controller. No broker process is started.
set -euo pipefail
binary=$(realpath "${1:?usage: test-controller.sh KAFKA_BINARY}")
root=$(cd "$(dirname "$0")/.." && pwd)
project="kafka-cli-controller-$$"
compose=(docker compose --project-name "$project" --file "$root/tests/fixtures/kafka-controller/compose.yml")
fixture_dir=$(mktemp -d)
cleanup() {
    result=$?
    if [[ "$result" -ne 0 ]]; then "${compose[@]}" --profile auth logs --no-color >&2; fi
    "${compose[@]}" --profile auth down --volumes --remove-orphans
    rm -rf -- "$fixture_dir"
    exit "$result"
}
trap cleanup EXIT
"${compose[@]}" up --detach
cli() {
    "$binary" --timeout-ms 5000 --output json "$@"
}
quorum() {
    cli metadata-quorum --bootstrap-controller 127.0.0.1:19193,127.0.0.1:19293,127.0.0.1:19393 "$@"
}
wait_members() {
    local expected=$1 output=''
    for ((attempt=0; attempt<90; attempt++)); do
        if output=$(quorum describe --replication 2>/dev/null) &&
            jq -e --argjson expected "$expected" '[.data[] | select(.status == "Leader" or .status == "Follower") | .node_id] | sort == $expected' <<<"$output" >/dev/null; then
            printf '%s\n' "$output"
            return 0
        fi
        sleep 2
    done
    echo "Timed out waiting for voters $expected; last response: $output" >&2
    return 1
}
wait_members '[1,2,3]'
quorum describe --status
cli cluster --bootstrap-controller 127.0.0.1:19193 cluster-id
cli cluster --bootstrap-controller 127.0.0.1:19293 list-endpoints | jq -e '.data | length == 4 and all(.[]; .endpoint_type == "controller")'
cli features --bootstrap-controller 127.0.0.1:19393 describe
cli features --bootstrap-controller 127.0.0.1:19293 describe --node-id 3
cli features --bootstrap-controller 127.0.0.1:19393 upgrade --feature kraft.version=1 --dry-run
cli configs --bootstrap-controller 127.0.0.1:19293 alter --entity-type brokers --entity-default --add-config background.threads=11 --execute
cli configs --bootstrap-controller 127.0.0.1:19393 describe --entity-type brokers --entity-default | jq -e 'any(.data[]; .name == "background.threads" and .value == "11")'
cli configs --bootstrap-controller 127.0.0.1:19293 alter --entity-type clients --entity-name controller-quota --add-config producer_byte_rate=1024 --execute
if cli configs --bootstrap-controller 127.0.0.1:19193 describe --entity-type clients --entity-name controller-quota > "$fixture_dir/quota.out" 2> "$fixture_dir/quota.err"; then
    echo 'Controller quota reads must not claim support for unadvertised API48' >&2
    exit 1
fi
rg -q 'does not advertise DescribeClientQuotas' "$fixture_dir/quota.err"
cli reassign --bootstrap-controller 127.0.0.1:19193 list | jq -e '.data == []'
mkdir "$fixture_dir/metadata"
"${compose[@]}" cp controller4:/tmp/controller-data/meta.properties "$fixture_dir/metadata/meta.properties"
directory_id=$(sed -n 's/^directory.id=//p' "$fixture_dir/metadata/meta.properties")
printf '%s\n' 'node.id=4' 'process.roles=controller' \
    "metadata.log.dir=$fixture_dir/metadata" 'controller.listener.names=CONTROLLER' \
    'listeners=CONTROLLER://127.0.0.1:19493' > "$fixture_dir/controller4.properties"
cli --command-config "$fixture_dir/controller4.properties" metadata-quorum --bootstrap-controller 127.0.0.1:19293 add-controller --dry-run
wait_members '[1,2,3]'
cli --command-config "$fixture_dir/controller4.properties" metadata-quorum --bootstrap-controller 127.0.0.1:19293 add-controller
wait_members '[1,2,3,4]'
quorum remove-controller --controller-id 4 --controller-directory-id "$directory_id"
wait_members '[1,2,3]'
# This listener would close Metadata requests. Assert our run never sent one.
"${compose[@]}" logs --no-color > "$fixture_dir/controllers.log"
if rg -q 'disabled api with key 3 \(Metadata\)' "$fixture_dir/controllers.log"; then
    echo 'Unexpected broker Metadata request on a controller listener' >&2
    exit 1
fi
echo 'Pure controller bootstrap and dynamic voter add/remove passed.'
# Broker starts only after the pure-controller acceptance checks above.
"${compose[@]}" --profile auth up --detach broker5 broker6
scram() {
    cli configs --bootstrap-controller 127.0.0.1:19293 alter --entity-type users --entity-name controller-user "$@"
}
secret="controller-fixture-$RANDOM-$RANDOM"
for mechanism in SCRAM-SHA-256 SCRAM-SHA-512; do
    printf '%s\n' "$mechanism=[iterations=4096,password=$secret]" > "$fixture_dir/credential.properties"
    scram --add-config-file "$fixture_dir/credential.properties" --execute
    # Kafka 4.3.1 advertises API50 but ControllerApis rejects it. Preserve the
    # actual protocol failure instead of claiming that credential reads work.
    if cli configs --bootstrap-controller 127.0.0.1:19393 describe --entity-type users --entity-name controller-user > "$fixture_dir/scram-read.out" 2> "$fixture_dir/scram-read.err"; then
        echo 'Unexpected SCRAM-read support; update the fixture expectation' >&2
        exit 1
    fi
    rg -q 'controller returned Kafka error code -1' "$fixture_dir/scram-read.err"
    printf '%s\n' 'security.protocol=SASL_PLAINTEXT' "sasl.mechanism=$mechanism" \
        'sasl.username=controller-user' "sasl.password=$secret" > "$fixture_dir/auth.properties"
    authenticated=false
    for ((attempt=0; attempt<60; attempt++)); do
        if cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" topics list > "$fixture_dir/auth.out" 2> "$fixture_dir/auth.err"; then
            authenticated=true
            break
        fi
        sleep 2
    done
    [[ "$authenticated" == true ]]
    if [[ "$mechanism" == SCRAM-SHA-256 ]]; then
        brokers_ready=false
        for ((attempt=0; attempt<60; attempt++)); do
            if cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" cluster list-endpoints | jq -e '[.data[].id] | sort == [5,6]' >/dev/null; then
                brokers_ready=true
                break
            fi
            sleep 2
        done
        [[ "$brokers_ready" == true ]]
        cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" topics create --topic controller-move --replica-assignment '5'
        printf '%s\n' '{"version":1,"partitions":[{"topic":"controller-move","partition":0,"replicas":[6]}]}' > "$fixture_dir/reassign.json"
        cli reassign --bootstrap-controller 127.0.0.1:19393 execute --reassignment-json-file "$fixture_dir/reassign.json" --execute
        migrated=false
        for ((attempt=0; attempt<60; attempt++)); do
            if cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" topics describe --topic controller-move | jq -e '.data | length == 1 and all(.[]; .replicas == [6] and .isr == [6])' >/dev/null; then
                migrated=true
                break
            fi
            sleep 2
        done
        [[ "$migrated" == true ]]
        cli reassign --bootstrap-controller 127.0.0.1:19193 list | jq -e '.data == []'
        echo 'Controller-routed reassignment moved a real partition from broker5 to broker6.'
    fi
    scram --delete-config "$mechanism" --execute
    deleted=false
    for ((attempt=0; attempt<30; attempt++)); do
        if ! cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" topics list > "$fixture_dir/deleted.out" 2> "$fixture_dir/deleted.err"; then
            deleted=true
            break
        fi
        sleep 1
    done
    [[ "$deleted" == true ]]
    for invalid in "[iterations=1,password=$secret]" "[password=$secret,unknown=$secret]"; do
        printf '%s\n' "$mechanism=$invalid" > "$fixture_dir/invalid.properties"
        if scram --add-config-file "$fixture_dir/invalid.properties" --execute > "$fixture_dir/invalid.out" 2> "$fixture_dir/invalid.err"; then
            echo 'Invalid SCRAM credentials were accepted' >&2
            exit 1
        fi
    done
    if rg -Fq "$secret" "$fixture_dir"/*.out "$fixture_dir"/*.err; then
        echo 'SCRAM secret appeared in captured command output' >&2
        exit 1
    fi
done
echo 'Controller SCRAM SHA-256/512 create, real broker authentication, deletion, and invalid-input rejection passed.'
"${compose[@]}" logs --no-color controller1 controller2 controller3 controller4 > "$fixture_dir/controllers.log"
if rg -q 'disabled api with key 3 \(Metadata\)' "$fixture_dir/controllers.log"; then
    echo 'Unexpected Metadata request on a controller listener' >&2
    exit 1
fi
