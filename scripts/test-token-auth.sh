#!/usr/bin/env bash
# Actual delegation-token SCRAM login in both native SDKs; no runtime bridge.
set -euo pipefail
binary=$(realpath "${1:?usage: test-token-auth.sh KAFKA_BINARY}")
mode=${2:-}
[[ -z $mode || $mode == --mtls ]] || { echo 'unknown fixture mode' >&2; exit 2; }
[[ -x $binary ]] || { echo 'Build the native kafka binary first' >&2; exit 1; }
root=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
container="kafka-cli-token-$$"
hmac=''
cleanup() {
    result=$?
    if ((result)); then
        docker logs --tail 50 "$container" 2>&1 | sed -e 's/token-fixture-password/[REDACTED]/g' -e 's/token-fixture-signing-secret/[REDACTED]/g' >&2 || true
    fi
    docker rm --force --volumes "$container" >/dev/null 2>&1 || true
    python3 - "$fixture" <<'PY'
import shutil, sys
shutil.rmtree(sys.argv[1])
PY
    exit "$result"
}
trap cleanup EXIT
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$fixture/ca.key" -out "$fixture/ca.pem" -days 1 -subj /CN=token-fixture-ca >/dev/null 2>&1
openssl req -newkey rsa:2048 -nodes -keyout "$fixture/server.key" -out "$fixture/server.csr" -subj /CN=localhost >/dev/null 2>&1
printf 'subjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\n' > "$fixture/extensions"
openssl x509 -req -in "$fixture/server.csr" -CA "$fixture/ca.pem" -CAkey "$fixture/ca.key" -CAcreateserial -out "$fixture/server.pem" -days 1 -extfile "$fixture/extensions" >/dev/null 2>&1
openssl pkcs12 -export -in "$fixture/server.pem" -inkey "$fixture/server.key" -certfile "$fixture/ca.pem" -out "$fixture/server.p12" -passout pass:fixture-store >/dev/null 2>&1
chmod 755 "$fixture"
chmod 644 "$fixture/server.p12"
if [[ $mode == --mtls ]]; then
    for issuer in client-ca rogue-client-ca; do
        openssl req -x509 -newkey rsa:2048 -nodes -keyout "$fixture/$issuer.key" -out "$fixture/$issuer.pem" -days 1 -subj "/CN=$issuer" >/dev/null 2>&1
    done
    for identity in client wrong-client; do
        [[ $identity == client ]] && signer=client-ca || signer=rogue-client-ca
        openssl req -newkey rsa:2048 -nodes -keyout "$fixture/$identity.key" -out "$fixture/$identity.csr" -subj /CN=alice >/dev/null 2>&1
        printf 'extendedKeyUsage=clientAuth\n' > "$fixture/client.ext"
        openssl x509 -req -in "$fixture/$identity.csr" -CA "$fixture/$signer.pem" -CAkey "$fixture/$signer.key" -CAcreateserial -out "$fixture/$identity.pem" -days 1 -extfile "$fixture/client.ext" >/dev/null 2>&1
    done
fi
docker run --detach --name "$container" --user 0:0 --entrypoint /bin/bash \
    -p 127.0.0.1::9094 -p 127.0.0.1::9096 -v "$fixture:/fixture:ro" apache/kafka:4.3.1 -ec '
    until test -f /fixture/ready; do sleep .1; done
    /opt/kafka/bin/kafka-storage.sh format --cluster-id MkU3OEVBNTcwNTJENDM2Qk --config /fixture/server.properties > /tmp/format.log
    exec /opt/kafka/bin/kafka-server-start.sh /fixture/server.properties' >/dev/null
sasl_port=$(docker port "$container" 9094/tcp | sed 's/.*://')
secure_port=$(docker port "$container" 9096/tcp | sed 's/.*://')
sed -e "s/@SASL_PORT@/$sasl_port/g" -e "s/@SECURE_PORT@/$secure_port/g" "$root/tests/fixtures/kafka-token/server.properties" > "$fixture/server.properties"
if [[ $mode == --mtls ]]; then
    printf 'ssl.truststore.type=PEM\nssl.truststore.location=/fixture/client-ca.pem\nlistener.name.secure.ssl.client.auth=required\n' >> "$fixture/server.properties"
