//! `mc-server` — standalone Minecraft 1.7.10 server binary.
//!
//! Hosts the 20 TPS `MinecraftServer` loop, `server.properties` handling and
//! `NetHandlerPlayServer`. In the workspace-scaffolding milestone the binary
//! initialises logging and reports the protocol it targets; the network
//! listener and tick loop are wired in Phase A milestone 5.

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    tracing::info!(
        version = mc_core::MINECRAFT_VERSION,
        protocol = mc_core::PROTOCOL_VERSION,
        "mc-server workspace build"
    );
}
