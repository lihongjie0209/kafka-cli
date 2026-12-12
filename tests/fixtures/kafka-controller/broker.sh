#!/bin/bash
set -euo pipefail
cat > /tmp/broker.properties <<CONFIG
process.roles=broker
node.id=${NODE_ID}
controller.listener.names=CONTROLLER
listeners=INTERNAL://127.0.0.1:${INTERNAL_PORT},SASL://127.0.0.1:${SASL_PORT}
advertised.listeners=INTERNAL://127.0.0.1:${INTERNAL_PORT},SASL://127.0.0.1:${SASL_PORT}
listener.security.protocol.map=CONTROLLER:PLAINTEXT,INTERNAL:PLAINTEXT,SASL:SASL_PLAINTEXT
inter.broker.listener.name=INTERNAL
controller.quorum.bootstrap.servers=127.0.0.1:19193,127.0.0.1:19293,127.0.0.1:19393
log.dirs=/tmp/broker-data,/tmp/broker-extra
sasl.enabled.mechanisms=SCRAM-SHA-256,SCRAM-SHA-512
listener.name.sasl.scram-sha-256.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
listener.name.sasl.scram-sha-512.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
CONFIG
/opt/kafka/bin/kafka-storage.sh format -t MkU3OEVBNTcwNTJENDM2Qk -c /tmp/broker.properties --no-initial-controllers
exec /opt/kafka/bin/kafka-server-start.sh /tmp/broker.properties
