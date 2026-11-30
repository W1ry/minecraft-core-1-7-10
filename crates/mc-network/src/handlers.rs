//! Pre-PLAY handlers: `PingResponseHandler`, `NetHandlerHandshakeTCP`,
//! `NetHandlerStatusServer` and `NetHandlerLoginServer`, run sequentially by
//! one task per connection.
//!
//! Error handling follows vanilla's two paths:
//! - decode failures and failures in *priority* packets (handshake, status)
//!   are Netty exceptions: the channel closes without a packet;
//! - failures in the queued login packets (`C00PacketLoginStart`,
//!   `C01PacketEncryptionResponse`) are tick exceptions: the server sends
//!   `S40PacketDisconnect("Internal server error")` (with its PLAY id) and closes.

use std::net::SocketAddr;
use std::sync::Arc;

use mc_core::GameProfile;
use mc_core::PROTOCOL_VERSION;
use mc_core::chat::ChatComponent;
use mc_core::crypto::{create_new_shared_key, server_hash_hex};
use mc_protocol::legacy_ping::{self, LegacyPingInfo};
use mc_protocol::packets::handshake::HandshakeServerbound;
use mc_protocol::packets::login::{self, LoginServerbound};
use mc_protocol::packets::play::clientbound;
use mc_protocol::packets::status::{self, StatusServerbound};
use mc_protocol::{Clientbound, ConnectionState, Serverbound};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tracing::{debug, error, info, warn};

use crate::context::{AuthUnavailable, NetworkContext};
use crate::session::spawn_play;
use crate::transport::Transport;

/// Serves one accepted socket until it is handed off to PLAY or closed.
pub(crate) async fn serve_connection(
    stream: TcpStream,
    addr: SocketAddr,
    ctx: Arc<NetworkContext>,
) {
    let mut t = Transport::new(stream, addr, ctx.config.read_timeout);

    // PingResponseHandler: only the very first chunk read is inspected.
    if let Err(e) = t.read.fill().await {
        debug!("{addr} closed before sending anything: {e}");
        return;
    }
    if let Some(kind) = legacy_ping::detect(t.read.buffered()) {
        let status = ctx.status.legacy_status();
        let info = LegacyPingInfo {
            motd: &status.motd,
            version: mc_core::MINECRAFT_VERSION,
            online: status.online,
            max: status.max,
        };
        debug!("Ping: ({kind:?}) from {addr}");
        let reply = legacy_ping::encode_response(&legacy_ping::response_text(kind, &info));
        if t.write.write_raw(&reply).await.is_ok() {
            t.write.shutdown().await;
        }
        return;
    }

    let handshake = match t.read.read_packet().await {
        Ok(Serverbound::Handshake(HandshakeServerbound::Handshake(h))) => h,
        Ok(_) => return,
        Err(e) => {
            debug!("{addr} failed during handshake: {e}");
            return;
        }
    };
    match handshake.requested_state() {
        Some(ConnectionState::Login) => {
            t.set_state(ConnectionState::Login);
            let refusal = match handshake.protocol_version {
                v if v > PROTOCOL_VERSION => Some("Outdated server! I'm still on 1.7.10"),
                v if v < PROTOCOL_VERSION => Some("Outdated client! Please use 1.7.10"),
                _ => None,
            };
            if let Some(text) = refusal {
                let packet = login_disconnect(text);
                t.send_and_close(&packet).await;
                return;
            }
            login(t, ctx).await;
        }
        Some(ConnectionState::Status) => {
            t.set_state(ConnectionState::Status);
            status(t, ctx).await;
        }
        // "Invalid intention": an exception on the Netty thread closes the channel.
        other => debug!("{addr} sent invalid intention {other:?}"),
    }
}

fn login_disconnect(text: &str) -> Clientbound {
    Clientbound::Login(
        login::LoginDisconnect {
            reason: ChatComponent::text(text),
        }
        .into(),
    )
}

