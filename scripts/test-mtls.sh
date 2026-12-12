#!/usr/bin/env bash
# Client certificates through librdkafka and the Rust protocol transport.
set -euo pipefail
binary=$(realpath "${1:?usage: test-mtls.sh KAFKA_BINARY}")
[[ -x $binary ]] || { echo 'Build the native kafka binary first' >&2; exit 1; }
root=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
container="kafka-cli-mtls-$$"
cleanup() {
    result=$?
    if ((result)); then
        docker logs --tail 60 "$container" 2>&1 | sed 's/mtls-fixture-password/[REDACTED]/g' >&2 || true
    fi
    docker rm --force --volumes "$container" >/dev/null 2>&1 || true
    python3 - "$fixture" <<'PY'
import shutil, sys
shutil.rmtree(sys.argv[1])
PY
    exit "$result"
}
trap cleanup EXIT
ca() {
    openssl req -x509 -newkey rsa:2048 -nodes -keyout "$fixture/$1.key" -out "$fixture/$1.pem" -days 1 -subj "/CN=$1" >/dev/null 2>&1
}
certificate() {
    local name=$1 issuer=$2 usage=$3 subject=$4
    openssl req -newkey rsa:2048 -nodes -keyout "$fixture/$name.key" -out "$fixture/$name.csr" -subj "/CN=$subject" >/dev/null 2>&1
    printf 'extendedKeyUsage=%s\n' "$usage" > "$fixture/$name.ext"
    if [[ $usage == serverAuth ]]; then printf 'subjectAltName=DNS:localhost\n' >> "$fixture/$name.ext"; fi
    openssl x509 -req -in "$fixture/$name.csr" -CA "$fixture/$issuer.pem" -CAkey "$fixture/$issuer.key" -CAcreateserial -out "$fixture/$name.pem" -days 1 -extfile "$fixture/$name.ext" >/dev/null 2>&1
}
ca server-ca
ca client-ca
ca rogue-ca
certificate server server-ca serverAuth localhost
certificate client client-ca clientAuth alice
certificate wrong-client rogue-ca clientAuth alice
openssl pkcs12 -export -in "$fixture/server.pem" -inkey "$fixture/server.key" -certfile "$fixture/server-ca.pem" -out "$fixture/server.p12" -passout pass:fixture-store >/dev/null 2>&1
chmod 755 "$fixture"
chmod 644 "$fixture/server.p12" "$fixture/client-ca.pem"
# Docker chooses host ports. The entrypoint waits until their advertisements are written.
docker run --detach --name "$container" --user 0:0 --entrypoint /bin/bash \
    -p 127.0.0.1::9094 -p 127.0.0.1::9096 -v "$fixture:/fixture:ro" apache/kafka:4.3.1 -ec '
    until test -f /fixture/ready; do sleep .1; done
    /opt/kafka/bin/kafka-storage.sh format --cluster-id MkU3OEVBNTcwNTJENDM2Qk --config /fixture/server.properties \
      --add-scram "SCRAM-SHA-256=[name=alice,password=mtls-fixture-password]" \
      --add-scram "SCRAM-SHA-512=[name=alice,password=mtls-fixture-password]" > /tmp/format.log
    exec /opt/kafka/bin/kafka-server-start.sh /fixture/server.properties' >/dev/null
tls_port=$(docker port "$container" 9094/tcp | sed 's/.*://')
secure_port=$(docker port "$container" 9096/tcp | sed 's/.*://')
sed -e "s/@TLS_PORT@/$tls_port/g" -e "s/@SECURE_PORT@/$secure_port/g" "$root/tests/fixtures/kafka-mtls/server.properties" > "$fixture/server.properties"
touch "$fixture/ready"
config="$fixture/client.properties"
cli() {
    timeout 30 "$binary" --bootstrap-server "$bootstrap" --command-config "$config" --timeout-ms 5000 --output json "$@"
}
properties() {
    local protocol=$1 mechanism=$2 identity=$3
    printf 'security.protocol=%s\nssl.ca.location=%s\nsocket.timeout.ms=5000\nmessage.timeout.ms=5000\n' "$protocol" "$fixture/server-ca.pem" > "$config"
    if [[ $protocol == SASL_SSL ]]; then
        printf 'sasl.mechanism=%s\nsasl.username=alice\nsasl.password=mtls-fixture-password\n' "$mechanism" >> "$config"
    fi
    if [[ $identity != missing ]]; then
        printf 'ssl.certificate.location=%s\nssl.key.location=%s\n' "$fixture/$identity.pem" "$fixture/$identity.key" >> "$config"
    fi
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
    if rg -q 'mtls-fixture-password|PRIVATE KEY' "$fixture/negative.log"; then
        echo "FAIL $label: secret in output" >&2
        return 1
    fi
    echo "PASS $label (exit $status)"
}
bootstrap="localhost:$tls_port"
properties SSL TLS client
ready=false
for ((attempt=0; attempt<60; attempt++)); do
    if cli topics list > /dev/null 2>&1; then ready=true; break; fi
    sleep 1
done
[[ $ready == true ]] || { echo 'mTLS broker readiness failed' >&2; exit 1; }
for mechanism in TLS PLAIN SCRAM-SHA-256 SCRAM-SHA-512; do
    if [[ $mechanism == TLS ]]; then
        protocol=SSL
        bootstrap="localhost:$tls_port"
    else
        protocol=SASL_SSL
        bootstrap="localhost:$secure_port"
    fi
    topic="mtls-${mechanism,,}"
    properties "$protocol" "$mechanism" client
    cli topics create --topic "$topic" --partitions 1 --replication-factor 1 > /dev/null
    cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' > /dev/null
    printf 'mutually-authenticated-record\n' | cli produce --topic "$topic" --sync > /dev/null
    cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 | rg -q 'mutually-authenticated-record'
    cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' > /dev/null
    echo "PASS mTLS/$mechanism admin produce consume protocol"
    for identity in missing wrong-client; do
        properties "$protocol" "$mechanism" "$identity"
        negative "mTLS/$mechanism $identity/admin" topics list
        negative "mTLS/$mechanism $identity/produce" produce --topic "$topic" --sync <<< denied
        negative "mTLS/$mechanism $identity/consume" consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000
        negative "mTLS/$mechanism $identity/protocol" configs describe --entity-type broker-loggers --entity-name 1
    done
done
echo 'PASS mutual TLS matrix: 4 positive combinations and 32 client-certificate refusals'
