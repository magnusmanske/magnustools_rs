#![forbid(unsafe_code)]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use anyhow::Result;
use clap::Parser;
use magnustools_rs::jobs::{self, Command};
use magnustools_rs::secrets::Secrets;
use magnustools_rs::{config::Config, sandbox, state::AppState, web};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use wikimisc::sandbox::SandboxStatus;
use wikimisc::telemetry::Telemetry;

/// How often a stopped web server is restarted before the process gives up.
const MAX_SERVER_FAILURES: u8 = 5;
/// A server that ran at least this long resets the failure count, so rare
/// transient stops over weeks do not add up.
const SERVER_FAILURE_WINDOW: Duration = Duration::from_secs(600);

/// The magnustools web service; or, with a command, one of its jobs.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Path to the JSON configuration file.
    #[arg(long, default_value = "config.json")]
    config: PathBuf,
    /// Port to listen on. Toolforge sets `PORT`.
    #[arg(long, env = "PORT", default_value_t = 8000)]
    port: u16,
    #[command(subcommand)]
    command: Option<Command>,
}

fn main() -> Result<()> {
    wikimisc::logging::init();
    let cli = Cli::parse();
    let config = Config::load(&cli.config)?;
    let secrets = Secrets::load(&config)?;
    // Single-file rules bind to the inode, so create missing state files
    // before restricting the process.
    sandbox::prepare_state_files(&config, cli.command.as_ref());
    let env_override = std::env::var("MAGNUSTOOLS_SANDBOX").ok();
    let mode = wikimisc::sandbox::mode_from(config.sandbox.as_deref(), env_override.as_deref());
    let policy = sandbox::policy(&config, cli.command.as_ref(), cli.port);
    let status = wikimisc::sandbox::enforce(mode, &policy)?;
    let abi = wikimisc::sandbox::support().abi();
    // Restrict the process while it is still single-threaded, then build the
    // Tokio runtime whose worker threads inherit the sandbox.
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(run(cli, config, secrets, status, abi))
}

/// Runs the web service or the selected job inside the runtime.
async fn run(cli: Cli, config: Config, secrets: Secrets, sandbox_status: SandboxStatus, sandbox_abi: u8) -> Result<()> {
    if let Some(command) = cli.command {
        sandbox::report_telemetry(sandbox_status, sandbox_abi);
        let state = AppState::new(config, secrets)?;
        return jobs::run(command, &state).await;
    }
    // `server::serve` drains requests on SIGTERM, then sends the final push.
    Telemetry::builder("web")
        .config(&config.telemetry)
        .version(env!("CARGO_PKG_VERSION"))
        .handle_signals(false)
        .install_or_log();
    sandbox::report_telemetry(sandbox_status, sandbox_abi);
    let state = Arc::new(AppState::new(config, secrets)?);
    let router = web::router(state);
    let mut failures = 0u8;
    loop {
        let listener = match tokio::net::TcpListener::bind(("0.0.0.0", cli.port)).await {
            Ok(listener) => listener,
            Err(error) => {
                tracing::error!("cannot listen on port {}: {error}", cli.port);
                wikimisc::telemetry::shutdown(wikimisc::telemetry::ExitReason::Other(format!(
                    "cannot listen on port {}: {error}",
                    cli.port
                )))
                .await;
                return Err(error.into());
            }
        };
        match listener.local_addr() {
            Ok(address) => tracing::info!("listening on http://{address}"),
            Err(error) => tracing::warn!("cannot report the listen address: {error}"),
        }
        let started = std::time::Instant::now();
        match wikimisc::server::serve(listener, router.clone()).await {
            Ok(()) => return Ok(()),
            Err(error) => {
                if started.elapsed() >= SERVER_FAILURE_WINDOW {
                    failures = 0;
                }
                failures += 1;
                tracing::error!("web server stopped ({failures}): {error:#}");
                wikimisc::telemetry::event(wikimisc::telemetry::Level::Error, format!("web server stopped: {error}"));
                if failures >= MAX_SERVER_FAILURES {
                    wikimisc::telemetry::shutdown(wikimisc::telemetry::ExitReason::Other(format!(
                        "web server stopped: {error}"
                    )))
                    .await;
                    return Err(error.into());
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}
