# N18 native Trogdor REST client acceptance

This independent audit covers the coordinator `client` and `agent-client`, not
replacement Java agent/coordinator processes or local execution of Java task
classes. The product submits public JSON over native libcurl. Java is used only
as the owned REST service and independent test oracle; no product Java, Python
or curl-command helper is spawned. Only `NoOpTaskSpec` is actually executed by
this fixture. No network fault or arbitrary shell task is run.

## Fixed source and interface

The reference is Apache Kafka commit
`89ccd6a1260130e1a5ea83a0aa98a7d397482ace`, inspected with `git show` because
the checkout is sparse. Relevant files under `trogdor/src/main/java/org/apache/kafka/trogdor/`:

- `coordinator/CoordinatorClient.java` and `CoordinatorRestResource.java`:
  uptime/status/showTask/showTasks/createTask/stopTask/destroyTask/shutdown.
- `agent/AgentClient.java` and `AgentRestResource.java`:
  uptime/status/createWorker/stopWorker/destroyWorker/shutdown.
- `rest/CreateWorkerRequest.java`, `CoordinatorShutdownRequest.java`,
  `TasksResponse.java`, and `common/JsonUtil.java`: request fields, response
  omission of empty maps, and JSON comments.
- `coordinator/TaskManager.java`, `agent/WorkerManager.java`, and
  `task/NoOpTaskSpec.java`: coordinator spec rebasing, actual worker expiration
  and the harmless owned workload.

The public Rust API is `Args: clap::Args` plus
`execute(&Args, OutputFormat, Duration) -> Result<()>`. Root dispatch supplies
inherited verbosity through `Args.verbose`; there is no duplicate local `-v`.
Actions retain original camelCase and source flags such as `--id-pattern`,
`--show-status`, `--workerId`, `--taskId`, `--target/-t` and `--spec/-s`.

Native mutations default to a preview without HTTP; `--execute` sends the
mutation. The parent-owned `trogdor.sh` compatibility rewrite inserts execute
and was actually verified to create a task. Human output uses the shared
comfy-table path. `--json` prints the raw JSON response; global output JSON
uses the existing versioned envelope. showTasks filters use checked native
JavaPattern full matching, not substring matching.

Agent/coordinator raw startup modes return an explicit JVM-runtime Unsupported
error. A TaskSpec class is interpreted by the remote service, so the client does
not reject native REST use merely because a class requires Java on the server.
Coordinator shutdown submits the public `stopAgents:false` request; the owned
agent remains queryable after the coordinator stops.

## HTTP bounds and owned data

One request uses one total HTTP timeout and one `Easy::perform`, without a
client retry loop or redirects. It accepts an authority rather than URL userinfo,
path or query. Path/query identifiers are percent encoded, and path-as-is
prevents libcurl from normalizing literal dot identifiers into another route.
Typed HTTP statuses retain actual 404/409/501, distinct from transport/deadline,
invalid JSON and size failures. Error diagnostics do not echo response bodies.

Regular-file/inline JSON specs and serialized requests are bounded to 8 MiB;
responses to 16 MiB and headers to 64 KiB. JSON comments follow JsonUtil's
documented reader behavior. POST/PUT upload uses a read callback over a
Zeroizing buffer/Cursor, not post_fields_copy. Owned JSON string values and
object keys are cleared on Drop; request/response buffers are zeroizing.
This is not a claim that caller-owned Args, serializer internals, libcurl/OS
buffers or already-written terminal output are all erased. A mutation timeout
after forwarding may leave its outcome unknown; the client does not fabricate
a successful acknowledgment.

## Real official 4.4 services

The formal final ignored entry passed 1/1 in 21.31 seconds:

```sh
KAFKA_OPERATIONS_TEST_HOME=/path/to/kafka_2.13-4.4.0 \
  cargo test --locked --features bundled --test kafka_trogdor_integration \
  -- --ignored --nocapture --test-threads=1
```

