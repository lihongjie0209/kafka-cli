#!/usr/bin/env bash
# Client certificates through librdkafka and the Rust protocol transport.
set -euo pipefail
binary=$(realpath "${1:?usage: test-jks.sh KAFKA_BINARY}")
mode=${2:-}
[[ -z $mode || $mode == --alias-only || $mode == --formats-only || $mode == --pem-only || $mode == --algorithms-only || $mode == --server-key-only ]] || { echo 'unknown fixture mode' >&2; exit 2; }
server_key=default
if [[ $mode == --server-key-only ]]; then
    server_key=${NATIVE_TLS_SERVER_KEY:-ed448}
    [[ $server_key == ed25519 || $server_key == ed448 || $server_key == rsa-pss || $server_key == dsa ]] || { echo 'unknown server key oracle' >&2; exit 2; }
fi
[[ -x $binary ]] || { echo 'Build the native kafka binary first' >&2; exit 1; }
root=$(cd "$(dirname "$0")/.." && pwd)
fixture=$(mktemp -d)
container="kafka-cli-jks-$$"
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
    if [[ $name == server && $server_key != default ]]; then
        case $server_key in
            ed25519|ed448) openssl genpkey -algorithm "${server_key^^}" -out "$fixture/$name.key" >/dev/null 2>&1 ;;
            rsa-pss) openssl genpkey -algorithm RSA-PSS -pkeyopt rsa_keygen_bits:2048 -out "$fixture/$name.key" >/dev/null 2>&1 ;;
            dsa)
                openssl genpkey -genparam -algorithm DSA -pkeyopt dsa_paramgen_bits:2048 -out "$fixture/server-dsa.params" >/dev/null 2>&1
                openssl genpkey -paramfile "$fixture/server-dsa.params" -out "$fixture/$name.key" >/dev/null 2>&1 ;;
        esac
        openssl req -new -key "$fixture/$name.key" -out "$fixture/$name.csr" -subj "/CN=$subject" >/dev/null 2>&1
    else
        openssl req -newkey rsa:2048 -nodes -keyout "$fixture/$name.key" -out "$fixture/$name.csr" -subj "/CN=$subject" >/dev/null 2>&1
    fi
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
openssl ecparam -name prime256v1 -genkey -noout -out "$fixture/ec-client.key"
openssl req -new -key "$fixture/ec-client.key" -out "$fixture/ec-client.csr" -subj /CN=alice >/dev/null 2>&1
openssl x509 -req -in "$fixture/ec-client.csr" -CA "$fixture/client-ca.pem" -CAkey "$fixture/client-ca.key" -CAcreateserial -out "$fixture/ec-client.pem" -days 1 -extfile "$fixture/client.ext" >/dev/null 2>&1
for identity in client wrong-client ec-client; do
    openssl pkcs12 -export -in "$fixture/$identity.pem" -inkey "$fixture/$identity.key" -certfile "$fixture/client-ca.pem" -out "$fixture/$identity.p12" -passout pass:fixture-store >/dev/null 2>&1
done
java "$root/tests/fixtures/kafka-jks/StoreOracle.java" "$fixture"
if [[ $mode == --formats-only ]]; then
    # OpenSSL is a test oracle only. Passwords travel via stdin; generated PFX
    # files contain encrypted keys, never a runtime plaintext conversion.
    for variant in empty unicode; do
        [[ $variant == empty ]] && password='' || password='密碼🔑'
        openssl pkcs12 -export -in "$fixture/client.pem" -inkey "$fixture/client.key" \
            -certfile "$fixture/client-ca.pem" -name rsa-client \
            -out "$fixture/client-$variant.pkcs12" -passout stdin <<< "$password" >/dev/null 2>&1
    done
    java "$root/tests/fixtures/kafka-jks/NativeStoreOracle.java" --inspect-native "$fixture"
