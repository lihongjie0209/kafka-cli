#!/bin/bash
set -euo pipefail
cat > /tmp/controller.properties <<CONFIG
process.roles=controller
node.id=${NODE_ID}
controller.listener.names=CONTROLLER
listeners=CONTROLLER://127.0.0.1:${PORT}
listener.security.protocol.map=CONTROLLER:${CONTROLLER_SECURITY:-PLAINTEXT}
controller.quorum.bootstrap.servers=127.0.0.1:19193,127.0.0.1:19293,127.0.0.1:19393
log.dirs=/tmp/controller-data
CONFIG
if [[ "${CONTROLLER_SECURITY:-PLAINTEXT}" == *SSL ]]; then
    cat >> /tmp/controller.properties <<'CONFIG'
ssl.keystore.type=PKCS12
ssl.keystore.location=/security/server.p12
ssl.keystore.password=fixture-store
ssl.key.password=fixture-store
ssl.truststore.type=PEM
ssl.truststore.location=/security/ca.pem
ssl.endpoint.identification.algorithm=HTTPS
CONFIG
fi
scram=()
if [[ "${CONTROLLER_SECURITY:-PLAINTEXT}" == SASL* ]]; then
    cat >> /tmp/controller.properties <<'CONFIG'
sasl.enabled.mechanisms=PLAIN,SCRAM-SHA-256,SCRAM-SHA-512
sasl.mechanism.controller.protocol=PLAIN
listener.name.controller.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required username="internal" password="controller-internal-password" user_internal="controller-internal-password" user_admin="controller-secure-password";
listener.name.controller.scram-sha-256.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
listener.name.controller.scram-sha-512.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
CONFIG
    scram=(--add-scram 'SCRAM-SHA-256=[name=admin,password=controller-secure-password]' --add-scram 'SCRAM-SHA-512=[name=admin,password=controller-secure-password]')
fi
initial='1@127.0.0.1:19193:12345678901234567890AQ,2@127.0.0.1:19293:12345678901234567890Ag,3@127.0.0.1:19393:12345678901234567890Aw'
if [[ "$NODE_ID" == 4 ]]; then
    /opt/kafka/bin/kafka-storage.sh format -t MkU3OEVBNTcwNTJENDM2Qk -c /tmp/controller.properties --no-initial-controllers "${scram[@]}"
else
    /opt/kafka/bin/kafka-storage.sh format -t MkU3OEVBNTcwNTJENDM2Qk -c /tmp/controller.properties --initial-controllers "$initial" "${scram[@]}"
fi
exec /opt/kafka/bin/kafka-server-start.sh /tmp/controller.properties
