# Explicit native GSS SDK ownership checkpoint

This is not KDC-login evidence. The root CLI property adapter, Cyrus-enabled
build, async protocol conversation and real KDC/broker matrix remain separate
integration gates.

The additive `rdkafka::gssapi` API pins a native credential generation with an
owned lease. A factory creates independent per-client lazy sessions; only its
bounded executor may be shared. Native configuration duplication clones the
provider state and cancellation independently. General callback opaque and
public configuration getter semantics are unchanged.

The C provider setter accepts either a complete callback/owner set or an empty
set. Invalid partial sets leave ownership with the caller. Clearing or filtering
the provider retains the explicit-credential-required marker: it must not
restore default-cache or external-kinit behavior. Cyrus installs the handle
itself as SASL_GSS_CREDS and releases the lease only after sasl_dispose.

Default-feature actual linked tests (`tests/gssapi_provider_sdk.rs`) passed:

- native configuration duplicate owns independent references and validates hook
  identities before exposing opaque metadata;
- invalid partial hook set does not take ownership;
- filtering provider properties removes their owner but retains the explicit
  credential requirement.

The first linked run exposed librdkafka's internal configuration bitmap capacity
assertion after the configuration structure grew. The bitmap was expanded from
35 to 37 words, preserving the assertion; all three tests then passed. Log:
`target/gssapi-sdk-owned-test.log`. `cargo check` alone did not catch that issue.

Acquisition errors are erased and replaced with generic native diagnostics.
External providers' own prints/panic hooks remain their responsibility. Waiting
deadlines and cancellation cannot forcibly interrupt arbitrary blocking MIT
calls: owners must survive until native completion, with bounded queued work.
No native credential or opaque handle is held in a global pointer registry.
