#!/usr/bin/env bash
# Dedicated controller token authentication, without broker Metadata discovery.
set -euo pipefail
binary=$(realpath "${1:?usage: test-controller-token.sh KAFKA_BINARY}")
fixture=$(mktemp -d)
prefix="kafka-cli-controller-token-$$"
network="$prefix"
hmac=''
cleanup() {
    result=$?
    docker rm -fv "$prefix-controller" "$prefix-broker" >/dev/null 2>&1 || true
    docker network rm "$network" >/dev/null 2>&1 || true
    python3 - "$fixture" <<'PY'
import shutil, sys
shutil.rmtree(sys.argv[1])
PY
    exit "$result"
}
trap cleanup EXIT
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$fixture/ca.key" -out "$fixture/ca.pem" -days 1 -subj /CN=controller-token-ca >/dev/null 2>&1
openssl req -newkey rsa:2048 -nodes -keyout "$fixture/server.key" -out "$fixture/server.csr" -subj /CN=localhost >/dev/null 2>&1
printf 'subjectAltName=DNS:localhost,DNS:controller\nextendedKeyUsage=serverAuth\n' > "$fixture/extensions"
openssl x509 -req -in "$fixture/server.csr" -CA "$fixture/ca.pem" -CAkey "$fixture/ca.key" -CAcreateserial -out "$fixture/server.pem" -days 1 -extfile "$fixture/extensions" >/dev/null 2>&1
openssl pkcs12 -export -in "$fixture/server.pem" -inkey "$fixture/server.key" -out "$fixture/server.p12" -passout pass:fixture-store >/dev/null 2>&1
chmod 755 "$fixture"
chmod 644 "$fixture/server.p12"
docker network create "$network" >/dev/null
for role in controller broker; do
    [[ $role == controller ]] && port=9093 || port=9096
    docker run -d --name "$prefix-$role" --network "$network" --network-alias "$role" --user 0:0 \
        -e KAFKA_HEAP_OPTS='-Xms128m -Xmx256m' -p "127.0.0.1::$port" -v "$fixture:/fixture:ro" \
        --entrypoint /bin/bash apache/kafka:4.3.1 -ec '
        role=$1
        until test -f /fixture/ready; do sleep .1; done
        /opt/kafka/bin/kafka-storage.sh format --cluster-id MkU3OEVBNTcwNTJENDM2Qk --config /fixture/$role.properties \
          --add-scram "SCRAM-SHA-256=[name=alice,password=controller-token-password]" \
          --add-scram "SCRAM-SHA-512=[name=alice,password=controller-token-password]" >/tmp/format.log
        exec /opt/kafka/bin/kafka-server-start.sh /fixture/$role.properties' -- "$role" >/dev/null
done
controller_port=$(docker port "$prefix-controller" 9093/tcp | sed 's/.*://')
broker_port=$(docker port "$prefix-broker" 9096/tcp | sed 's/.*://')
for role in controller broker; do
    if [[ $role == controller ]]; then
        node=1
        listeners='CONTROLLER://:9093'
        advertised="CONTROLLER://localhost:$controller_port"
    else
        node=2
        listeners='INTERNAL://:9092,SECURE://:9096'
        advertised="INTERNAL://broker:9092,SECURE://localhost:$broker_port"
    fi
    cat > "$fixture/$role.properties" <<CONFIG