fi
# Only encrypted, synthetic test oracle stores are exported for parser tests.
if [[ -n ${JKS_ORACLE_EXPORT_DIR:-} ]]; then
    mkdir -p "$JKS_ORACLE_EXPORT_DIR"
    for store in server-ca client-unicode ec-client-unicode; do
        base64 -w 76 "$fixture/$store.jks" > "$JKS_ORACLE_EXPORT_DIR/$store.b64"
    done
fi
openssl pkcs12 -export -in "$fixture/server.pem" -inkey "$fixture/server.key" -certfile "$fixture/server-ca.pem" -out "$fixture/server.p12" -passout pass:fixture-store >/dev/null 2>&1
chmod 755 "$fixture"
chmod 644 "$fixture/server.p12" "$fixture/client-ca.pem"
# Docker chooses host ports. The entrypoint waits until their advertisements are written.
docker run --detach --name "$container" --user 0:0 --entrypoint /bin/bash \
    -p 127.0.0.1::9094 -p 127.0.0.1::9095 -p 127.0.0.1::9096 -v "$fixture:/fixture:ro" apache/kafka:4.3.1 -ec '
    until test -f /fixture/ready; do sleep .1; done
    /opt/kafka/bin/kafka-storage.sh format --cluster-id MkU3OEVBNTcwNTJENDM2Qk --config /fixture/server.properties \
      --add-scram "SCRAM-SHA-256=[name=alice,password=mtls-fixture-password]" \
      --add-scram "SCRAM-SHA-512=[name=alice,password=mtls-fixture-password]" > /tmp/format.log
    exec /opt/kafka/bin/kafka-server-start.sh /fixture/server.properties' >/dev/null
plain_tls_port=$(docker port "$container" 9095/tcp | sed 's/.*://')
tls_port=$(docker port "$container" 9094/tcp | sed 's/.*://')
secure_port=$(docker port "$container" 9096/tcp | sed 's/.*://')
sed -e "s/@TLS_PORT@/$tls_port/g" -e "s/@SECURE_PORT@/$secure_port/g" "$root/tests/fixtures/kafka-mtls/server.properties" > "$fixture/server.properties"
sed -i -e 's/MTLS:\/\/:9094/MTLS:\/\/:9094,TLS:\/\/:9095/' \
    -e "s/MTLS:\/\/localhost:$tls_port/MTLS:\/\/localhost:$tls_port,TLS:\/\/localhost:$plain_tls_port/" \
    -e 's/MTLS:SSL/MTLS:SSL,TLS:SSL/' "$fixture/server.properties"
printf 'listener.name.tls.ssl.client.auth=none\n' >> "$fixture/server.properties"
if [[ $mode == --algorithms-only ]]; then
    # DSA signatures are valid for TLS1.2, absent from TLS1.3. Dedicated listener
    # limits are a test oracle, never a product cipher/security-level change.
    printf 'listener.name.mtls.ssl.enabled.protocols=TLSv1.2\nlistener.name.secure.ssl.enabled.protocols=TLSv1.3\n' >> "$fixture/server.properties"
fi
if [[ $server_key == dsa ]]; then
    printf 'ssl.enabled.protocols=TLSv1.2\n' >> "$fixture/server.properties"
    printf 'ssl.cipher.suites=TLS_DHE_DSS_WITH_AES_128_GCM_SHA256,TLS_DHE_DSS_WITH_AES_256_GCM_SHA384\n' >> "$fixture/server.properties"
