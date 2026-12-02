//! `mc-server` binary: `MinecraftServer.main` for the dedicated server.
//!
//! ```text
//! mc-server [nogui] [--port <port>] [--universe <dir>] [--world <name>]
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use mc_server::properties::ServerProperties;
use mc_server::{ServerConfig, start};
use tracing::{error, info};

/// Command line (the subset of vanilla flags the Phase A server supports).
#[derive(Debug, Parser)]
#[command(version = mc_core::MINECRAFT_VERSION, about = "Minecraft 1.7.10 server (Rust)")]
struct Cli {
    /// Accepted for compatibility with vanilla launch scripts; there is no GUI.
    #[arg(value_parser = ["nogui"])]
    nogui: Option<String>,
    /// Also accepted as `--nogui`.
    #[arg(long = "nogui", hide = true)]
    nogui_flag: bool,
    /// Port to listen on (overrides `server-port`).
    #[arg(long)]
    port: Option<u16>,
    /// Server directory holding `server.properties` and the world.
    #[arg(long, default_value = ".")]
    universe: PathBuf,
    /// World folder name (overrides `level-name`).
    #[arg(long)]
    world: Option<String>,
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let cli = Cli::parse();

    if let Err(e) = std::fs::create_dir_all(&cli.universe) {
        error!(
            "Failed to create server directory {}: {e}",
            cli.universe.display()
        );
        return ExitCode::FAILURE;
    }
    info!("Loading properties");
    let mut properties = match ServerProperties::load(cli.universe.join("server.properties")) {
        Ok(p) => p,
        Err(e) => {
            error!("Failed to save server.properties: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(world) = cli.world {
        properties.level_name = world;
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("Netty IO")
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            error!("Failed to start the async runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(async move {
        let handle = match start(ServerConfig {
            properties,
            directory: cli.universe,
            port_override: cli.port,
        })
        .await
        {
            Ok(h) => h,
            Err(e) => {
                error!("Failed to start the server: {e}");
                return ExitCode::FAILURE;
            }
        };
        shutdown_signal().await;
        handle.stop().await;
        ExitCode::SUCCESS
    })
}

/// Resolves on Ctrl-C, or SIGTERM on Unix.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(s) => s,
            Err(e) => {
                error!("cannot listen for SIGTERM: {e}");
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