process.roles=$role
node.id=$node
controller.quorum.voters=1@controller:9093
controller.listener.names=CONTROLLER
listeners=$listeners
advertised.listeners=$advertised
listener.security.protocol.map=CONTROLLER:SASL_SSL,INTERNAL:PLAINTEXT,SECURE:SASL_SSL
inter.broker.listener.name=INTERNAL
sasl.mechanism.controller.protocol=PLAIN
sasl.enabled.mechanisms=PLAIN,SCRAM-SHA-256,SCRAM-SHA-512
listener.name.controller.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required username="internal" password="controller-token-internal" user_internal="controller-token-internal" user_alice="controller-token-password";
listener.name.controller.scram-sha-256.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
listener.name.controller.scram-sha-512.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
listener.name.secure.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_alice="controller-token-password";
listener.name.secure.scram-sha-256.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
listener.name.secure.scram-sha-512.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
ssl.keystore.type=PKCS12
ssl.keystore.location=/fixture/server.p12
ssl.keystore.password=fixture-store
ssl.key.password=fixture-store
ssl.truststore.type=PEM
ssl.truststore.location=/fixture/ca.pem
ssl.endpoint.identification.algorithm=HTTPS
log.dirs=/tmp/controller-token-data
offsets.topic.replication.factor=1
transaction.state.log.replication.factor=1
transaction.state.log.min.isr=1
authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer
super.users=User:alice;User:internal
allow.everyone.if.no.acl.found=false
delegation.token.secret.key=controller-token-signing-secret
CONFIG
done
touch "$fixture/ready"
config="$fixture/client.properties"
properties() {
    printf 'security.protocol=SASL_SSL\nssl.ca.location=%s\nsasl.mechanism=%s\nsasl.username=%s\nsasl.password=%s\nsasl.token.auth=%s\n' "$fixture/ca.pem" "$1" "$2" "$3" "$4" > "$config"
}
broker() { timeout 20 "$binary" --bootstrap-server "localhost:$broker_port" --command-config "$config" --timeout-ms 5000 --output json "$@"; }
controller() { timeout 20 "$binary" --command-config "$config" --timeout-ms 5000 --output json cluster --bootstrap-controller "localhost:$controller_port" "$@"; }
negative() {
    local label=$1 status=0
    controller api-versions > "$fixture/negative.log" 2>&1 || status=$?
    [[ $status != 0 && $status != 124 ]] || { echo "FAIL $label exit $status"; return 1; }
    if rg -q 'controller-token-password|controller-token-internal|controller-token-signing-secret|wrong-controller-hmac' "$fixture/negative.log" \
        || { [[ -n $hmac ]] && rg -Fq "$hmac" "$fixture/negative.log"; }; then
        echo "FAIL $label credential disclosure"; return 1
    fi
    rg -qi 'authenticat|SCRAM' "$fixture/negative.log" || { echo "FAIL $label lacks authentication error"; return 1; }
    echo "PASS controller $label rejected (exit $status)"
}
properties PLAIN alice controller-token-password false
ready=false
for ((attempt=0; attempt<60; attempt++)); do
    if broker topics list >/dev/null 2>&1 && controller api-versions > "$fixture/apis.json" 2>/dev/null; then ready=true; break; fi
    sleep 1
done
if [[ $ready != true ]]; then
    echo 'FAIL dedicated controller readiness' >&2
    for role in controller broker; do
        docker logs --tail 30 "$prefix-$role" 2>&1 | sed -E 's/controller-token-(password|internal|signing-secret)/[REDACTED]/g' >&2
    done
    exit 1
fi
echo 'PASS dedicated controller PLAIN readiness and ApiVersions'
broker delegation-tokens create --max-life-time-period 3600000 > "$fixture/token.json"
hmac=$(jq -er '.data[0].hmac' "$fixture/token.json")
token_id=$(jq -er '.data[0].token_id' "$fixture/token.json")
for mechanism in SCRAM-SHA-256 SCRAM-SHA-512; do
    properties "$mechanism" alice controller-token-password false
    controller api-versions | jq -e '.errors == [] and (.data | length) > 0' >/dev/null
    echo "PASS dedicated controller $mechanism password control"
    properties "$mechanism" "$token_id" "$hmac" true
    broker topics list | jq -e '.errors == []' >/dev/null
    controller api-versions > "$fixture/apis.json"
    jq -c '[.data[] | {api_key, min_version, max_version}]' "$fixture/apis.json"
    # Fetch is present for Raft replication; token management APIs are present
    # too. Produce and broker Metadata are absent on this actual listener.
    jq -e '.errors == [] and (.data | any(.api_key == 18)) and (.data | any(.api_key == 60)) and (.data | any(.api_key == 41)) and (.data | all(.api_key != 0 and .api_key != 3))' "$fixture/apis.json" >/dev/null
    controller cluster-id | jq -e '.errors == []' >/dev/null
    echo "PASS dedicated controller token $mechanism ApiVersions/DescribeCluster; Produce/Metadata absent"
    properties "$mechanism" "$token_id" wrong-controller-hmac true
    negative "$mechanism wrong HMAC"
    properties "$mechanism" "$token_id" "$hmac" false
    negative "$mechanism missing tokenauth"
done
properties PLAIN alice controller-token-password false
broker delegation-tokens expire --hmac "$hmac" --expiry-time-period -1 | jq -e '.errors == []' >/dev/null
for mechanism in SCRAM-SHA-256 SCRAM-SHA-512; do
    properties "$mechanism" "$token_id" "$hmac" true
    negative "$mechanism expired token"
done
echo 'PASS dedicated controller token: 2 mechanisms, real API scope and 6 authentication negatives'