fi
touch "$fixture/ready"
config="$fixture/client.properties"
cli() {
    timeout 30 "$binary" --bootstrap-server "$bootstrap" --command-config "$config" --timeout-ms 5000 --output json "$@"
}
properties() {
    local identity=$1 ca=${2:-server-ca} storepass=${3:-jks-store-password} keypass=${4:-jks-key-password}
    local keystorepass=jks-store-password
    if [[ $identity == unicode-client ]]; then
        identity=client-unicode
        keystorepass='\u5bc6\u78bc\ud83d\udd11'
        keypass=${4:-'\u9375\ud83d\udd10'}
    fi
    printf 'security.protocol=SSL\nssl.truststore.type=JKS\nssl.truststore.location=%s\nssl.truststore.password=%s\nsocket.timeout.ms=5000\nmessage.timeout.ms=5000\n' "$fixture/$ca.jks" "$storepass" > "$config"
    if [[ $identity != missing ]]; then
        printf 'ssl.keystore.type=JKS\nssl.keystore.location=%s\nssl.keystore.password=%s\nssl.key.password=%s\n' "$fixture/$identity.jks" "$keystorepass" "$keypass" >> "$config"
    fi
    if [[ $server_key == dsa ]]; then
        printf 'ssl.cipher.suites=DHE-DSS-AES128-GCM-SHA256:DHE-DSS-AES256-GCM-SHA384\n' >> "$config"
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
    if rg -q 'mtls-fixture-password|jks-store-password|jks-key-password|rsa-key-password|ec-key-password|rogue-key-password|wrong-jks-password|fixture-store|PRIVATE KEY|密碼|鍵' "$fixture/negative.log" \
        || rg -Fq '\u5bc6' "$fixture/negative.log" || rg -Fq '\u9375' "$fixture/negative.log"; then
        echo "FAIL $label: secret in output" >&2
        return 1
    fi
    echo "PASS $label (exit $status)"
}
bootstrap="localhost:$tls_port"
properties client
ready=false
for ((attempt=0; attempt<60; attempt++)); do
    if cli topics list > /dev/null 2>&1; then ready=true; break; fi
    sleep 1
done
[[ $ready == true ]] || { echo 'JKS broker readiness failed' >&2; exit 1; }
paths() {
    local label=$1
    negative "$label/admin" topics list
    negative "$label/produce" produce --topic "$topic" --sync <<< denied
    negative "$label/consume" consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000
    negative "$label/protocol" configs describe --entity-type broker-loggers --entity-name 1
}
if [[ $mode == --server-key-only ]]; then
    bootstrap="localhost:$plain_tls_port"
    for kind in JKS PKCS12 PEM inline; do
        printf 'security.protocol=SSL\nsocket.timeout.ms=5000\nmessage.timeout.ms=5000\n' > "$config"
        case $kind in
            JKS|PKCS12) printf 'ssl.truststore.type=%s\nssl.truststore.location=%s\nssl.truststore.password=jks-store-password\n' "$kind" "$fixture/server-ca.${kind,,}" >> "$config" ;;
            PEM) printf 'ssl.ca.location=%s\n' "$fixture/server-ca.pem" >> "$config" ;;
            inline) python3 - "$fixture/server-ca.pem" >> "$config" <<'PY'
import pathlib, sys
print('ssl.ca.pem=' + pathlib.Path(sys.argv[1]).read_text().replace('\n', '\\n'))
PY
                ;;
        esac
        if [[ $server_key == dsa ]]; then
            printf 'ssl.cipher.suites=DHE-DSS-AES128-GCM-SHA256:DHE-DSS-AES256-GCM-SHA384\n' >> "$config"
        fi
        topic="server-key-$server_key-${kind,,}"
        cli topics create --topic "$topic" --partitions 1 --replication-factor 1 >/dev/null
        printf 'server-key-record\n' | cli produce --topic "$topic" --sync >/dev/null
        cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' >/dev/null
        cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 | rg -q server-key-record
        cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' >/dev/null
        echo "PASS native server key/$server_key/$kind no-client-identity admin produce consume protocol"
    done
    properties missing rogue-ca
    paths "native-server-key/$server_key/untrusted-server"
    properties missing
    bootstrap="127.0.0.1:$plain_tls_port"
    paths "native-server-key/$server_key/hostname-mismatch"
    echo "PASS native server key/$server_key: 4 positive combinations and 8 negative checks"
    exit 0
