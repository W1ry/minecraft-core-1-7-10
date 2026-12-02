//! End-to-end tests: a real listener on 127.0.0.1 and a test client speaking
//! protocol 5 through the `mc-protocol` codec.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use mc_core::GameProfile;
use mc_core::chat::{ChatComponent, TranslationArg};
use mc_core::crypto::{
    ServerKeyPair, create_new_shared_key, decode_public_key, encrypt_data, server_hash_hex,
};
use mc_core::util::offline_player_uuid;
use mc_network::{
    AdmissionGuard, AuthUnavailable, HasJoinedFuture, InboundEvent, LegacyStatus, NetworkConfig,
    NetworkContext, NetworkSystem, NewPlayerSession, SessionService, StatusProvider,
};
use mc_protocol::cipher::{StreamDecryptor, StreamEncryptor};
use mc_protocol::packets::handshake::Handshake;
use mc_protocol::packets::login::{self, LoginClientbound};
use mc_protocol::packets::play::{self, PlayClientbound};
use mc_protocol::packets::status::{self, StatusClientbound};
use mc_protocol::status_response::{PlayerCountData, ServerStatusResponse, VersionInfo};
use mc_protocol::{
    Clientbound, ConnectionState, Serverbound, decode_packet, encode_packet, split_frame,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(10);

fn key_pair() -> Arc<ServerKeyPair> {
    static KEY: OnceLock<Arc<ServerKeyPair>> = OnceLock::new();
    Arc::clone(KEY.get_or_init(|| Arc::new(ServerKeyPair::generate().unwrap())))
}

struct Status;

impl StatusProvider for Status {
    fn status_response(&self) -> ServerStatusResponse {
        ServerStatusResponse {
            description: Some(ChatComponent::text("A Minecraft Server")),
            players: Some(PlayerCountData {
                max: 20,
                online: 0,
                sample: Vec::new(),
            }),
            version: Some(VersionInfo {
                name: "1.7.10".into(),
                protocol: 5,
            }),
            favicon: None,
        }
    }

    fn legacy_status(&self) -> LegacyStatus {
        LegacyStatus {
            motd: "A Minecraft Server".into(),
            online: 0,
            max: 20,
        }
    }
}

/// Rejects the name "Banned".
struct Admission;

impl AdmissionGuard for Admission {
    fn allow_user_to_connect(&self, _: SocketAddr, profile: &GameProfile) -> Option<String> {
        (profile.name == "Banned").then(|| "You are banned from this server!".to_owned())
    }
}

/// Scripted session server that records what it was asked.
#[derive(Default)]
struct Sessions {
    answer: Mutex<Option<Result<Option<GameProfile>, AuthUnavailable>>>,
    asked: Mutex<Vec<(String, String)>>,
}

impl SessionService for Sessions {
    fn has_joined<'a>(&'a self, username: &'a str, server_hash: &'a str) -> HasJoinedFuture<'a> {
        self.asked
            .lock()
            .unwrap()
            .push((username.to_owned(), server_hash.to_owned()));
        let answer = self.answer.lock().unwrap().clone().unwrap_or(Ok(None));
        Box::pin(async move { answer })
    }
}

struct Server {
    addr: SocketAddr,
    players: mpsc::Receiver<NewPlayerSession>,
    sessions: Arc<Sessions>,
    _net: NetworkSystem,
}

async fn start(config: NetworkConfig) -> Server {
    let sessions = Arc::new(Sessions::default());
    let (tx, rx) = mpsc::channel(8);
    let ctx = Arc::new(NetworkContext {
        config,
        key_pair: key_pair(),
        status: Arc::new(Status),
        admission: Arc::new(Admission),
        sessions: Arc::clone(&sessions) as Arc<dyn SessionService>,
        new_players: tx,
    });
    let net = NetworkSystem::bind("127.0.0.1:0".parse().unwrap(), ctx)
        .await
        .unwrap();
    Server {
        addr: net.local_addr(),
        players: rx,
        sessions,
        _net: net,
    }
}

