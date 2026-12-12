#!/bin/bash
set -euo pipefail
cat > /tmp/other.properties <<CONFIG
process.roles=broker,controller
node.id=7
controller.listener.names=CONTROLLER
controller.quorum.bootstrap.servers=127.0.0.1:${CONTROLLER_PORT}
listeners=BROKER://127.0.0.1:${BROKER_PORT},CONTROLLER://127.0.0.1:${CONTROLLER_PORT}
advertised.listeners=BROKER://127.0.0.1:${BROKER_PORT}
listener.security.protocol.map=BROKER:PLAINTEXT,CONTROLLER:PLAINTEXT
inter.broker.listener.name=BROKER
log.dirs=/tmp/other-data
CONFIG
/opt/kafka/bin/kafka-storage.sh format -t LgIbguCRS4uv3rkWkmT1vg -c /tmp/other.properties --standalone
exec /opt/kafka/bin/kafka-server-start.sh /tmp/other.properties