fi
if [[ $mode == --algorithms-only ]]; then
    openssl genpkey -algorithm ED25519 -out "$fixture/ed25519.key" >/dev/null 2>&1
    openssl genpkey -algorithm ED448 -out "$fixture/ed448.key" >/dev/null 2>&1
    openssl genpkey -algorithm RSA-PSS -pkeyopt rsa_keygen_bits:2048 -out "$fixture/rsa-pss.key" >/dev/null 2>&1
    openssl genpkey -genparam -algorithm DSA -pkeyopt dsa_paramgen_bits:2048 -out "$fixture/dsa.params" >/dev/null 2>&1
    openssl genpkey -paramfile "$fixture/dsa.params" -out "$fixture/dsa.key" >/dev/null 2>&1
    for identity in ed25519 ed448 rsa-pss dsa; do
        openssl req -new -key "$fixture/$identity.key" -out "$fixture/$identity.csr" -subj /CN=alice >/dev/null 2>&1
        openssl x509 -req -in "$fixture/$identity.csr" -CA "$fixture/client-ca.pem" -CAkey "$fixture/client-ca.key" -CAcreateserial \
            -out "$fixture/$identity.pem" -days 1 -extfile "$fixture/client.ext" >/dev/null 2>&1
        openssl pkcs12 -export -in "$fixture/$identity.pem" -inkey "$fixture/$identity.key" -certfile "$fixture/client-ca.pem" \
            -name identity -macalg sha224 -out "$fixture/$identity.p12" -passout pass:fixture-store >/dev/null 2>&1
    done
    java "$root/tests/fixtures/kafka-jks/KeyAlgorithmOracle.java" "$fixture" ed25519 ed448 rsa-pss dsa
    for prf in hmacWithSHA224 hmacWithSHA512-224 hmacWithSHA512-256; do
        openssl pkcs8 -topk8 -in "$fixture/ed25519.key" -v2 aes-256-cbc -v2prf "$prf" -iter 10000 \
            -passout pass:jks-key-password -outform DER -out "$fixture/$prf.der" >/dev/null 2>&1 \
            || { echo "OpenSSL PRF oracle unavailable: $prf" >&2; exit 1; }
    done
    if [[ -n ${KEY_ALGORITHM_ORACLE_EXPORT_DIR:-} ]]; then
        mkdir -p "$KEY_ALGORITHM_ORACLE_EXPORT_DIR"
        cp "$fixture/client-ca.pem" "$KEY_ALGORITHM_ORACLE_EXPORT_DIR/"
        for prf in hmacWithSHA224 hmacWithSHA512-224 hmacWithSHA512-256; do
            base64 -w 64 "$fixture/$prf.der" > "$KEY_ALGORITHM_ORACLE_EXPORT_DIR/$prf.b64"
        done
        for identity in ed25519 ed448 rsa-pss dsa; do
            cp "$fixture/$identity.sha256" "$KEY_ALGORITHM_ORACLE_EXPORT_DIR/"
            for kind in jks jceks pkcs12; do
                base64 -w 64 "$fixture/$identity.$kind" > "$KEY_ALGORITHM_ORACLE_EXPORT_DIR/$identity.$kind.b64"
            done
            base64 -w 64 "$fixture/$identity.p12" > "$KEY_ALGORITHM_ORACLE_EXPORT_DIR/$identity.native-pkcs12.b64"
        done
    fi
    algorithm_properties() {
        local identity=$1 kind=$2 password=${3-jks-key-password}
        printf 'security.protocol=SSL\nssl.ca.location=%s\nsocket.timeout.ms=5000\nmessage.timeout.ms=5000\n' "$fixture/server-ca.pem" > "$config"
        if [[ $kind == PEM ]]; then
            printf 'ssl.certificate.location=%s\nssl.key.location=%s\n' "$fixture/$identity.pem" "$fixture/$identity.key" >> "$config"
        elif [[ $kind == PKCS12-native ]]; then
            printf 'ssl.keystore.type=PKCS12\nssl.keystore.location=%s\nssl.keystore.password=fixture-store\nssl.key.password=fixture-store\nssl.keystore.alias=identity\n' "$fixture/$identity.p12" >> "$config"
        else
            printf 'ssl.keystore.type=%s\nssl.keystore.location=%s\nssl.keystore.password=fixture-store\nssl.key.password=%s\nssl.keystore.alias=identity\n' \
                "$kind" "$fixture/$identity.${kind,,}" "$password" >> "$config"
        fi
    }
    for identity in ed25519 ed448 rsa-pss dsa; do
        for kind in JKS JCEKS PKCS12 PKCS12-native PEM; do
            topic="key-$identity-${kind,,}"
            algorithm_properties "$identity" "$kind"
            cli topics create --topic "$topic" --partitions 1 --replication-factor 1 >/dev/null
            printf 'native-key-record\n' | cli produce --topic "$topic" --sync >/dev/null
            cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' >/dev/null
            cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 | rg -q native-key-record
            cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' >/dev/null
            echo "PASS native key/$identity/$kind TLS1.2 admin produce consume protocol"
        done
        algorithm_properties "$identity" JKS wrong-jks-password
        paths "native-key/$identity/wrong-key-password"
    done
    bootstrap="localhost:$secure_port"
    algorithm_properties rsa-pss PEM
    printf 'security.protocol=SASL_SSL\nsasl.mechanisms=PLAIN\nsasl.username=alice\nsasl.password=mtls-fixture-password\n' >> "$config"
    topic=key-rsa-pss-tls13-control
    cli topics create --topic "$topic" --partitions 1 --replication-factor 1 >/dev/null
    printf 'tls13-control-record\n' | cli produce --topic "$topic" --sync >/dev/null
    cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' >/dev/null
    cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 | rg -q tls13-control-record
    cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' >/dev/null
    echo 'PASS native key/RSA-PSS/TLS1.3-control admin produce consume protocol'
    algorithm_properties dsa PEM
    printf 'security.protocol=SASL_SSL\nsasl.mechanisms=PLAIN\nsasl.username=alice\nsasl.password=mtls-fixture-password\n' >> "$config"
    paths 'native-key/DSA/TLS1.3-service-rejection'
    # The SDK pool may summarize the client error as no available broker.
    # Require independent broker TLS failure evidence as well as the successful
    # RSA-PSS control on this exact TLS1.3/SASL listener and the four refusals.
    docker logs "$container" > "$fixture/ssl-policy.log" 2>&1
    rg -q 'Failed authentication .*SSL handshake failed' "$fixture/ssl-policy.log"
    echo 'PASS native key algorithms: 21 positive combinations and 20 negative checks; DSA TLS1.3 rejected with TLS1.3 RSA-PSS control'
    exit 0
