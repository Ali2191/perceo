//! `perceo mcp`: serve the browser over MCP on standard input and output.

use std::time::Duration;

use crate::args::LoadArgs;
use crate::load::client_config;

/// Serves until the client closes the connection.
pub(crate) fn run(args: &LoadArgs) -> Result<(), String> {
    let config = perceo_mcp::Config {
        client: client_config(args)?,
        load_timeout: Duration::from_secs(args.timeout_seconds),
        ..perceo_mcp::Config::default()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| format!("cannot start the I/O runtime: {err}"))?;
    runtime.block_on(perceo_mcp::serve_stdio(config))
}
