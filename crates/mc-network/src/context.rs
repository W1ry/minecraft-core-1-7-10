//! What the network layer needs from the rest of the server, expressed as
//! traits so `mc-network` never depends on `mc-server` or `mc-world`.

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use mc_core::GameProfile;
use mc_core::crypto::ServerKeyPair;
use mc_protocol::status_response::ServerStatusResponse;
use tokio::sync::mpsc;

use crate::session::NewPlayerSession;

/// Transport and login settings.
#[derive(Debug, Clone)]
pub struct NetworkConfig {
    /// `online-mode`: verify players with the Mojang session server.
    pub online_mode: bool,
    /// `ReadTimeoutHandler(30)`: drop peers that send nothing for this long.
    pub read_timeout: Duration,
    /// `NetHandlerLoginServer`: 600 ticks (30 s) to finish logging in.
    pub login_timeout: Duration,
    /// Inbound PLAY packets buffered per connection before the socket stops
    /// being read (TCP backpressure).
    pub inbound_capacity: usize,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            online_mode: true,
            read_timeout: Duration::from_secs(30),
            login_timeout: Duration::from_millis(600 * 50),
            inbound_capacity: 4096,
        }
    }
}

/// Server facts the legacy (`0xFE`) ping reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyStatus {
    /// `getMOTD()`.
    pub motd: String,
    /// `getCurrentPlayerCount()`.
    pub online: i32,
    /// `getMaxPlayers()`.
    pub max: i32,
}

/// Source of server list ping data (`MinecraftServer.getServerStatusResponse`).
pub trait StatusProvider: Send + Sync + 'static {
    /// The current status JSON (MOTD, player counts and sample, version, favicon).
    fn status_response(&self) -> ServerStatusResponse;

    /// The values the legacy ping formats into its reply.
    fn legacy_status(&self) -> LegacyStatus;
}

/// `ServerConfigurationManager.allowUserToConnect`: bans, whitelist and the
/// player limit.
pub trait AdmissionGuard: Send + Sync + 'static {
    /// `None` admits the player; `Some(reason)` kicks them with that text.
    fn allow_user_to_connect(&self, address: SocketAddr, profile: &GameProfile) -> Option<String>;
}

/// The session server could not be reached or answered garbage
/// (`AuthenticationUnavailableException`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("authentication unavailable: {0}")]
pub struct AuthUnavailable(pub String);

/// Boxed future returned by [`SessionService::has_joined`].
pub type HasJoinedFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<GameProfile>, AuthUnavailable>> + Send + 'a>>;

/// `MinecraftSessionService.hasJoinedServer`.
pub trait SessionService: Send + Sync + 'static {
    /// Asks whether `username` joined the server identified by `server_hash`.
    ///
    /// `Ok(None)` means the session is invalid ("Failed to verify username!").
    fn has_joined<'a>(&'a self, username: &'a str, server_hash: &'a str) -> HasJoinedFuture<'a>;
}

/// Everything a connection task needs, shared by all connections.
pub struct NetworkContext {
    /// Settings.
    pub config: NetworkConfig,
    /// Server RSA key pair (`MinecraftServer.getKeyPair`).
    pub key_pair: Arc<ServerKeyPair>,
    /// Server list data.
    pub status: Arc<dyn StatusProvider>,
    /// Login admission checks.
    pub admission: Arc<dyn AdmissionGuard>,
    /// Mojang (or test) session verification.
    pub sessions: Arc<dyn SessionService>,
    /// Where logged-in players are handed to the server.
    pub new_players: mpsc::Sender<NewPlayerSession>,
}

impl std::fmt::Debug for NetworkContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkContext")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}
