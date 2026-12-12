#!/bin/bash
set -euo pipefail
cat > /tmp/broker.properties <<CONFIG
process.roles=broker
node.id=${NODE_ID}
controller.listener.names=CONTROLLER
listeners=INTERNAL://127.0.0.1:${INTERNAL_PORT},SASL://127.0.0.1:${SASL_PORT}
advertised.listeners=INTERNAL://127.0.0.1:${INTERNAL_PORT},SASL://127.0.0.1:${SASL_PORT}
listener.security.protocol.map=CONTROLLER:${CONTROLLER_SECURITY:-PLAINTEXT},INTERNAL:PLAINTEXT,SASL:SASL_PLAINTEXT
inter.broker.listener.name=INTERNAL
controller.quorum.bootstrap.servers=127.0.0.1:19193,127.0.0.1:19293,127.0.0.1:19393
log.dirs=/tmp/broker-data,/tmp/broker-extra
sasl.enabled.mechanisms=SCRAM-SHA-256,SCRAM-SHA-512
listener.name.sasl.scram-sha-256.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
listener.name.sasl.scram-sha-512.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
CONFIG
if [[ "${CONTROLLER_SECURITY:-PLAINTEXT}" == *SSL ]]; then
    printf '%s\n' 'ssl.truststore.type=PEM' 'ssl.truststore.location=/security/ca.pem' >> /tmp/broker.properties
fi
if [[ "${CONTROLLER_SECURITY:-PLAINTEXT}" == SASL* ]]; then
    printf '%s\n' 'sasl.mechanism.controller.protocol=PLAIN' 'listener.name.controller.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required username="internal" password="controller-internal-password";' >> /tmp/broker.properties
fi
/opt/kafka/bin/kafka-storage.sh format -t MkU3OEVBNTcwNTJENDM2Qk -c /tmp/broker.properties --no-initial-controllers --ignore-formatted
exec /opt/kafka/bin/kafka-server-start.sh /tmp/broker.properties