fi
if [[ $mode == --pem-only ]]; then
    pem_properties() {
        python3 - "$fixture" "$config" "$1" "${2:-client}" "${3:-server-ca}" "${4:-jks-key-password}" <<'PY'
import pathlib, sys
root, output, mode, identity, ca, password = sys.argv[1:]
root = pathlib.Path(root)
def escape(value):
    return value.replace('\\', '\\\\').replace('\n', '\\n').replace('\r', '\\r')
values = {'security.protocol': 'SSL', 'socket.timeout.ms': '5000', 'message.timeout.ms': '5000'}
if mode == 'inline':
    values['ssl.ca.pem'] = (root / (ca + '.pem')).read_text()
    values['ssl.certificate.pem'] = (root / (identity + '.pem')).read_text()
    values['ssl.key.pem'] = (root / (identity + '.encrypted.pem')).read_text()
else:
    values['ssl.ca.location'] = str(root / (ca + '.pem'))
    values['ssl.certificate.location'] = str(root / (identity + '.pem'))
    values['ssl.key.location'] = str(root / (identity + '.encrypted.pem'))
values['ssl.key.password'] = password
pathlib.Path(output).write_text(''.join(key + '=' + escape(value) + '\n' for key, value in values.items()))
PY
    }
    for identity in client ec-client wrong-client; do
        openssl pkcs8 -topk8 -in "$fixture/$identity.key" -out "$fixture/$identity.encrypted.pem" \
            -v2 aes-256-cbc -passout pass:jks-key-password >/dev/null 2>&1
    done
    for mode in inline location; do
        for identity in client ec-client; do
            topic="pem-$mode-$identity"
            pem_properties "$mode" "$identity"
            cli topics create --topic "$topic" --partitions 1 --replication-factor 1 >/dev/null
            printf 'pem-in-memory-record\n' | cli produce --topic "$topic" --sync >/dev/null
            cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' >/dev/null
            cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 | rg -q pem-in-memory-record
            cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' >/dev/null
            echo "PASS PEM/$mode/$identity admin produce consume protocol"
        done
        pem_properties "$mode" client server-ca wrong-jks-password
        paths "PEM/$mode/wrong-key-password"
        pem_properties "$mode" client rogue-ca
        paths "PEM/$mode/untrusted-server"
        pem_properties "$mode" wrong-client
        paths "PEM/$mode/untrusted-client"
        pem_properties "$mode" client
        bootstrap="127.0.0.1:$tls_port"
        paths "PEM/$mode/hostname-mismatch"
        bootstrap="localhost:$tls_port"
    done
    echo 'PASS encrypted PEM: 4 positive combinations and 32 negative checks'
    exit 0