fi
touch "$fixture/ready"
issuer="$fixture/issuer.properties"
printf 'security.protocol=SASL_SSL\nssl.ca.location=%s\nsasl.mechanism=PLAIN\nsasl.username=alice\nsasl.password=token-fixture-password\nsocket.timeout.ms=5000\nmessage.timeout.ms=5000\n' "$fixture/ca.pem" > "$issuer"
if [[ $mode == --mtls ]]; then
    printf 'ssl.certificate.location=%s\nssl.key.location=%s\n' "$fixture/client.pem" "$fixture/client.key" >> "$issuer"
fi
config="$issuer"
bootstrap="localhost:$secure_port"
cli() { timeout 30 "$binary" --bootstrap-server "$bootstrap" --command-config "$config" --timeout-ms 5000 --output json "$@"; }
negative() {
    local label=$1 expected=$2
    shift 2
    local status=0
    cli "$@" > "$fixture/negative.log" 2>&1 || status=$?
    if ((status == 0 || status == 124)); then echo "FAIL $label: exit $status" >&2; return 1; fi
    if rg -q 'token-fixture-password|token-fixture-signing-secret|wrong-token-hmac' "$fixture/negative.log" \
        || { [[ -n $hmac ]] && rg -Fq -- "$hmac" "$fixture/negative.log"; }; then
        echo "FAIL $label: credential disclosure" >&2; return 1
    fi
    if [[ $expected != any ]] && ! rg -q -- "$expected" "$fixture/negative.log"; then
        echo "FAIL $label: expected broker error $expected" >&2; return 1
    fi
    echo "PASS $label (exit $status)"
}
properties() {
    printf 'security.protocol=%s\nssl.ca.location=%s\nsasl.mechanism=%s\nsasl.username=%s\nsasl.password=%s\nsasl.token.auth=%s\nsocket.timeout.ms=5000\nmessage.timeout.ms=5000\n' "$1" "$fixture/ca.pem" "$2" "$token_id" "${3:-$hmac}" "${4:-true}" > "$config"
    if [[ $mode == --mtls ]]; then
        local identity=${5:-client}
        if [[ $identity != missing ]]; then
            printf 'ssl.certificate.location=%s\nssl.key.location=%s\n' "$fixture/$identity.pem" "$fixture/$identity.key" >> "$config"
        fi
    fi
}
ready=false
for ((attempt=0; attempt<60; attempt++)); do
    if cli topics list > /dev/null 2>&1; then ready=true; break; fi
    sleep 1