fn offline() -> NetworkConfig {
    NetworkConfig {
        online_mode: false,
        ..NetworkConfig::default()
    }
}

fn online() -> NetworkConfig {
    NetworkConfig {
        online_mode: true,
        ..NetworkConfig::default()
    }
}

/// Minimal protocol-5 client.
struct Client {
    stream: TcpStream,
    buf: BytesMut,
    state: ConnectionState,
    enc: Option<StreamEncryptor>,
    dec: Option<StreamDecryptor>,
}

impl Client {
    async fn connect(addr: SocketAddr) -> Self {
        Self {
            stream: TcpStream::connect(addr).await.unwrap(),
            buf: BytesMut::new(),
            state: ConnectionState::Handshaking,
            enc: None,
            dec: None,
        }
    }

    async fn send(&mut self, packet: impl Into<Serverbound>) {
        let packet = packet.into();
        let mut out = BytesMut::new();
        encode_packet(self.state, &packet, &mut BytesMut::new(), &mut out).unwrap();
        if let Some(e) = &mut self.enc {
            e.encrypt(&mut out);
        }
        self.stream.write_all(&out).await.unwrap();
    }

    async fn handshake(&mut self, protocol: i32, next: ConnectionState) {
        self.send(Serverbound::Handshake(
            Handshake {
                protocol_version: protocol,
                server_address: "localhost".into(),
                server_port: 25565,
                next_state: next.id(),
            }
            .into(),
        ))
        .await;
        self.state = next;
    }

    /// Next raw frame payload, or `None` at end of stream.
    async fn frame(&mut self) -> Option<Bytes> {
        loop {
            if let Some(f) = split_frame(&mut self.buf).unwrap() {
                return Some(f);
            }
            let start = self.buf.len();
            let n = tokio::time::timeout(WAIT, self.stream.read_buf(&mut self.buf))
                .await
                .expect("server went silent")
                .unwrap_or(0);
            if n == 0 {
                return None;
            }
            if let Some(d) = &mut self.dec {
                d.decrypt(&mut self.buf[start..]);
            }
        }
    }

    async fn recv(&mut self) -> Clientbound {
        let frame = self.frame().await.expect("connection closed");
        decode_packet(self.state, frame).unwrap().unwrap()
    }

    async fn recv_in(&mut self, state: ConnectionState) -> Clientbound {
        let frame = self.frame().await.expect("connection closed");
        decode_packet(state, frame).unwrap().unwrap()
    }

    async fn expect_closed(&mut self) {
        assert!(self.frame().await.is_none(), "expected the server to close");
    }

    fn encrypt_with(&mut self, secret: &[u8; 16]) {
        self.enc = Some(StreamEncryptor::new(secret));
        self.dec = Some(StreamDecryptor::new(secret));
    }
}

fn login_start(name: &str) -> Serverbound {
    Serverbound::Login(login::LoginStart { name: name.into() }.into())
}

fn login_disconnect_text(packet: Clientbound) -> ChatComponent {
    match packet {
        Clientbound::Login(LoginClientbound::Disconnect(d)) => d.reason,
        other => panic!("expected login disconnect, got {other:?}"),
    }
}

#[tokio::test]
async fn legacy_pings() {
    let server = start(offline()).await;
    for (request, prefix) in [
        (vec![0xFE], "A Minecraft Server\u{a7}0\u{a7}20"),
        (
            vec![0xFE, 0x01],
            "\u{a7}1\u{0}127\u{0}1.7.10\u{0}A Minecraft Server\u{0}0\u{0}20",
        ),
    ] {
        let mut s = TcpStream::connect(server.addr).await.unwrap();
        s.write_all(&request).await.unwrap();
        let mut reply = Vec::new();
        tokio::time::timeout(WAIT, s.read_to_end(&mut reply))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reply, mc_protocol::legacy_ping::encode_response(prefix));
    }
}

