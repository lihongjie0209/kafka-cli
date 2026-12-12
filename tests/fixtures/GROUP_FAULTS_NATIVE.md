# Finite native group failure acceptance (N14)

This independent audit covers only the four approved Kafka 4.4 scenarios, in
order: A mixed group authorization; B mixed topic offset authorization;
C actual coordinator failure; D KIP-848 two-member rebalance/epoch convergence.
It is not a global completion report or a version/role Cartesian matrix.

## A/B: actual authorization outcomes and side effects

`verify_group_faults.py` starts one dedicated dynamic-port combined Kafka 4.4
JVM, with one restricted SASL/PLAIN principal. The internal administrator is
used only to create test resources, seed actual consumer commits, grant ACLs,
and independently read final state. Java is the official test oracle only.
Native and Java use separate valid configuration files with the same principal,
endpoint and ACLs. Credential text must never appear in captured output.

Real acceptance passed at `/tmp/kafka-native-operations-sz6ftxo8`, log
`/tmp/controller-group-auth-probe.log`. The binary was the frozen debug/bundled
`/tmp/kafka-native-jmx-dgc-algorithms-bin`, SHA256
`f2d55dd34f6286f49c11a8e15abdab7d57fe62962840f1e5307333cd1ad743d4`.
No group product change was necessary.

| Action | Original exit | Native exit | Real result |
| --- | --- | --- | --- |
| mixed describe state | 0 | 2 | Both report genuine GroupAuthorization; original does not retain the allowed group's row in this observed case |
| mixed group delete | 0 | 1 | Allowed group deleted; denied group preserved with exact committed offset 5; native per-group DELETED/FAILED rows retained |
| mixed topic offset delete | 0 | 0 | Allowed topic offset removed; denied topic remains exactly 5; native per-partition FAILED/error plus DELETED/success and envelope error retained |

Preview leaves both target groups/topic offsets unchanged. The native delete
commands are compared against the exact original side effects, with state
restored before the native mutation. No blanket exit policy is imposed on the
original or on partition-level failures. Group-level success cannot hide a
partition rejection or label that partition DELETED. `results.json` records
each observed process exit; `cleanup.json` reports passed, broker exited and
no forced cleanup. Only this fixture's resources are stopped.

An earlier invalid fixture used Java JAAS properties as native librdkafka
configuration. Its credential guard stopped immediately and its owned broker
was reaped. This is not A/B passing evidence. That diagnostic issue was sent to
the auth owner; its private evidence directory remains mode 700 and its raw
value is not copied into this audit. The current fixture uses valid separate
configurations, not a substituted identity or reduced permission test.

## C/D status

Approved, implementation/real acceptance continues after the A/B fixture
commit. They are not marked passed by this audit.
