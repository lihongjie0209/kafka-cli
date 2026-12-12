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
    if [[ "$result" -ne 0 ]]; then "${compose[@]}" --profile auth --profile cross-cluster logs --no-color >&2; fi
    "${compose[@]}" --profile auth --profile cross-cluster down --volumes --remove-orphans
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
leader=$(quorum describe --replication | jq -r '.data[] | select(.status == "Leader") | .node_id')
"${compose[@]}" pause "controller$leader"
# A single CLI process must survive an in-flight old-leader timeout and
# rediscover the replacement. No shell retry around this mutation.
timeout 20 "$binary" --timeout-ms 15000 --output json configs --bootstrap-controller 127.0.0.1:19193,127.0.0.1:19293,127.0.0.1:19393 alter --entity-type brokers --entity-default --add-config background.threads=13 --execute
new_leader=$(quorum describe --replication | jq -r '.data[] | select(.status == "Leader") | .node_id')
[[ "$new_leader" != "$leader" ]]
"${compose[@]}" unpause "controller$leader"
cli configs --bootstrap-controller 127.0.0.1:19393 describe --entity-type brokers --entity-default > "$fixture_dir/failover-state.json"
jq -e 'any(.data[]; .name == "background.threads" and .value == "13")' "$fixture_dir/failover-state.json"
jq '.data[] | select(.name == "background.threads")' "$fixture_dir/failover-state.json"
echo "Controller leader failover $leader -> $new_leader passed in one CLI mutation."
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
        hybrid() {
            cli reassign --bootstrap-controller 127.0.0.1:19193,127.0.0.1:19293,127.0.0.1:19393 --broker-bootstrap-server 127.0.0.1:19592 --broker-command-config "$fixture_dir/auth.properties" "$@"
        }
        broker_cli() { cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" "$@"; }
        cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" topics create --topic controller-move --replica-assignment '5'
        printf '%s\n' '{"version":1,"topics":[{"topic":"controller-move"}]}' > "$fixture_dir/topics.json"
        hybrid generate --topics-to-move-json-file "$fixture_dir/topics.json" --broker-list 5,6 | jq -e '.data.partitions | length == 1 and all(.[]; (.replicas | length) == 1 and all(.replicas[]; . == 5 or . == 6))'
        printf '%s\n' '{"version":1,"partitions":[{"topic":"controller-move","partition":0,"replicas":[5,6]}]}' > "$fixture_dir/rf.json"
        status=0
        hybrid execute --reassignment-json-file "$fixture_dir/rf.json" --disallow-replication-factor-change --throttle 1048576 --execute > "$fixture_dir/rf.out" 2> "$fixture_dir/rf.err" || status=$?
        ((status != 0))
        rg -qi 'replication.factor' "$fixture_dir/rf.err"
        broker_cli topics describe --topic controller-move | jq -e '.data | length == 1 and all(.[]; .replicas == [5])'
        broker_cli configs describe --entity-type brokers --entity-name 5 | jq -e 'all(.data[]; .name != "leader.replication.throttled.rate")'
        echo 'Supplemental broker generate and RF refusal passed before mutation.'
        printf '%s\n' '{"version":1,"partitions":[{"topic":"controller-move","partition":0,"replicas":[6]}]}' > "$fixture_dir/reassign.json"
        hybrid execute --reassignment-json-file "$fixture_dir/reassign.json" --disallow-replication-factor-change --throttle 1048576 --execute
        migrated=false
        for ((attempt=0; attempt<60; attempt++)); do
            if cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" topics describe --topic controller-move | jq -e '.data | length == 1 and all(.[]; .replicas == [6] and .isr == [6])' >/dev/null; then
                migrated=true
                break
            fi
            sleep 2
        done
        [[ "$migrated" == true ]]
        hybrid verify --reassignment-json-file "$fixture_dir/reassign.json" --preserve-throttles | jq -e 'all(.data[]; .complete and .replicas == [6])'
        broker_cli configs describe --entity-type topics --entity-name controller-move | jq -e 'any(.data[]; .name == "leader.replication.throttled.replicas")'
        hybrid verify --reassignment-json-file "$fixture_dir/reassign.json" | jq -e 'all(.data[]; .complete)'
        broker_cli configs describe --entity-type topics --entity-name controller-move | jq -e 'all(.data[]; (.name | contains("replication.throttled")) | not)'
        for broker_id in 5 6; do broker_cli configs describe --entity-type brokers --entity-name "$broker_id" | jq -e 'all(.data[]; (.name | contains("replication.throttled.rate")) | not)'; done
        echo 'Supplemental broker verify completed actual migration and preserved/cleared real throttles.'
        printf '%s\n' '{"version":1,"partitions":[{"topic":"controller-move","partition":0,"replicas":[6],"log_dirs":["/not-a-kafka-log-dir"]}]}' > "$fixture_dir/invalid-logdir.json"
        status=0
        hybrid execute --reassignment-json-file "$fixture_dir/invalid-logdir.json" --execute > "$fixture_dir/invalid-logdir.out" 2> "$fixture_dir/invalid-logdir.err" || status=$?
        ((status != 0))
        rg -q 'Kafka error code 57' "$fixture_dir/invalid-logdir.out"
        hybrid verify --reassignment-json-file "$fixture_dir/invalid-logdir.json" | jq -e 'all(.data[]; .complete == false)'
        python3 - <<'PY' | broker_cli produce --topic controller-move > /dev/null
import sys
for _ in range(128):
    sys.stdout.write('x' * 65536 + '\n')
PY
        current_dir=$("${compose[@]}" exec -T broker6 /bin/bash -ec 'if [[ -d /tmp/broker-data/controller-move-0 ]]; then echo /tmp/broker-data; else echo /tmp/broker-extra; fi')
        target_dir=/tmp/broker-extra
        [[ "$current_dir" != /tmp/broker-extra ]] || target_dir=/tmp/broker-data
        printf '{"version":1,"partitions":[{"topic":"controller-move","partition":0,"replicas":[6],"log_dirs":["%s"]}]}\n' "$target_dir" > "$fixture_dir/logdir.json"
        hybrid verify --reassignment-json-file "$fixture_dir/logdir.json" --preserve-throttles | jq -e 'all(.data[]; .complete == false)'
        hybrid execute --reassignment-json-file "$fixture_dir/logdir.json" --replica-alter-log-dirs-throttle 1 --execute
        future_seen=false
        for ((attempt=0; attempt<30; attempt++)); do
            if broker_cli log-dirs --broker-list 6 --topic-list controller-move | jq -e 'any(.data[]; .is_future)' >/dev/null; then future_seen=true; break; fi
            sleep 1
        done
        [[ "$future_seen" == true ]]
        hybrid verify --reassignment-json-file "$fixture_dir/logdir.json" | jq -e 'all(.data[]; .complete == false)'
        broker_cli configs describe --entity-type brokers --entity-name 6 | jq -e 'any(.data[]; .name == "replica.alter.log.dirs.io.max.bytes.per.second" and .value == "1")'
        hybrid execute --reassignment-json-file "$fixture_dir/logdir.json" --additional --replica-alter-log-dirs-throttle 104857600 --execute
        moved_dir=false
        for ((attempt=0; attempt<60; attempt++)); do
            if hybrid verify --reassignment-json-file "$fixture_dir/logdir.json" --preserve-throttles | jq -e 'all(.data[]; .complete)' >/dev/null; then moved_dir=true; break; fi
            sleep 1
        done
        [[ "$moved_dir" == true ]]
        "${compose[@]}" exec -T broker6 test -d "$target_dir/controller-move-0"
        hybrid verify --reassignment-json-file "$fixture_dir/logdir.json" | jq -e 'all(.data[]; .complete)'
        broker_cli configs describe --entity-type brokers --entity-name 6 | jq -e 'all(.data[]; .name != "replica.alter.log.dirs.io.max.bytes.per.second")'
        echo "Supplemental broker log-dir move $current_dir -> $target_dir and throttle cleanup passed."
        broker_cli topics create --topic logdir-partial --replica-assignment '6,6' >/dev/null
        partial_current=$(broker_cli log-dirs --broker-list 6 --topic-list logdir-partial | jq -r '.data[] | select(.partition == 0 and .is_future == false) | .log_dir')
        partial_target=/tmp/broker-extra
        [[ "$partial_current" != /tmp/broker-extra ]] || partial_target=/tmp/broker-data
        printf '{"version":1,"partitions":[{"topic":"logdir-partial","partition":0,"replicas":[6],"log_dirs":["%s"]},{"topic":"logdir-partial","partition":1,"replicas":[6],"log_dirs":["/not-a-kafka-log-dir"]}]}\n' "$partial_target" > "$fixture_dir/partial.json"
        status=0
        hybrid execute --reassignment-json-file "$fixture_dir/partial.json" --replica-alter-log-dirs-throttle 104857600 --execute > "$fixture_dir/partial.out" 2> "$fixture_dir/partial.err" || status=$?
        ((status != 0))
        jq -e 'any(.data[]; .resource == "broker:6:logdir-partial:0" and .error == null) and any(.data[]; .resource == "broker:6:logdir-partial:1" and (.error | contains("57")))' "$fixture_dir/partial.out"
        partial_done=false
        for ((attempt=0; attempt<60; attempt++)); do
            if hybrid verify --reassignment-json-file "$fixture_dir/partial.json" > "$fixture_dir/partial-verify.json" && jq -e 'any(.data[]; .partition == 0 and .complete) and any(.data[]; .partition == 1 and .complete == false)' "$fixture_dir/partial-verify.json" >/dev/null; then partial_done=true; break; fi
            sleep 1
        done
        [[ "$partial_done" == true ]]
        broker_cli configs describe --entity-type brokers --entity-name 6 | jq -e 'any(.data[]; .name == "replica.alter.log.dirs.io.max.bytes.per.second" and .value == "104857600")'
        "${compose[@]}" restart broker6
        restarted=false
        for ((attempt=0; attempt<60; attempt++)); do
            if broker_cli configs describe --entity-type brokers --entity-name 6 >/dev/null 2>&1; then restarted=true; break; fi
            sleep 1
        done
        [[ "$restarted" == true ]]
        hybrid verify --reassignment-json-file "$fixture_dir/partial.json" | jq -e 'any(.data[]; .partition == 0 and .complete) and any(.data[]; .partition == 1 and .complete == false)'
        "${compose[@]}" exec -T broker6 test -d "$partial_target/logdir-partial-0"
        sed 's|/not-a-kafka-log-dir|/tmp/broker-data|' "$fixture_dir/partial.json" > "$fixture_dir/partial-fixed.json"
        hybrid execute --reassignment-json-file "$fixture_dir/partial-fixed.json" --additional --execute >/dev/null
        repaired=false
        for ((attempt=0; attempt<60; attempt++)); do
            if hybrid verify --reassignment-json-file "$fixture_dir/partial-fixed.json" | jq -e 'all(.data[]; .complete)' >/dev/null; then repaired=true; break; fi
            sleep 1
        done
        [[ "$repaired" == true ]]
        broker_cli configs describe --entity-type brokers --entity-name 6 | jq -e 'all(.data[]; .name != "replica.alter.log.dirs.io.max.bytes.per.second")'
        echo 'Mixed logdir success/failure stayed accurate across broker restart; repair completed before throttle cleanup.'
        read -r WRONG_BROKER_PORT WRONG_CONTROLLER_PORT < <(python3 - <<'PY'
import socket
sockets = [socket.socket() for _ in range(2)]
for sock in sockets: sock.bind(('127.0.0.1', 0))
print(*(sock.getsockname()[1] for sock in sockets))
PY
)
        export WRONG_BROKER_PORT WRONG_CONTROLLER_PORT
        "${compose[@]}" --profile cross-cluster up --detach other-cluster
        wrong_cli() { cli --bootstrap-server "127.0.0.1:$WRONG_BROKER_PORT" "$@"; }
        wrong_ready=false
        for ((attempt=0; attempt<60; attempt++)); do
            if wrong_cli topics list > /dev/null 2>&1; then wrong_ready=true; break; fi
            sleep 1
        done
        [[ "$wrong_ready" == true ]]
        wrong_cli topics create --topic controller-move --replica-assignment 7 >/dev/null
        wrong_cli configs alter --entity-type brokers --entity-name 7 --add-config leader.replication.throttled.rate=1048576 --execute
        wrong_cli configs alter --entity-type topics --entity-name controller-move --add-config 'leader.replication.throttled.replicas=0:7' --execute
        # Preserve a real in-flight migration in the controller cluster while
        # each mismatched broker request is refused before any mutation.
        broker_cli topics create --topic cross-active --replica-assignment 5
        printf '%s\n' '{"version":1,"partitions":[{"topic":"cross-active","partition":0,"replicas":[6]}]}' > "$fixture_dir/cross-active.json"
        broker_cli configs alter --entity-type brokers --entity-name 5 --add-config leader.replication.throttled.rate=4096 --execute
        broker_cli configs alter --entity-type topics --entity-name controller-move --add-config 'leader.replication.throttled.replicas=0:6' --execute
        "${compose[@]}" pause broker6
        cli reassign --bootstrap-controller 127.0.0.1:19293 execute --reassignment-json-file "$fixture_dir/cross-active.json" --execute
        cli reassign --bootstrap-controller 127.0.0.1:19293 list | jq -S '.data' > "$fixture_dir/controller-active.before"
        jq -e 'any(.[]; .topic == "cross-active" and (.adding_replicas | index(6)) != null)' "$fixture_dir/controller-active.before"
        wrong_cli reassign list | jq -S '.data' > "$fixture_dir/broker-active.before"
        printf '%s\n' '{"version":1,"partitions":[{"topic":"controller-move","partition":0,"replicas":[5]}]}' > "$fixture_dir/reverse.json"
        for action in generate execute verify cancel; do
            args=(--reassignment-json-file "$fixture_dir/reverse.json")
            case "$action" in
                generate) args=(--topics-to-move-json-file "$fixture_dir/topics.json" --broker-list 7);;
                execute) args+=(--throttle 512 --execute);;
                cancel) args+=(--execute);;
            esac
            status=0
            cli reassign --bootstrap-controller 127.0.0.1:19393 --broker-bootstrap-server "127.0.0.1:$WRONG_BROKER_PORT" "$action" "${args[@]}" > "$fixture_dir/cross.out" 2> "$fixture_dir/cross.err" || status=$?
            ((status != 0))
            rg -q 'different Kafka clusters' "$fixture_dir/cross.err"
            hybrid verify --reassignment-json-file "$fixture_dir/reassign.json" --preserve-throttles | jq -e '.data | length == 1 and all(.[]; .replicas == [6] and .complete)'
            cli reassign --bootstrap-controller 127.0.0.1:19293 list | jq -S '.data' > "$fixture_dir/controller-active.after"
            cmp "$fixture_dir/controller-active.before" "$fixture_dir/controller-active.after"
            wrong_cli reassign list | jq -S '.data' > "$fixture_dir/broker-active.after"
            cmp "$fixture_dir/broker-active.before" "$fixture_dir/broker-active.after"
            broker_cli configs describe --entity-type brokers --entity-name 5 | jq -e 'any(.data[]; .name == "leader.replication.throttled.rate" and .value == "4096")'
            cli configs --bootstrap-controller 127.0.0.1:19293 describe --entity-type topics --entity-name controller-move | jq -e 'any(.data[]; .name == "leader.replication.throttled.replicas" and .value == "0:6")'
            wrong_cli topics describe --topic controller-move | jq -e '.data | length == 1 and all(.[]; .replicas == [7] and .isr == [7])'
            wrong_cli configs describe --entity-type brokers --entity-name 7 | jq -e 'any(.data[]; .name == "leader.replication.throttled.rate" and .value == "1048576")'
            wrong_cli configs describe --entity-type topics --entity-name controller-move | jq -e 'any(.data[]; .name == "leader.replication.throttled.replicas" and .value == "0:7")'
            echo "Cross-cluster $action refused before mutation; both replica sets and wrong-cluster throttle sentinels unchanged."
        done
        cli reassign --bootstrap-controller 127.0.0.1:19293 cancel --reassignment-json-file "$fixture_dir/cross-active.json" --preserve-throttles --execute
        "${compose[@]}" unpause broker6
        "${compose[@]}" --profile cross-cluster stop other-cluster
        cli reassign --bootstrap-controller 127.0.0.1:19193 list | jq -e '.data == []'
        echo 'Controller-routed reassignment moved a real partition from broker5 to broker6.'
        cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" topics create --topic controller-cancel --replica-assignment '5'
        for broker_id in 5 6; do broker_cli configs alter --entity-type brokers --entity-name "$broker_id" --add-config 'leader.replication.throttled.rate=1048576,background.threads=17' --execute; done
        broker_cli configs alter --entity-type topics --entity-name controller-cancel --add-config 'leader.replication.throttled.replicas=0:5,retention.ms=1234567' --execute
        "${compose[@]}" pause broker6
        printf '%s\n' '{"version":1,"partitions":[{"topic":"controller-cancel","partition":0,"replicas":[6]}]}' > "$fixture_dir/cancel.json"
        hybrid execute --reassignment-json-file "$fixture_dir/cancel.json" --disallow-replication-factor-change --execute
        cli reassign --bootstrap-controller 127.0.0.1:19293 list | jq -e 'any(.data[]; .topic == "controller-cancel" and (.adding_replicas | index(6)) != null)'
        hybrid verify --reassignment-json-file "$fixture_dir/cancel.json" --preserve-throttles | jq -e 'all(.data[]; .complete == false and (.adding_replicas | index(6)) != null)'
        hybrid cancel --reassignment-json-file "$fixture_dir/cancel.json" --execute
        "${compose[@]}" unpause broker6
        cli reassign --bootstrap-controller 127.0.0.1:19293 list | jq -e '.data == []'
        cancelled=false
        for ((attempt=0; attempt<60; attempt++)); do
            if cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" topics describe --topic controller-cancel > "$fixture_dir/cancel-state.json" && jq -e '.data | length == 1 and all(.[]; .replicas == [5] and .isr == [5])' "$fixture_dir/cancel-state.json" >/dev/null; then cancelled=true; break; fi
            sleep 1
        done
        [[ "$cancelled" == true ]]
        jq '.data[] | {topic, partition, replicas, isr}' "$fixture_dir/cancel-state.json"
        echo 'Controller cancellation reverted an active reassignment to broker5.'
        cleanup_done=false
        for ((attempt=0; attempt<60; attempt++)); do
            if broker_cli configs describe --entity-type brokers --entity-name 6 | jq -e 'all(.data[]; .name != "leader.replication.throttled.rate")' >/dev/null; then cleanup_done=true; break; fi
            sleep 1
        done
        [[ "$cleanup_done" == true ]]
        for broker_id in 5 6; do broker_cli configs describe --entity-type brokers --entity-name "$broker_id" | jq -e 'any(.data[]; .name == "background.threads" and .value == "17")'; done
        broker_cli configs describe --entity-type topics --entity-name controller-cancel | jq -e 'any(.data[]; .name == "retention.ms" and .value == "1234567")'
        broker_cli configs describe --entity-type topics --entity-name controller-cancel | jq -e 'all(.data[]; (.name | contains("replication.throttled")) | not)'
        echo 'Controller cancelled active migration and cleared throttles while broker6 was unavailable.'
        "${compose[@]}" stop broker6
        fenced=false
        for ((attempt=0; attempt<60; attempt++)); do
            if cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" cluster list-endpoints --include-fenced-brokers > "$fixture_dir/brokers-before.json" && jq -e 'any(.data[]; .id == 6 and .fenced)' "$fixture_dir/brokers-before.json" >/dev/null; then fenced=true; break; fi
            sleep 1
        done
        [[ "$fenced" == true ]]
        cli cluster --bootstrap-controller 127.0.0.1:19393 unregister --id 6 --execute
        unregistered=false
        for ((attempt=0; attempt<60; attempt++)); do
            if cli --bootstrap-server 127.0.0.1:19592 --command-config "$fixture_dir/auth.properties" cluster list-endpoints --include-fenced-brokers > "$fixture_dir/brokers-after.json" && jq -e 'any(.data[]; .id == 5) and all(.data[]; .id != 6)' "$fixture_dir/brokers-after.json" >/dev/null; then unregistered=true; break; fi
            sleep 1
        done
        [[ "$unregistered" == true ]]
        jq '[.data[] | {id, fenced}]' "$fixture_dir/brokers-before.json" "$fixture_dir/brokers-after.json"
        echo 'Controller unregister removed fenced broker6 from the actual registered broker set.'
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