#[tokio::test]
async fn server_list_ping() {
    let server = start(offline()).await;
    let mut c = Client::connect(server.addr).await;
    c.handshake(5, ConnectionState::Status).await;
    c.send(Serverbound::Status(status::ServerQuery.into()))
        .await;
    match c.recv().await {
        Clientbound::Status(StatusClientbound::ServerInfo(info)) => {
            assert_eq!(info.response, Status.status_response());
        }
        other => panic!("unexpected {other:?}"),
    }
    c.send(Serverbound::Status(status::Ping { client_time: 42 }.into()))
        .await;
    assert_eq!(
        c.recv().await,
        Clientbound::Status(status::Pong { client_time: 42 }.into())
    );
}

async fn offline_login(server: &mut Server, name: &str) -> (Client, NewPlayerSession) {
    let mut c = Client::connect(server.addr).await;
    c.handshake(5, ConnectionState::Login).await;
    c.send(login_start(name)).await;
    match c.recv().await {
        Clientbound::Login(LoginClientbound::LoginSuccess(s)) => {
            assert_eq!(s.uuid, Some(offline_player_uuid(name)));
            assert_eq!(s.name, name);
        }
        other => panic!("unexpected {other:?}"),
    }
    c.state = ConnectionState::Play;
    let session = tokio::time::timeout(WAIT, server.players.recv())
        .await
        .unwrap()
        .unwrap();
    (c, session)
}

