#!/bin/bash
# Controller TLS/SASL matrix plus independent supplemental broker credentials.
set -euo pipefail
binary=$(realpath "${1:?usage: test-controller-security.sh KAFKA_BINARY}")
root=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
export CONTROLLER_TLS_DIR="$fixture"
export CONTROLLER_SECURITY=SSL
compose=(docker compose -p "kafka-cli-controller-security-$$" -f "$root/tests/fixtures/kafka-controller/compose.yml" -f "$root/tests/fixtures/kafka-controller/security.compose.yml")
cleanup() {
    result=$?
    if ((result)); then "${compose[@]}" logs --no-color 2>&1 | sed -e 's/controller-secure-password/[REDACTED]/g' -e 's/controller-internal-password/[REDACTED]/g' >&2 || true; fi
    "${compose[@]}" --profile auth down --volumes --remove-orphans
    rm -rf -- "$fixture"
    exit "$result"
}
trap cleanup EXIT
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$fixture/ca.key" -out "$fixture/ca.pem" -days 1 -subj /CN=controller-fixture-ca >/dev/null 2>&1
openssl req -newkey rsa:2048 -nodes -keyout "$fixture/server.key" -out "$fixture/server.csr" -subj /CN=localhost >/dev/null 2>&1
printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n' > "$fixture/extensions"
openssl x509 -req -in "$fixture/server.csr" -CA "$fixture/ca.pem" -CAkey "$fixture/ca.key" -CAcreateserial -out "$fixture/server.pem" -days 1 -extfile "$fixture/extensions" >/dev/null 2>&1
openssl pkcs12 -export -in "$fixture/server.pem" -inkey "$fixture/server.key" -certfile "$fixture/ca.pem" -out "$fixture/server.p12" -passout pass:fixture-store >/dev/null 2>&1
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$fixture/wrong.key" -out "$fixture/wrong.pem" -days 1 -subj /CN=wrong-ca >/dev/null 2>&1
chmod 755 "$fixture"
chmod 644 "$fixture/server.p12" "$fixture/ca.pem"
config="$fixture/client.properties"
properties() {
    printf 'security.protocol=%s\nssl.ca.location=%s\nsasl.mechanism=%s\nsasl.username=admin\nsasl.password=%s\n' "$CONTROLLER_SECURITY" "$fixture/ca.pem" "$1" "${2:-controller-secure-password}" > "$config"
}
cli() {
    timeout 25 "$binary" --timeout-ms 5000 --command-config "$config" --output json "$@"
}
negative() {
    local label=$1 status=0
    shift
    cli "$@" > "$fixture/negative.log" 2>&1 || status=$?
    if ((status == 0 || status == 124)); then echo "FAIL $label: exit $status" >&2; return 1; fi
    if rg -q 'controller-secure-password|deliberately-wrong-password|controller-internal-password' "$fixture/negative.log"; then echo "FAIL $label: secret in output" >&2; return 1; fi
    echo "PASS $label (exit $status)"
}
for mode in SSL SASL_PLAINTEXT SASL_SSL; do
    export CONTROLLER_SECURITY="$mode"
    "${compose[@]}" up --detach
    properties PLAIN
    ready=false
    for ((attempt=0; attempt<90; attempt++)); do
        if cli metadata-quorum --bootstrap-controller 127.0.0.1:19193,127.0.0.1:19293,127.0.0.1:19393 describe --status > "$fixture/status.json" 2>/dev/null; then ready=true; break; fi
        sleep 2
    done
    if [[ "$mode" == SASL_PLAINTEXT ]]; then
        properties PLAIN
        printf '%s\n' 'SCRAM-SHA-256=[iterations=4096,password=broker-isolated-password]' > "$fixture/broker-credential.properties"
        cli configs --bootstrap-controller 127.0.0.1:19193 alter --entity-type users --entity-name broker-user --add-config-file "$fixture/broker-credential.properties" --execute >/dev/null
        "${compose[@]}" --profile auth up --detach broker5
        printf '%s\n' 'security.protocol=SASL_PLAINTEXT' 'sasl.mechanism=SCRAM-SHA-256' 'sasl.username=broker-user' 'sasl.password=broker-isolated-password' > "$fixture/broker.properties"
        broker_cli() { timeout 25 "$binary" --timeout-ms 5000 --command-config "$fixture/broker.properties" --bootstrap-server 127.0.0.1:19592 --output json "$@"; }
        ready=false
        for ((attempt=0; attempt<60; attempt++)); do
            if broker_cli topics list >/dev/null 2>&1; then ready=true; break; fi
            sleep 1
        done
        [[ "$ready" == true ]]
        broker_cli topics create --topic isolated-controller-broker --replica-assignment 5 >/dev/null
        printf '%s\n' '{"version":1,"topics":[{"topic":"isolated-controller-broker"}]}' > "$fixture/topics.json"
        printf '%s\n' '{"version":1,"partitions":[{"topic":"isolated-controller-broker","partition":0,"replicas":[5]}]}' > "$fixture/assignment.json"
        hybrid() { cli reassign --bootstrap-controller 127.0.0.1:19193 --broker-bootstrap-server 127.0.0.1:19592 "$@"; }
        hybrid --broker-command-config "$fixture/broker.properties" generate --topics-to-move-json-file "$fixture/topics.json" --broker-list 5 | jq -e '.data.partitions[0].replicas == [5]' >/dev/null
        hybrid --broker-command-config "$fixture/broker.properties" verify --reassignment-json-file "$fixture/assignment.json" --preserve-throttles | jq -e 'all(.data[]; .complete)' >/dev/null
        cp "$fixture/broker.properties" "$fixture/wrong-broker.properties"
        sed -i 's/broker-isolated-password/wrong-broker-password/' "$fixture/wrong-broker.properties"
        for broker_config in "$fixture/wrong-broker.properties" "$config" omitted; do
            args=()
            [[ "$broker_config" == omitted ]] || args=(--broker-command-config "$broker_config")
            status=0
            hybrid "${args[@]}" execute --reassignment-json-file "$fixture/assignment.json" --throttle 512 --execute > "$fixture/broker-negative.log" 2>&1 || status=$?
            ((status != 0 && status != 124))
            if rg -q 'broker-isolated-password|wrong-broker-password|controller-secure-password' "$fixture/broker-negative.log"; then echo 'FAIL broker credential secret leaked' >&2; exit 1; fi
            broker_cli configs describe --entity-type brokers --entity-name 5 | jq -e 'all(.data[]; .name != "leader.replication.throttled.rate")' >/dev/null
            hybrid --broker-command-config "$fixture/broker.properties" verify --reassignment-json-file "$fixture/assignment.json" --preserve-throttles | jq -e 'all(.data[]; .replicas == [5] and .complete)' >/dev/null
            cli reassign --bootstrap-controller 127.0.0.1:19193 list | jq -e '.data == []' >/dev/null
        done
        echo 'PASS separate controller PLAIN/broker SCRAM credentials; wrong, reused-controller and omitted broker config refused without mutations'
        "${compose[@]}" --profile auth stop broker5
    fi
    [[ "$ready" == true ]] || { echo "FAIL $mode readiness" >&2; exit 1; }
    mechanisms=(PLAIN SCRAM-SHA-256 SCRAM-SHA-512)
    [[ "$mode" != SSL ]] || mechanisms=(PLAIN)
    for mechanism in "${mechanisms[@]}"; do
        properties "$mechanism"
        cli cluster --bootstrap-controller 127.0.0.1:19293 cluster-id | jq -e '.data == "MkU3OEVBNTcwNTJENDM2Qk"' >/dev/null
        cli metadata-quorum --bootstrap-controller 127.0.0.1:19393 describe --replication | jq -e '[.data[] | select(.status != "Observer")] | length == 3' >/dev/null
        cli features --bootstrap-controller 127.0.0.1:19193 describe | jq -e '.data | length > 0' >/dev/null
        cli configs --bootstrap-controller 127.0.0.1:19293 alter --entity-type brokers --entity-default --add-config background.threads=12 --execute >/dev/null
        cli configs --bootstrap-controller 127.0.0.1:19393 describe --entity-type brokers --entity-default | jq -e 'any(.data[]; .name == "background.threads" and .value == "12")' >/dev/null
        cli reassign --bootstrap-controller 127.0.0.1:19193 list | jq -e '.data == []' >/dev/null
        echo "PASS controller $mode/$mechanism quorum cluster features configs reassign"
        if [[ "$mode" == SASL* ]]; then
            properties "$mechanism" deliberately-wrong-password
            negative "controller $mode/$mechanism wrong password" cluster --bootstrap-controller 127.0.0.1:19293 cluster-id
        fi
        if [[ "$mode" == *SSL ]]; then
            properties "$mechanism"
            sed -i "s|$fixture/ca.pem|$fixture/wrong.pem|" "$config"
            negative "controller $mode/$mechanism wrong CA" cluster --bootstrap-controller 127.0.0.1:19393 cluster-id
        fi
    done
    "${compose[@]}" logs --no-color > "$fixture/controllers.log"
    if rg -q 'disabled api with key 3 \(Metadata\)' "$fixture/controllers.log"; then echo 'Unexpected broker Metadata on controller listener' >&2; exit 1; fi
    "${compose[@]}" --profile auth down --volumes --remove-orphans
done
echo 'Controller TLS/SASL listener matrix and supplemental broker credential isolation passed.'
