#!/bin/bash
set -euo pipefail
cat > /tmp/controller.properties <<CONFIG
process.roles=controller
node.id=${NODE_ID}
controller.listener.names=CONTROLLER
listeners=CONTROLLER://127.0.0.1:${PORT}
listener.security.protocol.map=CONTROLLER:PLAINTEXT
controller.quorum.bootstrap.servers=127.0.0.1:19193,127.0.0.1:19293,127.0.0.1:19393
log.dirs=/tmp/controller-data
CONFIG
initial='1@127.0.0.1:19193:12345678901234567890AQ,2@127.0.0.1:19293:12345678901234567890Ag,3@127.0.0.1:19393:12345678901234567890Aw'
if [[ "$NODE_ID" == 4 ]]; then
    /opt/kafka/bin/kafka-storage.sh format -t MkU3OEVBNTcwNTJENDM2Qk -c /tmp/controller.properties --no-initial-controllers
else
    /opt/kafka/bin/kafka-storage.sh format -t MkU3OEVBNTcwNTJENDM2Qk -c /tmp/controller.properties --initial-controllers "$initial"
fi
exec /opt/kafka/bin/kafka-server-start.sh /tmp/controller.properties