#[tokio::test]
async fn offline_login_hands_off_play_session() {
    let mut server = start(offline()).await;
    let (mut c, mut session) = offline_login(&mut server, "Steve").await;
    assert_eq!(session.profile, GameProfile::offline("Steve"));

    // Server -> client.
    assert!(
        session
            .connection
            .send(play::clientbound::KeepAlive { key: 99 })
    );
    assert_eq!(
        c.recv().await,
        Clientbound::Play(play::clientbound::KeepAlive { key: 99 }.into())
    );

    // Client -> server, in order.
    c.send(Serverbound::Play(
        play::serverbound::KeepAlive { key: 99 }.into(),
    ))
    .await;
    c.send(Serverbound::Play(
        play::serverbound::Player { on_ground: true }.into(),
    ))
    .await;
    let first = tokio::time::timeout(WAIT, session.inbound.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        first,
        InboundEvent::Packet(play::serverbound::KeepAlive { key: 99 }.into())
    );
    let second = tokio::time::timeout(WAIT, session.inbound.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        second,
        InboundEvent::Packet(play::serverbound::Player { on_ground: true }.into())
    );

    // Kick: S40 then close; the server is told the same reason.
    let reason = ChatComponent::text("Kicked by an operator.");
    session.connection.disconnect(reason.clone());
    match c.recv().await {
        Clientbound::Play(PlayClientbound::Disconnect(d)) => assert_eq!(d.reason, reason),
        other => panic!("unexpected {other:?}"),
    }
    c.expect_closed().await;
    let last = tokio::time::timeout(WAIT, session.inbound.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(last, InboundEvent::Disconnected(reason));
}

#[tokio::test]
async fn client_disconnect_is_reported() {
    let mut server = start(offline()).await;
    let (c, mut session) = offline_login(&mut server, "Alex").await;
    drop(c);
    let event = tokio::time::timeout(WAIT, session.inbound.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        event,
        InboundEvent::Disconnected(ChatComponent::translation(
            "disconnect.endOfStream",
            Vec::new()
        ))
    );
}

#[tokio::test]
async fn bad_play_packet_disconnects_with_internal_exception() {
    let mut server = start(offline()).await;
    let (mut c, mut session) = offline_login(&mut server, "Alex").await;
    // Packet id 0x18 does not exist serverbound.
    c.stream.write_all(&[0x01, 0x18]).await.unwrap();
    let event = tokio::time::timeout(WAIT, session.inbound.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        event,
        InboundEvent::Disconnected(ChatComponent::translation(
            "disconnect.genericReason",
            vec![TranslationArg::Text(
                "Internal Exception: java.io.IOException: Bad packet id 24".into()
            )],
        ))
    );
}

async fn begin_online_login(server: &Server, name: &str) -> (Client, login::EncryptionRequest) {
    let mut c = Client::connect(server.addr).await;
    c.handshake(5, ConnectionState::Login).await;
    c.send(login_start(name)).await;
    match c.recv().await {
        Clientbound::Login(LoginClientbound::EncryptionRequest(r)) => (c, r),
        other => panic!("unexpected {other:?}"),
    }
}

async fn answer_encryption(
    c: &mut Client,
    req: &login::EncryptionRequest,
    token: &[u8],
) -> [u8; 16] {
    let key = decode_public_key(&req.public_key).unwrap();
    let secret = create_new_shared_key();
    c.send(Serverbound::Login(
        login::EncryptionResponse {
            shared_secret: encrypt_data(&key, &secret).unwrap().into(),
            verify_token: encrypt_data(&key, token).unwrap().into(),
        }
        .into(),
    ))
    .await;
    c.encrypt_with(&secret);
    secret
}

#[tokio::test]
async fn online_login_verifies_session_and_encrypts() {
    let mut server = start(online()).await;
    let id = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
    *server.sessions.answer.lock().unwrap() = Some(Ok(Some(GameProfile {
        id: Some(id),
        name: "Notch".into(),
        properties: Vec::new(),
    })));

    let (mut c, req) = begin_online_login(&server, "Notch").await;
    assert_eq!(req.server_id, "");
    assert_eq!(req.public_key.as_ref(), key_pair().public_key_der());
    assert_eq!(req.verify_token.len(), 4);
    let secret = answer_encryption(&mut c, &req, &req.verify_token.clone()).await;

    // S02 arrives encrypted.
    match c.recv().await {
        Clientbound::Login(LoginClientbound::LoginSuccess(s)) => {
            assert_eq!((s.uuid, s.name.as_str()), (Some(id), "Notch"));
        }
        other => panic!("unexpected {other:?}"),
    }
    let asked = server.sessions.asked.lock().unwrap().clone();
    assert_eq!(
        asked,
        [(
            "Notch".to_owned(),
            server_hash_hex("", key_pair().public_key_der(), &secret)
        )]
    );

    // The PLAY stream stays encrypted in both directions.
    c.state = ConnectionState::Play;
    let mut session = tokio::time::timeout(WAIT, server.players.recv())
        .await
        .unwrap()
        .unwrap();
    session
        .connection
        .send(play::clientbound::KeepAlive { key: 5 });
    assert_eq!(
        c.recv().await,
        Clientbound::Play(play::clientbound::KeepAlive { key: 5 }.into())
    );
    c.send(Serverbound::Play(
        play::serverbound::KeepAlive { key: 5 }.into(),
    ))
    .await;
    assert_eq!(
        tokio::time::timeout(WAIT, session.inbound.recv())
            .await
            .unwrap()
            .unwrap(),
        InboundEvent::Packet(play::serverbound::KeepAlive { key: 5 }.into())
    );
}

#[tokio::test]
async fn wrong_nonce_is_an_internal_error() {
    let server = start(online()).await;
    let (mut c, req) = begin_online_login(&server, "Notch").await;
    let key = decode_public_key(&req.public_key).unwrap();
    c.send(Serverbound::Login(
        login::EncryptionResponse {
            shared_secret: encrypt_data(&key, &create_new_shared_key()).unwrap().into(),
            verify_token: encrypt_data(&key, &[0, 0, 0, 0]).unwrap().into(),
        }
        .into(),
    ))
    .await;
    // Vanilla sends a PLAY-state S40 while the client is still in LOGIN.
    match c.recv_in(ConnectionState::Play).await {
        Clientbound::Play(PlayClientbound::Disconnect(d)) => {
            assert_eq!(d.reason, ChatComponent::text("Internal server error"));
        }
        other => panic!("unexpected {other:?}"),
    }
    c.expect_closed().await;
}

#[tokio::test]
async fn failed_and_unavailable_authentication() {
    let server = start(online()).await;
    for (answer, text) in [
        (Ok(None), "Failed to verify username!"),
        (
            Err(AuthUnavailable("down".into())),
            "Authentication servers are down. Please try again later, sorry!",
        ),
    ] {
        *server.sessions.answer.lock().unwrap() = Some(answer);
        let (mut c, req) = begin_online_login(&server, "Notch").await;
        answer_encryption(&mut c, &req, &req.verify_token.clone()).await;
        assert_eq!(
            login_disconnect_text(c.recv().await),
            ChatComponent::text(text)
        );
        c.expect_closed().await;
    }
}

#[tokio::test]
async fn protocol_version_mismatch() {
    let server = start(offline()).await;
    for (version, text) in [
        (4, "Outdated client! Please use 1.7.10"),
        (6, "Outdated server! I'm still on 1.7.10"),
    ] {
        let mut c = Client::connect(server.addr).await;
        c.handshake(version, ConnectionState::Login).await;
        assert_eq!(
            login_disconnect_text(c.recv().await),
            ChatComponent::text(text)
        );
        c.expect_closed().await;
    }
}

#[tokio::test]
async fn admission_rejection() {
    let server = start(offline()).await;
    let mut c = Client::connect(server.addr).await;
    c.handshake(5, ConnectionState::Login).await;
    c.send(login_start("Banned")).await;
    assert_eq!(
        login_disconnect_text(c.recv().await),
        ChatComponent::text("You are banned from this server!")
    );
    c.expect_closed().await;
}

#[tokio::test]
async fn second_hello_is_an_internal_error() {
    let server = start(online()).await;
    let (mut c, _req) = begin_online_login(&server, "Notch").await;
    c.send(login_start("Notch")).await;
    match c.recv_in(ConnectionState::Play).await {
        Clientbound::Play(PlayClientbound::Disconnect(d)) => {
            assert_eq!(d.reason, ChatComponent::text("Internal server error"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn login_timeout() {
    let server = start(NetworkConfig {
        login_timeout: Duration::from_millis(200),
        ..online()
    })
    .await;
    let (mut c, _req) = begin_online_login(&server, "Slow").await;
    assert_eq!(
        login_disconnect_text(c.recv().await),
        ChatComponent::text("Took too long to log in")
    );
    c.expect_closed().await;
}

#[tokio::test]
async fn read_timeout_and_garbage_close_silently() {
    let server = start(NetworkConfig {
        read_timeout: Duration::from_millis(200),
        ..offline()
    })
    .await;

    // Silent peer.
    let mut c = Client::connect(server.addr).await;
    c.expect_closed().await;

    // Unknown handshake packet id.
    let mut c = Client::connect(server.addr).await;
    c.stream.write_all(&[0x01, 0x05]).await.unwrap();
    c.expect_closed().await;

    // Invalid intention (PLAY).
    let mut c = Client::connect(server.addr).await;
    c.handshake(5, ConnectionState::Play).await;
    c.expect_closed().await;
}

#[tokio::test]
async fn kick_is_reported_even_when_inbound_is_full() {
    let mut server = start(NetworkConfig {
        inbound_capacity: 1,
        ..offline()
    })
    .await;
    let (mut c, mut session) = offline_login(&mut server, "Spammer").await;
    for key in 0..5 {
        c.send(Serverbound::Play(
            play::serverbound::KeepAlive { key }.into(),
        ))
        .await;
    }
    // Let the reader fill the one-slot queue and block on the second packet.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let reason = ChatComponent::text("Kicked");
    session.connection.disconnect(reason.clone());
    c.recv().await;
    c.expect_closed().await;

    let mut events = Vec::new();
    while let Some(e) = tokio::time::timeout(WAIT, session.inbound.recv())
        .await
        .unwrap()
    {
        events.push(e);
    }
    assert_eq!(events.last(), Some(&InboundEvent::Disconnected(reason)));
    assert!(
        events.len() <= 3,
        "reader stopped reading after the kick: {events:?}"
    );
}
