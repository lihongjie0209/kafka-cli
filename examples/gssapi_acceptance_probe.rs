//! Test-only credential/context acceptance driver using the actual root library.
//! Never shipped or invoked by the Kafka CLI.
extern crate kafka_cli as controller_gss_context_prototype;

#[path = "../tests/fixtures/GssapiAcquireProbe.rs"]
mod probe;

fn main() {
    probe::main();
}