/// `NetHandlerStatusServer`: answers every query and ping until the client closes.
async fn status(mut t: Transport, ctx: Arc<NetworkContext>) {
    loop {
        let reply: Clientbound = match t.read.read_packet().await {
            Ok(Serverbound::Status(StatusServerbound::ServerQuery(_))) => Clientbound::Status(
                status::ServerInfo {
                    response: ctx.status.status_response(),
                }
                .into(),
            ),
            Ok(Serverbound::Status(StatusServerbound::Ping(p))) => Clientbound::Status(
                status::Pong {
                    client_time: p.client_time,
                }
                .into(),
            ),
            Ok(_) => return,
            Err(e) => {
                debug!("{} status connection ended: {e}", t.addr);
                return;
            }
        };
        if t.send(&reply).await.is_err() {
            return;
        }
    }
}

/// `NetHandlerLoginServer.LoginState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoginState {
    Hello,
    Key,
    Authenticating,
}

/// What woke the login task.
enum Event {
    Timeout,
    Auth(Result<Result<Option<GameProfile>, AuthUnavailable>, tokio::task::JoinError>),
    Packet(Result<Serverbound, crate::error::ConnectionError>),
}

/// Outcome of handling one login packet.
enum Step {
    Continue,
    /// `AUTHENTICATING`: the `hasJoined` request is running.
    Authenticate(JoinHandle<Result<Option<GameProfile>, AuthUnavailable>>),
    /// `READY_TO_ACCEPT` with this profile.
    Ready(GameProfile),
    /// Tick-thread exception: `S40("Internal server error")` and close.
    InternalError(String),
}

struct Login {
    state: LoginState,
    nonce: [u8; 4],
    profile: Option<GameProfile>,
}

impl Login {
    fn describe(&self, addr: SocketAddr) -> String {
        match &self.profile {
            Some(p) => format!("{p:?} ({addr})"),
            None => addr.to_string(),
        }
    }
}

/// `NetHandlerLoginServer`.
async fn login(mut t: Transport, ctx: Arc<NetworkContext>) {
    let key = create_new_shared_key();
    let mut lg = Login {
        state: LoginState::Hello,
        nonce: [key[0], key[1], key[2], key[3]],
        profile: None,
    };
    let deadline = tokio::time::sleep(ctx.config.login_timeout);
    tokio::pin!(deadline);

    let mut auth: Option<JoinHandle<Result<Option<GameProfile>, AuthUnavailable>>> = None;
    let ready = loop {
        let event = tokio::select! {
            () = &mut deadline => Event::Timeout,
            result = async { auth.as_mut().expect("guarded by is_some").await }, if auth.is_some() => {
                Event::Auth(result)
            }
            packet = t.read.read_packet() => Event::Packet(packet),
        };
        let step = match event {
            Event::Timeout => {
                close_login(t, &lg, "Took too long to log in").await;
                return;
            }
            Event::Auth(result) => {
                auth = None;
                let name = lg
                    .profile
                    .as_ref()
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                match result {
                    Ok(Ok(Some(profile))) => {
                        info!("UUID of player {} is {:?}", profile.name, profile.id);
                        Step::Ready(profile)
                    }
                    Ok(Ok(None)) => {
                        close_login(t, &lg, "Failed to verify username!").await;
                        error!("Username '{name}' tried to join with an invalid session");
                        return;
                    }
                    Ok(Err(e)) => {
                        close_login(
                            t,
                            &lg,
                            "Authentication servers are down. Please try again later, sorry!",
                        )
                        .await;
                        error!("Couldn't verify username because servers are unavailable: {e}");
                        return;
                    }
                    Err(join) => Step::InternalError(format!("authenticator task failed: {join}")),
                }
            }
            Event::Packet(Ok(Serverbound::Login(p))) => {
                handle_login_packet(&mut t, &ctx, &mut lg, p).await
            }
            Event::Packet(Ok(_)) => return,
            Event::Packet(Err(e)) => {
                info!("{} lost connection: {e}", lg.describe(t.addr));
                return;
            }
        };
        match step {
            Step::Continue => {}
            Step::Authenticate(handle) => auth = Some(handle),
            Step::Ready(profile) => break profile,
            Step::InternalError(message) => {
                warn!("Failed to handle packet for {}: {message}", t.addr);
                let packet = Clientbound::Play(
                    clientbound::Disconnect {
                        reason: ChatComponent::text("Internal server error"),
                    }
                    .into(),
                );
                t.send_and_close(&packet).await;
                return;
            }
        }
    };

    // READY_TO_ACCEPT -> func_147326_c.
    let profile = if ready.is_complete() {
        ready
    } else {
        GameProfile::offline(ready.name)
    };
    if let Some(reason) = ctx.admission.allow_user_to_connect(t.addr, &profile) {
        lg.profile = Some(profile);
        close_login(t, &lg, &reason).await;
        return;
    }
    let success = Clientbound::Login(
        login::LoginSuccess {
            uuid: profile.id,
            name: profile.name.clone(),
        }
        .into(),
    );
    if t.send(&success).await.is_err() {
        return;
    }
    t.set_state(ConnectionState::Play);
    let session = spawn_play(t, profile, ctx.config.inbound_capacity);
    if ctx.new_players.send(session).await.is_err() {
        warn!("server stopped accepting players; dropping login");
    }
}

