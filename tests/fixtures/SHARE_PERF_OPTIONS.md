# Share performance fetch/socket option acceptance

The native Share performance command forwards `--fetch-size` to the actual
ShareFetch `MaxBytes` field, and `--socket-buffer-size` to the connection's
existing TCP `SO_RCVBUF` setting. The local SDK patch adds narrowly scoped
Share builder setters and config forwarding; it does not change acknowledgement
completion, authentication, dates, summary/statistics calculation or networking
socket implementation. Unused SDK setters retain its previous 50 MiB fetch and
OS-default receive buffer.

The command applies these flags **after** loading config files and command
properties, including the flags' defaults. This follows
`ShareConsumerPerformance.props()` in Apache Kafka source
`89ccd6a1260130e1a5ea83a0aa98a7d397482ace`, which writes
`fetch.max.bytes` and `receive.buffer.bytes` after reading supplied properties.
Existing native positive CLI validation remains in place; this acceptance does
not claim Java's full zero/negative configuration boundary. Invalid SDK buffer
values fail before connecting.

```sh
python3 tests/fixtures/verify_share_perf_options.py --binary NATIVE_BINARY --kafka-home KAFKA_4_3_1 --strace STRACE_BINARY --keep
```

Or set `KAFKA_OPERATIONS_TEST_HOME` / `KAFKA_TEST_STRACE` and run
`cargo test --test kafka_share_perf_options_integration --locked -- --ignored --nocapture`.
All Java/Python/strace use is test-only. The installed CLI invokes none of them.
No system-wide configuration changes are needed for the fixture.

The real Kafka 4.3.1 broker has replication=1 Share state topics. A separate
warmup initializes its coordinator before any measured case. A native producer
writes twenty acknowledged records whose actual partition log contains the
test values. Each case creates a fresh Share group configured to start earliest.
The proxy preserves broker responses except advertised ports so requests cannot
bypass observation. It records actual ShareFetch versions, session epochs and
MaxBytes. Closing-session fetches are recorded separately from active fetches.

| Flags | Native and original ShareFetch MaxBytes | Successful native and original SO_RCVBUF request |
|---|---|---|
| explicit values | 4096 | 32768 |
| different explicit values | 8192 | 65536 |
| flags omitted | 1048576 | 2097152 |

Each of the six native/original invocations must consume exactly twenty records
and exit 0. The fixture deliberately supplies different values in both a
properties file and `--command-property`; observed values must match the table,
not those lower-priority properties. A real `setsockopt(... SO_RCVBUF ...) = 0`
from each traced process is required, not just a builder field assertion.
Kernel caps/doubling may change effective buffer size, so a successful request
does not promise a particular effective TCP window. KIP-74 can likewise permit
a first record batch larger than MaxBytes; this is a requested limit, not an
assertion that every response has a strict byte ceiling.

`proof.json`, per-process syscall traces, native/original output, physical log
data, binary fingerprint and proxy/cleanup JSON form the retained evidence.
The proxy and broker are stopped on both success and failure. Ordinary tests
also check invalid SDK setter inputs without requiring a broker.