fi
if [[ $mode == --alias-only ]]; then
    for identity in rsa ec; do
        properties multi-key server-ca jks-store-password "$identity-key-password"
        [[ $identity == rsa ]] && alias=RSA-CLIENT || alias=eC-cLiEnT
        printf 'ssl.keystore.alias=%s\n' "$alias" >> "$config"
        topic="jks-alias-$identity"
        cli topics create --topic "$topic" --partitions 1 --replication-factor 1 > /dev/null
        printf 'jks-alias-record\n' | cli produce --topic "$topic" --sync > /dev/null
        # The acknowledged record also confirms broker metadata application;
        # CreateTopics alone need not make a new topic immediately describable.
        cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' > /dev/null
        cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 | rg -q jks-alias-record
        cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' > /dev/null
        echo "PASS JKS alias/$identity admin produce consume protocol"
    done
    properties multi-key server-ca jks-store-password rsa-key-password
    paths multi-key/missing-selection
    for alias in missing cert-only EC-CLIENT; do
        properties multi-key server-ca jks-store-password rsa-key-password
        printf 'ssl.keystore.alias=%s\n' "$alias" >> "$config"
        paths "multi-key/$alias"
    done
    properties multi-key server-ca jks-store-password wrong-jks-password
    printf 'ssl.keystore.alias=rsa-client\n' >> "$config"
    paths multi-key/wrong-selected-key-password
    properties multi-key server-ca wrong-jks-password rsa-key-password
    printf 'ssl.keystore.alias=rsa-client\n' >> "$config"
    paths multi-key/wrong-store-password
    properties multi-key server-ca jks-store-password rogue-key-password
    printf 'ssl.keystore.alias=untrusted\n' >> "$config"
    paths multi-key/untrusted-selected-client
    echo 'PASS JKS alias matrix: 2 positive combinations and 28 negative checks'
    exit 0
