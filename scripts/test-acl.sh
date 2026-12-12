#!/bin/bash
# Real ACL mutations on a broker and a separate controller; Python is test-only.
set -euo pipefail
binary=$(realpath "${1:?usage: test-acl.sh KAFKA_BINARY}")
fixture=$(mktemp -d)
controller="kafka-cli-acl-controller-$$"
broker="kafka-cli-acl-broker-$$"
cleanup() {
    status=$?
    if ((status)); then
        for container in "$controller" "$broker"; do docker logs --tail 90 "$container" 2>&1 | sed 's/acl-fixture-password/[REDACTED]/g' >&2 || true; done
    fi
    docker rm --force --volumes "$broker" "$controller" >/dev/null 2>&1 || true
    rm -rf -- "$fixture"
    exit "$status"
}
trap cleanup EXIT
read -r controller_port broker_port internal_port < <(python3 - <<'PY'
import socket
socks = [socket.socket() for _ in range(3)]
for s in socks: s.bind(('127.0.0.1', 0))
print(*(s.getsockname()[1] for s in socks))
PY
)
cat > "$fixture/controller.properties" <<CONFIG
process.roles=controller
node.id=1
listeners=CONTROLLER://127.0.0.1:$controller_port
controller.listener.names=CONTROLLER
controller.quorum.bootstrap.servers=127.0.0.1:$controller_port
listener.security.protocol.map=CONTROLLER:SASL_PLAINTEXT
sasl.enabled.mechanisms=PLAIN
sasl.mechanism.controller.protocol=PLAIN
listener.name.controller.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required username="ctrl" password="acl-fixture-password" user_ctrl="acl-fixture-password" user_admin="acl-fixture-password" user_bob="acl-fixture-password";
log.dirs=/tmp/controller-data
authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer
super.users=User:ctrl;User:admin;User:ANONYMOUS
allow.everyone.if.no.acl.found=false
delegation.token.secret.key=acl-fixture-token-key
CONFIG
cat > "$fixture/broker.properties" <<CONFIG
process.roles=broker
node.id=2
listeners=INTERNAL://127.0.0.1:$internal_port,SASL://127.0.0.1:$broker_port
advertised.listeners=INTERNAL://127.0.0.1:$internal_port,SASL://127.0.0.1:$broker_port
controller.listener.names=CONTROLLER
controller.quorum.bootstrap.servers=127.0.0.1:$controller_port
listener.security.protocol.map=CONTROLLER:SASL_PLAINTEXT,INTERNAL:PLAINTEXT,SASL:SASL_PLAINTEXT
inter.broker.listener.name=INTERNAL
sasl.enabled.mechanisms=PLAIN
sasl.mechanism.controller.protocol=PLAIN
listener.name.controller.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required username="ctrl" password="acl-fixture-password";
listener.name.sasl.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_admin="acl-fixture-password" user_bob="acl-fixture-password";
log.dirs=/tmp/broker-data
authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer
super.users=User:ctrl;User:admin;User:ANONYMOUS
allow.everyone.if.no.acl.found=false
delegation.token.secret.key=acl-fixture-token-key
offsets.topic.replication.factor=1
CONFIG
printf 'security.protocol=SASL_PLAINTEXT\nsasl.mechanism=PLAIN\nsasl.username=admin\nsasl.password=acl-fixture-password\nmessage.timeout.ms=3000\nrequest.timeout.ms=3000\nsocket.timeout.ms=3000\n' > "$fixture/admin.properties"
sed 's/sasl.username=admin/sasl.username=bob/' "$fixture/admin.properties" > "$fixture/bob.properties"
chmod 755 "$fixture"
chmod 644 "$fixture"/*.properties
image=${KAFKA_ACL_IMAGE:-apache/kafka:4.3.1}
docker run -d --name "$controller" --network host -e KAFKA_HEAP_OPTS='-Xms128m -Xmx256m' -v "$fixture:/fixture:ro" --entrypoint /bin/bash "$image" -ec '
/opt/kafka/bin/kafka-storage.sh format -t MkU3OEVBNTcwNTJENDM2Qk -c /fixture/controller.properties --standalone
exec /opt/kafka/bin/kafka-server-start.sh /fixture/controller.properties' >/dev/null
cli() { timeout 25 "$binary" --timeout-ms 5000 --command-config "$fixture/admin.properties" --output json "$@"; }
ctl() { cli acls --bootstrap-controller "127.0.0.1:$controller_port" "$@"; }
ready=false
for ((attempt=0; attempt<60; attempt++)); do
    if cli cluster --bootstrap-controller "127.0.0.1:$controller_port" cluster-id > /dev/null 2>&1 && ctl list > /dev/null 2>&1; then ready=true; break; fi
    sleep 2
done
[[ "$ready" == true ]]
cli cluster --bootstrap-controller "127.0.0.1:$controller_port" api-versions | jq '[.data[] | select(.api_key == 29 or .api_key == 30 or .api_key == 31)]'
# Pure controller CRUD before any broker exists.
ctl add --topic controller-acl --allow-principal User:bob --operation Read --execute
ctl list --topic controller-acl | jq -e 'any(.data[]; .principal == "User:bob" and .operation == "Read")'
ctl remove --topic controller-acl --allow-principal User:bob --operation Read --execute
ctl list --topic controller-acl | jq -e '.data == []'
echo 'PASS pure-controller ACL create/list/delete without a broker'
docker run -d --name "$broker" --network host -e KAFKA_HEAP_OPTS='-Xms128m -Xmx256m' -v "$fixture:/fixture:ro" --entrypoint /bin/bash "$image" -ec '
/opt/kafka/bin/kafka-storage.sh format -t MkU3OEVBNTcwNTJENDM2Qk -c /fixture/broker.properties --no-initial-controllers
exec /opt/kafka/bin/kafka-server-start.sh /fixture/broker.properties' >/dev/null
ready=false
for ((attempt=0; attempt<60; attempt++)); do
    if cli --bootstrap-server "127.0.0.1:$broker_port" topics list > /dev/null 2>&1; then ready=true; break; fi
    sleep 2
done
[[ "$ready" == true ]]
broker_acl() { cli --bootstrap-server "127.0.0.1:$broker_port" acls "$@"; }
for endpoint in ctl broker_acl; do
    "$endpoint" add --user-principal User:owner --allow-principal User:bob --operation CreateTokens --operation DescribeTokens --execute
    "$endpoint" list --user-principal User:owner | jq -e '[.data[].operation] | sort == ["CreateTokens","DescribeTokens"]'
    "$endpoint" add --delegation-token token-resource --allow-principal User:bob --operation Describe --execute
    "$endpoint" list --delegation-token token-resource | jq -e 'any(.data[]; .resource_type == "DelegationToken" and .operation == "Describe")'
    "$endpoint" add --transactional-id txn-resource --allow-principal User:bob --operation TwoPhaseCommit --execute
    "$endpoint" list --transactional-id txn-resource | jq -e 'any(.data[]; .operation == "TwoPhaseCommit")'
    "$endpoint" remove --user-principal User:owner --allow-principal User:bob --operation CreateTokens --operation DescribeTokens --execute
    "$endpoint" remove --delegation-token token-resource --allow-principal User:bob --operation Describe --execute
    "$endpoint" remove --transactional-id txn-resource --allow-principal User:bob --operation TwoPhaseCommit --execute
    "$endpoint" list --user-principal User:owner | jq -e '.data == []'
    echo "PASS $endpoint USER/token/new-operation CRUD"
done
for endpoint in --bootstrap-server --bootstrap-controller; do
    port=$broker_port
    [[ "$endpoint" != --bootstrap-controller ]] || port=$controller_port
    for action in list add remove; do
        status=0
        args=(--topic forbidden)
        [[ "$action" == list ]] || args+=(--allow-principal User:bob --operation Read --execute)
        if [[ "$endpoint" == --bootstrap-controller ]]; then
            timeout 25 "$binary" --timeout-ms 5000 --command-config "$fixture/bob.properties" --output json acls "$endpoint" "127.0.0.1:$port" "$action" "${args[@]}" > "$fixture/denied.log" 2>&1 || status=$?
        else
            timeout 25 "$binary" --timeout-ms 5000 --command-config "$fixture/bob.properties" --output json "$endpoint" "127.0.0.1:$port" acls "$action" "${args[@]}" > "$fixture/denied.log" 2>&1 || status=$?
        fi
        if ((status == 0 || status == 124)); then
            echo "FAIL $endpoint ACL $action: expected genuine authorization refusal, exit $status" >&2
            sed 's/acl-fixture-password/[REDACTED]/g' "$fixture/denied.log" >&2
            exit 1
        fi
        if ! rg -qi 'authorization|ACL error 31|needs (DESCRIBE|ALTER) permission' "$fixture/denied.log"; then
            sed 's/acl-fixture-password/[REDACTED]/g' "$fixture/denied.log" >&2
            exit 1
        fi
        if rg -q 'acl-fixture-password' "$fixture/denied.log"; then echo 'secret in ACL rejection' >&2; exit 1; fi
    done
    echo "PASS $endpoint genuine ACL authorization denial for create/list/delete"
done
broker_acl list --topic no-matching-acl | jq -e '.data == []'
echo 'PASS authorized native empty result validated as an empty protocol result'
broker_acl add --topic protected-delete --allow-principal User:reader --allow-host 127.0.0.1 --operation Read --execute
broker_acl add --cluster --allow-principal User:bob --operation Alter --execute
broker_acl add --cluster --deny-principal User:bob --operation Describe --execute
for endpoint in --bootstrap-server --bootstrap-controller; do
    port=$broker_port
    [[ "$endpoint" != --bootstrap-controller ]] || port=$controller_port
    for execute in preview execute; do
        status=0
        args=(remove --topic protected-delete --allow-principal User:reader --allow-host 127.0.0.1 --operation Read)
        [[ "$execute" != execute ]] || args+=(--execute)
        if [[ "$endpoint" == --bootstrap-controller ]]; then
            timeout 25 "$binary" --timeout-ms 5000 --command-config "$fixture/bob.properties" --output json acls "$endpoint" "127.0.0.1:$port" "${args[@]}" > "$fixture/preflight.log" 2>&1 || status=$?
        else
            timeout 25 "$binary" --timeout-ms 5000 --command-config "$fixture/bob.properties" --output json "$endpoint" "127.0.0.1:$port" acls "${args[@]}" > "$fixture/preflight.log" 2>&1 || status=$?
        fi
        ((status != 0 && status != 124))
        rg -qi 'authorization|ACL error 31|needs DESCRIBE permission' "$fixture/preflight.log"
        broker_acl list --topic protected-delete | jq -e 'any(.data[]; .principal == "User:reader" and .host == "127.0.0.1" and .operation == "Read")'
    done
    echo "PASS $endpoint denied delete preview/preflight blocks mutation and preserves exact ACL"
done
# Extended real authorization semantics (separate follow-up acceptance).
broker_acl remove --cluster --allow-principal User:bob --operation Alter --execute
broker_acl remove --cluster --deny-principal User:bob --operation Describe --execute
bob_cli() { timeout 25 "$binary" --bootstrap-server "127.0.0.1:$broker_port" --timeout-ms 5000 --command-config "$fixture/bob.properties" --output json "$@"; }
negative_bob() {
    local label=$1 status=0
    shift
    if [[ "$1" == produce ]]; then
        printf 'acl-scope-message\n' | bob_cli "$@" > "$fixture/negative.log" 2>&1 || status=$?
    else
        bob_cli "$@" > "$fixture/negative.log" 2>&1 || status=$?
    fi
    if ((status == 0 || status == 124)); then echo "FAIL $label: exit $status" >&2; exit 1; fi
    if ! rg -qi 'authorization|not authorized|ACL error' "$fixture/negative.log"; then sed 's/acl-fixture-password/[REDACTED]/g' "$fixture/negative.log" >&2; exit 1; fi
    if rg -q 'acl-fixture-password' "$fixture/negative.log"; then echo "FAIL $label: password in output" >&2; exit 1; fi
    echo "PASS $label (actual authorization refusal)"
}
publish() { printf 'acl-scope-message\n' | bob_cli produce --topic "$1" --sync > /dev/null; }
for topic in acl-scope-a acl-scope-b unrelated-topic; do cli --bootstrap-server "127.0.0.1:$broker_port" topics create --topic "$topic" --partitions 1 --replication-factor 1 >/dev/null; done
negative_bob 'before prefix grant' produce --topic acl-scope-a --sync
broker_acl add --topic acl-scope- --resource-pattern-type prefixed --allow-principal User:bob --allow-host 127.0.0.1 --operation Write --execute
publish acl-scope-a
publish acl-scope-b
negative_bob 'outside prefix grant' produce --topic unrelated-topic --sync
broker_acl add --topic acl-scope-a --deny-principal User:bob --deny-host 127.0.0.1 --operation Write --execute
negative_bob 'literal deny overrides prefix allow' produce --topic acl-scope-a --sync
publish acl-scope-b
broker_acl remove --topic acl-scope-a --deny-principal User:bob --deny-host 127.0.0.1 --operation Write --execute
publish acl-scope-a
broker_acl add --topic acl-scope- --resource-pattern-type prefixed --deny-principal User:bob --deny-host 192.0.2.1 --operation Write --execute
publish acl-scope-a
broker_acl add --topic acl-scope- --resource-pattern-type prefixed --deny-principal User:bob --deny-host 127.0.0.1 --operation Write --execute
negative_bob 'matching host deny overrides allow' produce --topic acl-scope-b --sync
broker_acl remove --topic acl-scope- --resource-pattern-type prefixed --deny-principal User:bob --deny-host 127.0.0.1 --operation Write --execute
publish acl-scope-b
broker_acl list --topic acl-scope-a --resource-pattern-type match | jq -e 'any(.data[]; .pattern_type == "Prefixed" and .resource_name == "acl-scope-" and .host == "127.0.0.1" and .permission == "Allow")'
cli --bootstrap-server "127.0.0.1:$broker_port" consume --topic acl-scope-a --partition 0 --offset earliest --max-messages 1 --timeout-ms 5000 > "$fixture/record.log"
rg -q 'acl-scope-message' "$fixture/record.log"
echo 'PASS prefix scope, literal deny precedence, matching/nonmatching host, and real persisted record'
ln -s "$binary" "$fixture/kafka-acls.sh"
"$fixture/kafka-acls.sh" --bootstrap-controller "127.0.0.1:$controller_port" --command-config "$fixture/admin.properties" --timeout-ms 5000 --output json --list --topic acl-scope-a --resource-pattern-type match | jq -e '.data | length > 0'
for role in producer consumer; do
    status=0
    args=(--topic acl-scope-a "--$role" --deny-principal User:bob --add)
    [[ "$role" != consumer ]] || args+=(--group group-scope)
    "$fixture/kafka-acls.sh" --bootstrap-server "127.0.0.1:$broker_port" --command-config "$fixture/admin.properties" "${args[@]}" > "$fixture/role.log" 2>&1 || status=$?
    if [[ "$status" != 2 ]] || ! rg -q 'role ACLs only support allow principals and hosts' "$fixture/role.log"; then
        echo "FAIL original $role/deny rejection: exit $status" >&2
        sed 's/acl-fixture-password/[REDACTED]/g' "$fixture/role.log" >&2
        exit 1
    fi
done
echo 'PASS controller compatibility alias and original deny-role rejection'

# Token responses contain a secret HMAC: keep them private and never print them.
cli --bootstrap-server "127.0.0.1:$broker_port" delegation-tokens create --owner-principal User:owner --max-life-time-period 3600000 > "$fixture/admin-token.json"
token_id=$(jq -er '.data[0].token_id' "$fixture/admin-token.json")
token_visibility() {
    local expected=$1 visible=false
    for ((attempt=0; attempt<30; attempt++)); do
        if bob_cli delegation-tokens describe --owner-principal User:owner > "$fixture/visible-tokens.json" && jq -e --arg id "$token_id" --argjson expected "$expected" 'any(.data[]; .token_id == $id) == $expected' "$fixture/visible-tokens.json" >/dev/null; then visible=true; break; fi
        sleep 0.2
    done
    [[ "$visible" == true ]]
}
token_visibility false
ctl add --user-principal User:owner --allow-principal User:bob --operation DescribeTokens --execute
token_visibility true
ctl remove --user-principal User:owner --allow-principal User:bob --operation DescribeTokens --execute
token_visibility false
broker_acl add --delegation-token "$token_id" --allow-principal User:bob --operation Describe --execute
token_visibility true
ctl add --delegation-token "$token_id" --deny-principal User:bob --operation Describe --execute
token_visibility false
ctl remove --delegation-token "$token_id" --deny-principal User:bob --operation Describe --execute
token_visibility true
broker_acl remove --delegation-token "$token_id" --allow-principal User:bob --operation Describe --execute
token_visibility false
negative_bob 'CreateTokens absent' delegation-tokens create --owner-principal User:owner --max-life-time-period 3600000
ctl add --user-principal User:owner --allow-principal User:bob --operation CreateTokens --execute
bob_cli delegation-tokens create --owner-principal User:owner --max-life-time-period 3600000 > "$fixture/bob-token.json"
jq -e '.data | length == 1' "$fixture/bob-token.json" >/dev/null
ctl add --user-principal User:owner --deny-principal User:bob --operation CreateTokens --execute
negative_bob 'CreateTokens explicit deny overrides allow' delegation-tokens create --owner-principal User:owner --max-life-time-period 3600000
echo 'PASS actual USER CreateTokens/DescribeTokens and delegation-token visibility grant/deny/revoke'
docker logs "$controller" > "$fixture/controller.log" 2>&1
if rg -q 'disabled api with key 3 \(Metadata\)' "$fixture/controller.log"; then echo 'Unexpected controller Metadata initialization' >&2; exit 1; fi
echo 'ACL protocol and authorization fixture passed.'
