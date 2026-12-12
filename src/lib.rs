//! Native Kafka command-line client implementation.

pub mod cli;
pub mod commands;
pub mod config;
pub mod connect_internal_topics;
pub mod connect_plugin_path;
mod console_deserializer;
mod console_formatter;
mod controller;
mod controller_retry;
pub mod dump_log;
pub mod error;
mod ffi;
#[cfg(feature = "native-gssapi")]
pub mod gssapi;
mod java_pattern;
mod java_subscription;
mod jks;
pub mod jmx;
pub mod metadata_shell;
pub mod oauth_http;
pub mod output;
#[doc(hidden)]
pub mod perf_date;
mod perf_metrics;
pub mod server_stop;
mod share_completion;
pub mod storage_tool;
pub mod trogdor;

use cli::Cli;
use error::Result;

/// Executes a parsed CLI invocation.
pub async fn run(cli: Cli) -> Result<()> {
    Box::pin(commands::execute(cli)).await
}
