#!/usr/bin/env bash
# Real broker matrix. Requires Docker, Python3, OpenSSL, jq and a native kafka binary.
set -euo pipefail
binary=$(realpath "${1:?usage: test-auth.sh KAFKA_BINARY}")
[[ -x $binary ]] || { echo 'Build the native kafka binary first' >&2; exit 1; }
root=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
container="kafka-cli-auth-$$"
cleanup() {
    result=$?
    if ((result)); then
        docker logs --tail 100 "$container" 2>&1 | sed -e 's/auth-fixture-password/[REDACTED]/g' -e 's/auth-fixture-token-secret/[REDACTED]/g' >&2 || true
    fi
    docker rm --force --volumes "$container" >/dev/null 2>&1 || true
    python3 - "$fixture" <<'PY'
import shutil, sys
shutil.rmtree(sys.argv[1])
PY
    exit "$result"
}
trap cleanup EXIT
read -r tls_port sasl_port secure_port < <(python3 - <<'PY'
import socket
sockets = [socket.socket() for _ in range(3)]
for sock in sockets: sock.bind(('127.0.0.1', 0))
print(*(sock.getsockname()[1] for sock in sockets))
PY
)
# Private test CA and DNS-only broker certificate exercise both trust and hostname checks.
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$fixture/ca.key" -out "$fixture/ca.pem" -days 1 -subj /CN=kafka-cli-auth-ca >/dev/null 2>&1
openssl req -newkey rsa:2048 -nodes -keyout "$fixture/server.key" -out "$fixture/server.csr" -subj /CN=localhost >/dev/null 2>&1
printf 'subjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\n' > "$fixture/extensions"
openssl x509 -req -in "$fixture/server.csr" -CA "$fixture/ca.pem" -CAkey "$fixture/ca.key" -CAcreateserial -out "$fixture/server.pem" -days 1 -extfile "$fixture/extensions" >/dev/null 2>&1
openssl pkcs12 -export -in "$fixture/server.pem" -inkey "$fixture/server.key" -certfile "$fixture/ca.pem" -out "$fixture/server.p12" -passout pass:fixture-store >/dev/null 2>&1
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$fixture/wrong.key" -out "$fixture/wrong.pem" -days 1 -subj /CN=untrusted >/dev/null 2>&1
sed -e "s/@TLS_PORT@/$tls_port/g" -e "s/@SASL_PORT@/$sasl_port/g" -e "s/@SECURE_PORT@/$secure_port/g" "$root/tests/fixtures/kafka-auth/server.properties" > "$fixture/server.properties"
chmod 755 "$fixture"
chmod 644 "$fixture/server.p12" "$fixture/server.properties"
docker run --detach --name "$container" --user 0:0 --entrypoint /bin/bash \
    -p "127.0.0.1:$tls_port:9094" -p "127.0.0.1:$sasl_port:9095" -p "127.0.0.1:$secure_port:9096" \
    -v "$fixture:/fixture:ro" "${KAFKA_AUTH_IMAGE:-apache/kafka:4.3.1}" -ec '
    /opt/kafka/bin/kafka-storage.sh format --cluster-id MkU3OEVBNTcwNTJENDM2Qk --config /fixture/server.properties \
      --add-scram "SCRAM-SHA-256=[name=alice,password=auth-fixture-password]" \
      --add-scram "SCRAM-SHA-512=[name=alice,password=auth-fixture-password]" \
      --add-scram "SCRAM-SHA-256=[name=bob,password=auth-fixture-password]" \
      --add-scram "SCRAM-SHA-512=[name=bob,password=auth-fixture-password]" > /tmp/format.log
    exec /opt/kafka/bin/kafka-server-start.sh /fixture/server.properties' >/dev/null
cli() {
    timeout 35 "$binary" --bootstrap-server "$bootstrap" --command-config "$config" --timeout-ms 5000 --output json "$@"
}
negative() {
    local label=$1
    shift
    local status=0
    cli "$@" > "$fixture/negative.log" 2>&1 || status=$?
    if ((status == 0 || status == 124)); then
        echo "FAIL $label: expected prompt nonzero exit, got $status" >&2
        return 1
    fi
    if rg -q 'auth-fixture-password|deliberately-wrong-password|auth-fixture-token-secret' "$fixture/negative.log"; then
        echo "FAIL $label: secret in output" >&2
        return 1
    fi
    echo "PASS $label (exit $status)"
}
properties() {
    printf 'security.protocol=%s\nssl.ca.location=%s\nsasl.mechanism=%s\nsasl.username=%s\nsasl.password=%s\nsocket.timeout.ms=5000\nmessage.timeout.ms=5000\n' "$1" "$fixture/ca.pem" "$2" "${3:-alice}" "${4:-auth-fixture-password}" > "$config"
}
config="$fixture/client.properties"
bootstrap="localhost:$tls_port"
properties SSL PLAIN
ready=false
for ((attempt=0; attempt<90; attempt++)); do
    if cli topics list > /dev/null 2>&1; then ready=true; break; fi
    sleep 2
