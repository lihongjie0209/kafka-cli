# Native performance date and metrics audit

The consumer and share-consumer performance tools use the same Rust date
formatter. Performance summaries, consumer CSV headers and application counters
keep their existing output contract. Java and Python are test oracles/fixtures;
the installed binary never launches them.

## Concrete date defects fixed

The old repeated string replacement changed quoted literals (`'yyyy'` became
a year), left Java quotes visible, accepted unknown Java fields, and formatted
`SSS` with an extra decimal point. It did not implement single-width numeric
fields, Java millisecond padding, or timezone fields.

The native parser implements doubled apostrophes, quoted text, literal percent
characters, minimum numeric widths, two-digit years, English month/day names,
12/24-hour variants, AM/PM, ordinal/week day, and `S` as integer milliseconds.
For example, at epoch millisecond 7, `S SS SSS SSSS` yields
`7 07 007 0007`; the pattern supplies any decimal separator itself.
`Z` emits RFC822 offsets. `X/XX/XXX` emit ISO8601 hour/hour-minute/colon forms,
with `Z` for zero offset; single `X` deliberately drops fractional hours, as Java
does. Negative milliseconds use floor-based epoch arithmetic.

`z/zzzz` have English names for UTC/GMT, Shanghai, Tokyo, Kolkata, New York,
Los Angeles, London and Berlin (and the aliases in `src/perf_date.rs`). Other
named zones fail before connecting and can use numeric `Z/X`. Numeric timezone
formatting uses the OS local timezone, including fractional offsets and DST.
The DST flag comes from `localtime_r`, not an offset guess: London in 1969 had
a standard +01:00 offset without DST. Direct `libc` adds no new locked package
version and no external runtime executable.

Supported fields now include `G y Y M L w W D d F E u H h K k m s S a Z X z`.
The date-specific follow-up adds Locale.US week/era/standalone-month behavior
and explicit historical/range rejection; see [PERF_DATE_COMPAT.md](PERF_DATE_COMPAT.md).
Full JVM locale/CLDR names and arbitrary Java calendars are not claimed.
Host timezone data can differ from the JDK's bundled tzdb. These are residual
compatibility differences, not claims that native implementation is impossible.

## Actual metrics and permanent Java differences

Previously `--print-metrics` printed only application delivery/consumption
counts. It now also enables librdkafka's 100 ms statistics events and records
their actual callback values. Additional lines use `native-librdkafka.*`, with
client ID, so none masquerade as Java's `producer-metrics` or
`consumer-fetch-manager-metrics` sensors.

| Native measurement | Source / meaning |
|---|---|
| snapshot-time-seconds / snapshot-age-microseconds | librdkafka `time` / `age`, snapshot wall time / client lifetime |
| requests-sent-total / responses-received-total | `tx` / `rx`, transport requests/responses |
| wire-bytes-sent-total / wire-bytes-received-total | `tx_bytes` / `rx_bytes`, protocol transport bytes |
| messages-produced-total / message-bytes-produced-total | `txmsgs` / `txmsg_bytes`, librdkafka produced-message accounting |
| messages-consumed-total / message-bytes-consumed-total | `rxmsgs` / `rxmsg_bytes`, raw librdkafka consumed-message accounting; not Java Fetch sensor bytes |
| callback-queue-length | `replyq` at snapshot time |
| producer-queue-messages / producer-queue-bytes | `msg_cnt` / `msg_size` at snapshot time |

The snapshot is asynchronous and can precede final flush/last consumption;
its totals are not represented as exact final application counts. No extra
consumption or benchmark delay is added to manufacture a final sample. A short
test without a callback reports unavailable on stderr instead of inventing
zero values. Existing application counts remain the exact observed delivery or
consumption counts; application payload bytes differ from wire/framed bytes.

Java sensor windows, JVM buffer pools, accumulator internals, Java network
thread timing, and Java-specific rebalance accounting do not exist in this
native client. Their same-name/same-value output is a permanent implementation
difference. Native broker RTT/throttle/per-partition stats beyond the selected
fields above remain unexposed; this is a current scope gap, not a permanent
protocol limitation. Share perf's existing krafka connection metrics are
unchanged; they are not relabelled as librdkafka or Java statistics.

## Reproduce

```sh
cargo test --test perf_date_java_integration --locked -- --ignored --exact perf_date_matches_simple_date_format --nocapture
python3 tests/fixtures/verify_perf_native.py --kafka-home KAFKA_4_3_1 --binary NATIVE_BINARY --keep
```

Or set `KAFKA_PERF_TEST_HOME` and run
`cargo test --test kafka_perf_native_integration --locked -- --ignored --nocapture`.
The date test compares 1,456 cases directly with JDK SimpleDateFormat across
seven isolated timezone processes, including millisecond and DST boundaries,
literal quoting, widths, invalid fields and invalid quotes. It does not supply
Java-derived timezone offsets to the native formatter.

The real-broker fixture produces 200 native 32-byte records, consumes and checks
the actual 200 records / 6,400 payload bytes, and requires positive native
transport/message snapshots. It also runs the original Java producer/consumer
against a separate topic, proving their internal metrics remain distinct rather
than asserting false equality. Temporary paths/ports are execution-local.
Retained evidence contains all four logs, `proof.json`, broker data and
`cleanup.json`; failures retain evidence and terminate the broker.

The retained passing real-broker execution used native binary SHA-256
`5c1d2504917df5d0dc64d82f4e2dac14376dbbe5ea3247dedf1c31eec8fe7016`.
Its producer snapshot reported 200 messages / 6,400 message bytes and
33,924 transmitted wire bytes; its consumer snapshot reported 200 messages /
6,400 message bytes and 24,082 received wire bytes. These wire counts are
run-specific observations, not fixed Java-compatible expectations.
The original consumer's `bytes-consumed-total` was 7,806 for the corresponding
200-record Java topic, whereas the native `rxmsg_bytes` was 6,400. Keeping their
different names is necessary even when record counts agree.
`cleanup.json` confirmed `passed=true` and `broker_exited=true`.

## Complete numeric native snapshots

The follow-up exports every numeric field available in the SDK `Statistics`
snapshot under `native-librdkafka.raw/…`. Suffixes are RFC6901 JSON pointers:
broker/topic keys escape `~` as `~0` and `/` as `~1`. Paths are sorted and retain
signed integers, full-range unsigned integers and floating-point values.
Nulls, strings and absent snapshots do not become fabricated zero metrics.
Existing named summaries remain unchanged. Raw units and semantics are exactly
the native SDK's, not Java sensor equivalents or rates calculated by this CLI.

This includes native broker request/RTT/queue histograms, partition offsets/lag,
consumer-group rebalance and producer idempotence fields when present in a real
callback. It cannot expose fields the SDK does not publish or create JVM sensors.

The real follow-up run retained `kafka-perf-native-l6wmce5g` and
`kafka-native-raw-metrics-real.log`: producer 208 / consumer 314 numeric fields,
200 actual messages each. Assertions compare raw `/tx` to the named request
counter and require real broker, partition and consumer-group numeric paths.
The two focused unit tests cover path escaping, `u64::MAX`, nested values and
deterministic ordering. Field counts vary by client/broker state and are not a
fixed output contract.