done
[[ $ready == true ]] || { echo 'token fixture readiness failed' >&2; exit 1; }
# Token mutations commit on the controller before the broker's token cache must
# have applied them. Wait for an actual describe predicate, not a fixed delay or
# retries of failed mutations. Any describe/API/auth error remains a failure.
wait_token_visibility() {
    local expected=$1 deadline=$((SECONDS + 15)) attempts=0 remaining
    local state="$fixture/token-visibility.json"
    while ((SECONDS < deadline)); do
        remaining=$((deadline - SECONDS))
        attempts=$((attempts + 1))
        (umask 077; timeout "$remaining" "$binary" --bootstrap-server "$bootstrap" \
            --command-config "$config" --timeout-ms "$((remaining < 5 ? remaining * 1000 : 5000))" \
            --output json delegation-tokens describe > "$state") || {
            echo "FAIL token $expected visibility: describe failed" >&2; return 1;
        }
        jq -e '.errors == [] and (.data | type) == "array"' "$state" > /dev/null || {
            echo "FAIL token $expected visibility: invalid describe result" >&2; return 1;
        }
        if jq -e --arg id "$token_id" --arg expected "$expected" \
            '(.data | any(.token_id == $id)) == ($expected == "present")' "$state" > /dev/null; then
            echo "PASS token $expected visibility ($attempts describe attempts)"
            return 0
        fi
        sleep .1
    done
    echo "FAIL token $expected visibility: 15s deadline expired" >&2
    return 1
}
cli delegation-tokens create --max-life-time-period 3600000 > "$fixture/token.json"
hmac=$(jq -er '.data[0].hmac' "$fixture/token.json")
token_id=$(jq -er '.data[0].token_id' "$fixture/token.json")
wait_token_visibility present
cli delegation-tokens renew --hmac "$hmac" --renew-time-period 3600000 | jq -e '.errors == [] and .data.expiry_timestamp_ms > 0' > /dev/null
config="$fixture/token.properties"
protocols=(SASL_PLAINTEXT SASL_SSL)
[[ $mode != --mtls ]] || protocols=(SASL_SSL)
for protocol in "${protocols[@]}"; do
    [[ $protocol == SASL_SSL ]] && bootstrap="localhost:$secure_port" || bootstrap="localhost:$sasl_port"
    for mechanism in SCRAM-SHA-256 SCRAM-SHA-512; do
        properties "$protocol" "$mechanism"
        topic="token-${protocol,,}-${mechanism,,}"
        cli topics create --topic "$topic" --partitions 1 --replication-factor 1 > /dev/null
        cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' > /dev/null
        printf 'delegated-native-message\n' | cli produce --topic "$topic" --sync > /dev/null
        cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 | rg -q delegated-native-message
        cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' > /dev/null
        echo "PASS token/$protocol/$mechanism admin produce consume protocol"
        if [[ $mode == --mtls ]]; then
            for identity in missing wrong-client; do
                properties "$protocol" "$mechanism" "$hmac" true "$identity"
                negative "token+mTLS/$mechanism $identity/admin" any topics list
                negative "token+mTLS/$mechanism $identity/produce" any produce --topic "$topic" --sync <<< denied
                negative "token+mTLS/$mechanism $identity/consume" any consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000
                negative "token+mTLS/$mechanism $identity/protocol" any api-versions
            done
            properties "$protocol" "$mechanism"
        fi
        negative "token/$protocol/$mechanism create from token session" DelegationTokenRequestNotAllowed delegation-tokens create --max-life-time-period 60000
        negative "token/$protocol/$mechanism describe from token session" DelegationTokenRequestNotAllowed delegation-tokens describe
        properties "$protocol" "$mechanism" wrong-token-hmac
        negative "token/$protocol/$mechanism wrong-HMAC/admin" any topics list
        negative "token/$protocol/$mechanism wrong-HMAC/produce" any produce --topic "$topic" --sync <<< denied
        negative "token/$protocol/$mechanism wrong-HMAC/consume" any consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000
        negative "token/$protocol/$mechanism wrong-HMAC/protocol" any api-versions
        properties "$protocol" "$mechanism" "$hmac" false
        negative "token/$protocol/$mechanism missing-token-extension/admin" any topics list
        negative "token/$protocol/$mechanism missing-token-extension/protocol" any api-versions
    done
done
config="$issuer"
bootstrap="localhost:$secure_port"
cli delegation-tokens expire --hmac "$hmac" --expiry-time-period -1 | jq -e '.errors == []' > /dev/null
wait_token_visibility absent
config="$fixture/token.properties"
for protocol in "${protocols[@]}"; do
    [[ $protocol == SASL_SSL ]] && bootstrap="localhost:$secure_port" || bootstrap="localhost:$sasl_port"
    for mechanism in SCRAM-SHA-256 SCRAM-SHA-512; do
        properties "$protocol" "$mechanism"
        topic="token-${protocol,,}-${mechanism,,}"
        negative "token/$protocol/$mechanism expired/admin" any topics list
        negative "token/$protocol/$mechanism expired/produce" any produce --topic "$topic" --sync <<< denied
        negative "token/$protocol/$mechanism expired/consume" any consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000
        negative "token/$protocol/$mechanism expired/protocol" any api-versions
    done
done
if [[ $mode == --mtls ]]; then
    echo 'PASS token+mTLS create/renew/login/expire: 2 positive combinations and 40 negative checks'
else
    echo 'PASS delegation token create/renew/login/expire: 4 positive combinations and 48 negative checks'
fi
