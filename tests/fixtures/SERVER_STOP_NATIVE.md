# Native Linux server-stop

`kafka server-stop` scans Linux `/proc` for real Java executables whose main
class is exactly `kafka.Kafka`. Classpath values or application arguments that
merely contain that string are not treated as broker processes. No `ps`,
`grep`, shell, Java helper or subprocess is invoked by the Rust implementation.

The unified command previews by default; `--execute` sends the selected signal.
The `kafka-server-stop.sh` alias executes immediately, matching the original
script's destructive behavior. `--pid` is a positive-PID native safety extension
and is strongly recommended on shared hosts. Tests always supply their exact
owned broker PID. `--node-id` takes precedence over `--process-role`; role
selection compares the complete property, not a substring. SIGNAL is read but
the process environment is never modified. Numeric/Linux signal names and
RTMIN+/RTMAX- offsets are checked before any signalling.

Selection resolves the properties path against the target process's actual
working directory and applies explicit node/role `--override` options. This
avoids the original shell's caller-directory and trailing-override ambiguity.
It is an intentional native safety/correctness difference. Server credential
values are never printed; raw argv and loaded property values are cleared.

On kernels supporting pidfd, the descriptor binds signalling to a process
instance and the recorded start time is rechecked. Older CentOS7 kernels can
return ENOSYS; that path rechecks the start time immediately before native
`kill`. Such old kernels cannot eliminate the remaining PID-reuse race between
the check and kill. Other pidfd errors do not silently fall back. Signals are
reported as SIGNALLED, not STOPPED: sending a signal is not proof that broker
shutdown completed. Linux process enumeration only is supported by this tool.

The actual fixture uses one official Kafka 4.4 broker, creates a topic and
checks wrong node/role/non-Java/invalid-signal refusals without affecting it,
node precedence, combined role, preview and signal0. It then performs native,
compatibility-alias and official-script TERM stops across real restarts. Native
commands run with an empty PATH. The official shell oracle's `ps` view is
restricted to that one owned real PID; its kill still stops the actual broker,
and no successful mutation response is simulated. No peer Kafka PID is targeted.

```sh
KAFKA_OPERATIONS_TEST_HOME=.kafka/kafka_2.13-4.4.0 \
cargo test --locked --features bundled --test kafka_server_stop_integration \
  -- --ignored --nocapture
```

The first live run passed in 17.58s. Final freeze passed in 21.05s, evidence
`/tmp/kafka-native-operations-r8ve_ye7`; cleanup reports passed/broker exited,
without forced cleanup. Bundled debug binary SHA-256:
`e8f5994c39d85eb87296bc41c17853788b7a8707ee36c32ca6070c340319c1b8`.
Four unit tests, all-targets bundled strict Clippy, formatting/Python/YAML/diff
checks passed. The separate 38-entry inventory smoke test also passed but is
only source-presence checking, not runtime proof. Logs are under
`target/formatter-remote-oracle/server-stop-{unit-final,clippy-final,live-freeze}.log`.
This does not claim remote CI, a fresh MSRV build, musl execution or a release.
