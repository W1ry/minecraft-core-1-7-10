//! `mc-server` — the Minecraft 1.7.10 server runtime.
//!
//! Phase A: `server.properties`, the 20 TPS loop, a hardcoded superflat
//! world with an off-tick compressed chunk cache, player join/leave,
//! keep-alives and movement tracking. A vanilla 1.7.10 client can ping, log
//! in (offline or online mode), spawn and walk around.
//!
//! Specification: `docs/rust-migration/04_Modules/Server_Runtime_and_Modding.md`.

pub mod favicon;
pub mod lists;
pub mod persistence;
pub mod player;
pub mod player_nbt;
pub mod properties;
pub mod server;
pub mod world;

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use mc_core::crypto::ServerKeyPair;
use mc_network::{
    AdmissionGuard, MojangSessionService, NetworkConfig, NetworkContext, NetworkSystem,
    PlayConnection, SessionService, StatusProvider,
};
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::properties::ServerProperties;
use crate::server::{Server, SharedStatus, run_loop};

/// Everything needed to start a server.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Parsed `server.properties`.
    pub properties: ServerProperties,
    /// Server directory (`--universe`): `server-icon.png` lives here.
    pub directory: PathBuf,
    /// Overrides `server-port` (`--port`).
    pub port_override: Option<u16>,
}

/// A running server.
#[derive(Debug)]
pub struct ServerHandle {
    local_addr: SocketAddr,
    running: Arc<AtomicBool>,
    tick_thread: Option<JoinHandle<Vec<PlayConnection>>>,
    network: Option<NetworkSystem>,
}

impl ServerHandle {
    /// Address the listener is bound to.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// `initiateShutdown` + `stopServer`: stop accepting, kick everyone with
    /// "Server closed" and wait for the tick thread to finish.
    pub async fn stop(mut self) {
        info!("Stopping server");
        if let Some(net) = self.network.take() {
            net.shutdown().await;
        }
        self.running.store(false, Ordering::Release);
        let Some(thread) = self.tick_thread.take() else {
            return;
        };
        let kicked = tokio::task::spawn_blocking(move || thread.join())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        // Give the writer tasks time to flush "Server closed" to everyone.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while kicked.iter().any(PlayConnection::is_open) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
}

/// `level-seed`: empty means random, a number is used as-is (unless it is
/// 0), anything else hashes like `String.hashCode()`.
#[must_use]
pub fn parse_seed(text: &str) -> i64 {
    let random = || mc_core::JavaRandom::new_unseeded().next_long();
    if text.is_empty() {
        return random();
    }
    match text.parse::<i64>() {
        Ok(0) => random(),
        Ok(v) => v,
        Err(_) => i64::from(
            text.encode_utf16()
                .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c))),
        ),
    }
}

/// Opens `<universe>/<level-name>`, loading `level.dat` or creating a new
/// (superflat) world, and starts the save worker.
fn open_world(universe: &std::path::Path, props: &ServerProperties) -> io::Result<server::Storage> {
    let handler = mc_storage::SaveHandler::open(universe, &props.level_name)
        .map_err(|e| io::Error::other(e.to_string()))?;
    let loaded = handler.load_world_info().map_err(|e| {
        io::Error::other(format!(
            "level.dat and level.dat_old in {} are unreadable ({e}); refusing to overwrite them",
            handler.world_dir().display()
        ))
    })?;
    let info = match loaded {
        Some(info) => {
            info!("Loading world \"{}\"", props.level_name);
            info
        }
        None => {
            info!("Creating world \"{}\"", props.level_name);
            // Phase A only generates superflat terrain, so the world is
            // recorded as FLAT whatever level-type says.
            let mut info = mc_storage::WorldInfo::new(
                props.level_name.clone(),
                parse_seed(&props.level_seed),
                props.gamemode,
                props.generate_structures,
                props.hardcore,
                "flat",
                props.generator_settings.clone(),
            );
            let (x, y, z) = crate::world::FlatWorld::new().spawn;
            (info.spawn_x, info.spawn_y, info.spawn_z) = (x, y, z);
            info.initialized = true;
            info
        }
    };
    let mut profile_cache =
        mc_storage::ProfileCache::new(universe.join(mc_storage::profile_cache::USERCACHE_FILE));
    if let Err(e) = profile_cache.load(mc_core::java_date::now_millis()) {
        warn!("Failed to load usercache.json, starting empty: {e}");
        profile_cache =
            mc_storage::ProfileCache::new(universe.join(mc_storage::profile_cache::USERCACHE_FILE));
    }
    let worker = persistence::SaveWorker::start(Arc::new(handler))?;
    Ok(server::Storage {
        worker,
        info,
        profile_cache,
    })
}

/// Starts the network listener and the tick thread. Must be called inside
/// a multi-threaded Tokio runtime.
pub async fn start(config: ServerConfig) -> io::Result<ServerHandle> {
    let props = config.properties;
    info!(
        "Starting minecraft server version {}",
        mc_core::MINECRAFT_VERSION
    );
    info!("Generating keypair");
    let key_pair = ServerKeyPair::generate().map_err(|e| io::Error::other(e.to_string()))?;

    let favicon = favicon::load(&config.directory.join("server-icon.png"));
    let lists = lists::ServerLists::load(&config.directory, props.white_list)?;
    let status = Arc::new(SharedStatus::new(
        props.motd.clone(),
        props.max_players,
        favicon,
        lists,
    ));
    if !props.online_mode {
        warn!("**** SERVER IS RUNNING IN OFFLINE/INSECURE MODE!");
        warn!("The server will make no attempt to authenticate usernames. Beware.");
    }
    let sessions: Arc<dyn SessionService> =
        Arc::new(MojangSessionService::new().map_err(|e| io::Error::other(e.to_string()))?);

    let (tx, rx) = mpsc::channel(64);
    let ctx = Arc::new(NetworkContext {
        config: NetworkConfig {
            online_mode: props.online_mode,
            ..NetworkConfig::default()
        },
        key_pair: Arc::new(key_pair),
        status: Arc::clone(&status) as Arc<dyn StatusProvider>,
        admission: Arc::clone(&status) as Arc<dyn AdmissionGuard>,
        sessions,
        new_players: tx,
    });

    let ip: IpAddr = if props.server_ip.is_empty() {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    } else {
        props
            .server_ip
            .parse()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("server-ip: {e}")))?
    };
    let port = match config.port_override {
        Some(p) => p,
        None => u16::try_from(props.server_port)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "server-port out of range"))?,
    };

    let storage = open_world(&config.directory, &props)?;
    let mut server = Server::new(props, rx, status, storage);
    server.prepare_spawn_area();
    server.save_level();

    info!("Starting Minecraft server on {ip}:{port}");
    let network = NetworkSystem::bind(SocketAddr::new(ip, port), ctx)
        .await
        .inspect_err(|e| {
            warn!("**** FAILED TO BIND TO PORT!");
            warn!("The exception was: {e}");
            warn!("Perhaps a server is already running on that port?");
        })?;
    let local_addr = network.local_addr();

    let running = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&running);
    let tick_thread = std::thread::Builder::new()
        .name("Server thread".into())
        .spawn(move || run_loop(&mut server, &flag))?;
    info!("Done! Listening on {local_addr}");
    Ok(ServerHandle {
        local_addr,
        running,
        tick_thread: Some(tick_thread),
        network: Some(network),
    })
}