Log `/tmp/controller-trogdor-final-cargo-live.log`, retained evidence
`/tmp/kafka-native-trogdor-j2iox6wy`. Both dedicated servers use dynamic ports,
192 MiB maximum heaps and ActiveProcessorCount=2. Actual acceptance includes:

- Native/Java status equality and real uptime; original/native empty showTasks
  both emit `{}` and exit 1. A first native exit-0 defect was corrected rather
  than calling a missing tasks key nonempty success.
- Real NoOp create from a commented spec file, RUNNING coordinator and agent
  worker readbacks, identical-spec idempotence, different-spec HTTP409 with
  original Java agreement, fullmatch/lookahead/backreference and state/ID
  filters, preview preservation, actual stop/DONE/destroy and HTTP404 readback.
- Global JSON envelope, root verbosity and show-status table paths. A status
  query succeeds with PATH containing no Java, Python or curl command.
- Effective numeric i64 worker create/RUNNING+active, Java status agreement,
  stop/DONE+done without error, and actual worker removal.
- A deliberately expired NoOp worker is accepted at HTTP level but reads back
  DONE with `worker expired`, matching Java, then is removed. Acknowledgment
  is not represented as successful task execution.
- A nonexistent TaskSpec class produces actual HTTP501, independently checked
  through an HTTP oracle. No bad-class task is created and a synthetic secret
  in the submitted JSON is absent from client stdout/stderr. The native client
  does not replace this service error with a local impossibility claim.
- Compatibility alias really creates a task; native shutdown preview keeps the
  service alive; real coordinator shutdown leaves the agent alive; real agent
  shutdown then exits. Raw server modes were explicitly refused before any
  owned server starts. Both owned processes ultimately exit 0 without force.

Kafka's coordinator rebases startMs=0 to current time; the fixture verifies the
effective spec with Java. Direct agent worker creation honors spec.endMs, so
its live NoOp uses a current start time. An earlier startMs=0 worker correctly
expired on the server and is not reported as a native failure or success.

The actual official 4.4 AgentClient help exposes workerId as a no-value flag;
`stopWorker --workerId 7` exits 1 with an unrecognized numeric argument.
Source addWorkerIdArgument uses storeTrue with Long. Native supplies a working
i64 parameter consistent with the public REST schema, independently checked
via actual worker state. This is an intentional useful client difference,
not a claim of byte-equivalent behavior for the broken original CLI.

## Artifact, units and validation

Final debug/bundled binary built at worker merge
`09dff56b7b3c15f3c292ec019acff4eba4980e3a`, Rust 1.96:
`/tmp/kafka-native-trogdor-final-bin`, SHA256
`16f526bfd9c25849da9d53023b1397ab60a7e2d342e9e7e3c3b58d1f85565556`.
Subsequent fixture/doc edits do not change product code. An earlier complete
direct run is retained at `/tmp/kafka-native-trogdor-8csnks8w`; final evidence
uses the formal exported CLI, not an unexported module or harness.

Eleven exported selected units passed (`/tmp/controller-trogdor-final-unit.log`).
They exercise actual TCP HTTP uploads, dot/.. raw request-targets, 302 refusal
with no destination connection, invalid JSON, all three size limits, one total
deadline, i64 parsing, original hyphen flags/global verbosity, JSON comments and
omitted/filtered empty-map behavior. These HTTP boundary peers complement the
actual NoOp services; they do not replace the real feature fixture.

Rust 1.88 library check passed (`/tmp/controller-trogdor-final-check188.log`).
Network execution used Rust 1.96 debug, not a 1.88 release build. The strict
bundled `clippy --lib --tests -- -D warnings` passed, including actual library
test configuration and the new integration wrapper
(`/tmp/controller-trogdor-final-clippy.log`); fmt/Python/diff checks passed.
No musl, publication,
global CI/report modification or agent/coordinator JVM runtime replacement.