async fn handle_login_packet(
    t: &mut Transport,
    ctx: &NetworkContext,
    lg: &mut Login,
    packet: LoginServerbound,
) -> Step {
    match packet {
        LoginServerbound::LoginStart(start) => {
            if lg.state != LoginState::Hello {
                return Step::InternalError("Unexpected hello packet".into());
            }
            let profile = GameProfile::unresolved(start.name);
            lg.profile = Some(profile.clone());
            if !ctx.config.online_mode {
                return Step::Ready(profile);
            }
            lg.state = LoginState::Key;
            let request = Clientbound::Login(
                login::EncryptionRequest {
                    server_id: String::new(),
                    public_key: bytes::Bytes::copy_from_slice(ctx.key_pair.public_key_der()),
                    verify_token: bytes::Bytes::copy_from_slice(&lg.nonce),
                }
                .into(),
            );
            match t.send(&request).await {
                Ok(()) => Step::Continue,
                Err(e) => Step::InternalError(e.to_string()),
            }
        }
        LoginServerbound::EncryptionResponse(resp) => {
            if lg.state != LoginState::Key {
                return Step::InternalError("Unexpected key packet".into());
            }
            // RSA private-key operations are CPU-bound: keep them off the
            // async workers.
            let key_pair = Arc::clone(&ctx.key_pair);
            let nonce = lg.nonce;
            let decrypted = tokio::task::spawn_blocking(move || {
                let token_ok = key_pair
                    .decrypt(&resp.verify_token)
                    .is_ok_and(|token| token == nonce);
                token_ok.then(|| key_pair.decrypt_shared_key(&resp.shared_secret))
            })
            .await;
            let secret = match decrypted {
                Ok(Some(Ok(secret))) => secret,
                Ok(None) => return Step::InternalError("Invalid nonce!".into()),
                Ok(Some(Err(e))) => return Step::InternalError(format!("bad shared secret: {e}")),
                Err(e) => return Step::InternalError(format!("decryption task failed: {e}")),
            };
            lg.state = LoginState::Authenticating;
            t.enable_encryption(&secret);
            let hash = server_hash_hex("", ctx.key_pair.public_key_der(), &secret);
            let name = lg
                .profile
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_default();
            let sessions = Arc::clone(&ctx.sessions);
            Step::Authenticate(tokio::spawn(async move {
                sessions.has_joined(&name, &hash).await
            }))
        }
    }
}

/// `closeConnection(reason)`: `S00PacketDisconnect` (login) then close.
async fn close_login(t: Transport, lg: &Login, reason: &str) {
    info!("Disconnecting {}: {reason}", lg.describe(t.addr));
    t.send_and_close(&login_disconnect(reason)).await;
}