fi
if [[ $mode == --formats-only ]]; then
    format_properties() {
        local kind=$1 alias=$2 keypass=$3 ca=${4:-server-ca} storepass=${5-jks-store-password}
        printf 'security.protocol=SSL\nssl.truststore.type=%s\nssl.truststore.location=%s\nssl.truststore.password=%s\nssl.keystore.type=%s\nssl.keystore.location=%s\nssl.keystore.password=%s\nssl.key.password=%s\nssl.keystore.alias=%s\nsocket.timeout.ms=5000\nmessage.timeout.ms=5000\n' \
            "$kind" "$fixture/$ca.${kind,,}" jks-store-password "$kind" "$fixture/multi-key.${kind,,}" "$storepass" "$keypass" "$alias" > "$config"
    }
    format_positive() {
        local label=$1
        topic="store-${label,,}"
        cli topics create --topic "$topic" --partitions 1 --replication-factor 1 > /dev/null
        printf 'native-store-record\n' | cli produce --topic "$topic" --sync > /dev/null
        cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' > /dev/null
        cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 | rg -q native-store-record
        cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' > /dev/null
        echo "PASS $label admin produce consume protocol"
    }
    for kind in JCEKS PKCS12; do
        for identity in rsa ec; do
            format_properties "$kind" "${identity^^}-CLIENT" "$identity-key-password"
            format_positive "$kind-$identity"
        done
        for alias in missing cert-only EC-CLIENT; do
            format_properties "$kind" "$alias" rsa-key-password
            paths "$kind/$alias"
        done
        format_properties "$kind" rsa-client rsa-key-password
        sed -i '/^ssl.keystore.alias=/d' "$config"
        paths "$kind/missing-selection"
        format_properties "$kind" rsa-client wrong-jks-password
        paths "$kind/wrong-key-password"
        format_properties "$kind" rsa-client rsa-key-password server-ca wrong-jks-password
        paths "$kind/wrong-store-password"
        format_properties "$kind" untrusted rogue-key-password
        paths "$kind/untrusted-selected-client"
        format_properties "$kind" rsa-client rsa-key-password rogue-ca
        paths "$kind/untrusted-server"
    done
    for variant in empty unicode; do
        [[ $variant == empty ]] && password='' || password='\u5bc6\u78bc\ud83d\udd11'
        format_properties PKCS12 RSA-CLIENT "$password" server-ca "$password"
        sed -i "s|$fixture/multi-key.pkcs12|$fixture/client-$variant.pkcs12|" "$config"
        format_positive "PKCS12-$variant"
        sed -i 's/^ssl.key.password=.*/ssl.key.password=wrong-jks-password/' "$config"
        paths "PKCS12-$variant/wrong-key-password"
        format_properties PKCS12 RSA-CLIENT "$password" server-ca wrong-jks-password
        sed -i "s|$fixture/multi-key.pkcs12|$fixture/client-$variant.pkcs12|" "$config"
        paths "PKCS12-$variant/wrong-store-password"
    done
    echo 'PASS native TLS stores: 6 positive combinations and 80 negative checks'
    exit 0
fi
for identity in missing client ec-client unicode-client; do
    if [[ $identity == missing ]]; then
        bootstrap="localhost:$plain_tls_port"
        label=TLS
    else
        bootstrap="localhost:$tls_port"
        label="mTLS-$identity"
    fi
    topic="jks-${label,,}"
    properties "$identity"
    cli topics create --topic "$topic" --partitions 1 --replication-factor 1 > /dev/null
    cli topics describe --topic "$topic" | jq -e '.errors == [] and (.data | length) == 1' > /dev/null
    printf 'jks-in-memory-record\n' | cli produce --topic "$topic" --sync > /dev/null
    cli consume --topic "$topic" --partition 0 --offset earliest --max-messages 1 --timeout-ms 10000 | rg -q 'jks-in-memory-record'
    cli configs describe --entity-type broker-loggers --entity-name 1 | jq -e '.errors == [] and (.data | length) > 0' > /dev/null
    echo "PASS JKS/$label admin produce consume protocol"
    properties "$identity" server-ca wrong-jks-password
    paths "$label/wrong-store-password"
    properties "$identity" rogue-ca
    paths "$label/untrusted-server"
    if [[ $identity != missing ]]; then
        properties "$identity" server-ca jks-store-password wrong-jks-password
        paths "$label/wrong-key-password"
        properties "$identity"
        sed -i 's/^ssl.keystore.password=.*/ssl.keystore.password=wrong-jks-password/' "$config"
        paths "$label/wrong-keystore-password"
        properties wrong-client
        paths "$label/untrusted-client"
        properties missing
        paths "$label/missing-client"
    fi
done
echo 'PASS JKS in-memory TLS/mTLS: 4 positive combinations and 80 negative checks'