done
[[ $ready == true ]] || { echo 'Broker readiness failed' >&2; exit 1; }
for mode in SSL SASL_PLAINTEXT SASL_SSL; do
    mechanisms=(PLAIN SCRAM-SHA-256 SCRAM-SHA-512)
    [[ $mode != SSL ]] || mechanisms=(PLAIN)
    case $mode in SSL) port=$tls_port;; SASL_PLAINTEXT) port=$sasl_port;; SASL_SSL) port=$secure_port;; esac
    bootstrap="localhost:$port"
    for mechanism in "${mechanisms[@]}"; do
        topic="auth-${mode,,}-${mechanism,,}"
        properties "$mode" "$mechanism"
        cli topics create --topic "$topic" --partitions 1 --replication-factor 1 > /dev/null
        cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' > /dev/null
        printf 'auth-matrix-message\n' | cli produce --topic "$topic" --sync > /dev/null
        cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 > "$fixture/record"
        rg -q 'auth-matrix-message' "$fixture/record"
        # API versions and logger configs use protocol_admin, not librdkafka.
        cli api-versions | jq -e '.errors == [] and (.data | length) > 0' > /dev/null
        cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' > /dev/null
        echo "PASS $mode/$mechanism admin produce consume protocol"
        if [[ $mode != SSL ]]; then
            properties "$mode" "$mechanism" alice deliberately-wrong-password
            negative "$mode/$mechanism password/admin" topics create --topic rejected --partitions 1 --replication-factor 1
            negative "$mode/$mechanism password/protocol" api-versions
            negative "$mode/$mechanism password/produce" produce --topic "$topic" --sync <<< 'denied'
            negative "$mode/$mechanism password/consume" consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000
            properties "$mode" "$mechanism" bob
            negative "$mode/$mechanism ACL/admin" topics create --topic rejected --partitions 1 --replication-factor 1
            negative "$mode/$mechanism ACL/produce" produce --topic "$topic" --sync <<< 'denied'
            negative "$mode/$mechanism ACL/consume" consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000
            negative "$mode/$mechanism ACL/protocol" configs describe --entity-type broker-loggers --entity-name 1
        fi
        if [[ $mode != SASL_PLAINTEXT ]]; then
            properties "$mode" "$mechanism"
            sed -i "s|$fixture/ca.pem|$fixture/wrong.pem|" "$config"
            negative "$mode/$mechanism CA/admin" topics list
            negative "$mode/$mechanism CA/protocol" api-versions
            negative "$mode/$mechanism CA/produce" produce --topic "$topic" --sync <<< 'denied'
            negative "$mode/$mechanism CA/consume" consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000
            properties "$mode" "$mechanism"
            bootstrap="127.0.0.1:$port"
            negative "$mode/$mechanism hostname/admin" topics list
            negative "$mode/$mechanism hostname/protocol" api-versions
            negative "$mode/$mechanism hostname/produce" produce --topic "$topic" --sync <<< 'denied'
            negative "$mode/$mechanism hostname/consume" consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000
            bootstrap="localhost:$port"
        fi
    done
done
bootstrap="localhost:$secure_port"
properties SASL_SSL SCRAM-SHA-512
cli delegation-tokens create --max-life-time-period 3600000 > "$fixture/token.json"
hmac=$(jq -er '.data[0].hmac' "$fixture/token.json")
token_id=$(jq -er '.data[0].token_id' "$fixture/token.json")
cli delegation-tokens renew --hmac "$hmac" --renew-time-period 1800000 | jq -e '.errors == [] and .data.expiry_timestamp_ms > 0' > /dev/null
cli delegation-tokens describe | jq -e --arg id "$token_id" '.data | any(.token_id == $id)' > /dev/null
cli delegation-tokens expire --hmac "$hmac" --expiry-time-period -1 | jq -e '.errors == []' > /dev/null
cli delegation-tokens describe | jq -e --arg id "$token_id" '.data | all(.token_id != $id)' > /dev/null
echo 'PASS token create/renew/describe/expire closed loop'
echo 'Authentication matrix passed; fixture removed on exit.'
