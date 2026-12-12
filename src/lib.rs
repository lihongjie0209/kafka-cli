//! Native Kafka command-line client implementation.

pub mod cli;
pub mod commands;
pub mod config;
mod controller;
mod controller_retry;
pub mod dump_log;
pub mod error;
mod ffi;
pub mod output;
mod share_completion;
pub mod storage_tool;

use cli::Cli;
use error::Result;

/// Executes a parsed CLI invocation.
pub async fn run(cli: Cli) -> Result<()> {
    Box::pin(commands::execute(cli)).await
}
