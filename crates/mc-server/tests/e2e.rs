//! Phase A end-to-end check: a real server (port 0, offline mode, view
//! distance 3) and protocol-5 test clients: ping, login, join packet order,
//! spawn chunks, walking (chunk streaming), keep-alive, join/leave
//! broadcasts and shutdown.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use mc_core::chat::{ChatComponent, TranslationArg};
use mc_protocol::packets::handshake::Handshake;
use mc_protocol::packets::login::{self, LoginClientbound};
use mc_protocol::packets::play::{PlayClientbound, serverbound};
use mc_protocol::packets::status::{self, StatusClientbound};
use mc_protocol::types::GameType;
use mc_protocol::{
    Clientbound, ConnectionState, Serverbound, decode_packet, encode_packet, split_frame,
};
use mc_server::properties::{PropertyManager, ServerProperties};
use mc_server::{ServerConfig, ServerHandle, start};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const WAIT: Duration = Duration::from_secs(15);

struct Client {
    stream: TcpStream,
    buf: BytesMut,
    state: ConnectionState,
}

impl Client {
    async fn connect(addr: SocketAddr) -> Self {
        Self {
            stream: TcpStream::connect(addr).await.unwrap(),
            buf: BytesMut::new(),
            state: ConnectionState::Handshaking,
        }
    }

    async fn send(&mut self, packet: Serverbound) {
        let mut out = BytesMut::new();
        encode_packet(self.state, &packet, &mut BytesMut::new(), &mut out).unwrap();
        self.stream.write_all(&out).await.unwrap();
    }

    async fn play(&mut self, packet: impl Into<mc_protocol::packets::play::PlayServerbound>) {
        self.send(Serverbound::Play(packet.into())).await;
    }

    async fn frame(&mut self) -> Option<Bytes> {
        loop {
            if let Some(f) = split_frame(&mut self.buf).unwrap() {
                return Some(f);
            }
            let n = tokio::time::timeout(WAIT, self.stream.read_buf(&mut self.buf))
                .await
                .expect("server went silent")
                .unwrap_or(0);
            if n == 0 {
                return None;
            }
        }
    }

    async fn recv(&mut self) -> Clientbound {
        let frame = self.frame().await.expect("connection closed");
        decode_packet(self.state, frame).unwrap().unwrap()
    }

    async fn recv_play(&mut self) -> PlayClientbound {
        match self.recv().await {
            Clientbound::Play(p) => p,
            other => panic!("expected a PLAY packet, got {other:?}"),
        }
    }

    /// Next PLAY packet that is not a keep-alive, chunk, time or ping update.
    async fn recv_event(&mut self) -> PlayClientbound {
        loop {
            let p = self.recv_play().await;
            match p {
                PlayClientbound::KeepAlive(k) => {
                    self.play(serverbound::KeepAlive { key: k.key }).await;
                }
                PlayClientbound::ChunkData(_) | PlayClientbound::TimeUpdate(_) => {}
                PlayClientbound::PlayerListItem(ref i) if i.online && i.ping != 1000 => {}
                other => return other,
            }
        }
    }

    async fn login(addr: SocketAddr, name: &str) -> Self {
        let mut c = Self::connect(addr).await;
        c.send(Serverbound::Handshake(
            Handshake {
                protocol_version: 5,
                server_address: "localhost".into(),
                server_port: addr.port(),
                next_state: 2,
            }
            .into(),
        ))
        .await;
        c.state = ConnectionState::Login;
        c.send(Serverbound::Login(
            login::LoginStart { name: name.into() }.into(),
        ))
        .await;
        match c.recv().await {
            Clientbound::Login(LoginClientbound::LoginSuccess(s)) => assert_eq!(s.name, name),
            other => panic!("unexpected {other:?}"),
        }
        c.state = ConnectionState::Play;
        c
    }
}

async fn start_server() -> ServerHandle {
    let dir = std::env::temp_dir().join(format!("mc-e2e-{}-{}", std::process::id(), rand_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut pm = PropertyManager::load(dir.join("server.properties"));
    pm.set("online-mode", "false");
    pm.set("view-distance", "3");
    pm.set("gamemode", "1");
    pm.set("motd", "Rust MVP");
    let properties = ServerProperties::from_manager(&mut pm);
    start(ServerConfig {
        properties,
        directory: dir,
        port_override: Some(0),
    })
    .await
    .unwrap()
}

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

fn addr_of(h: &ServerHandle) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], h.local_addr().port()))
}

fn joined(key: &str, name: &str) -> String {
    format!("{key}:{name}")
}

fn describe_chat(p: &PlayClientbound) -> Option<String> {
    let PlayClientbound::Chat(c) = p else {
        return None;
    };
    match &c.message.content {
        mc_core::chat::ComponentContent::Translation { key, args } => {
            let name = match args.first() {
                Some(TranslationArg::Component(c)) => match &c.content {
                    mc_core::chat::ComponentContent::Text(t) => t.clone(),
                    other => format!("{other:?}"),
                },
                other => format!("{other:?}"),
            };
            Some(joined(key, &name))
        }
        other => Some(format!("{other:?}")),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn vanilla_client_session() {
    let server = start_server().await;
    let addr = addr_of(&server);

    // Server list ping. Like vanilla, player counts appear after the first
    // tick's status refresh.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut ping = Client::connect(addr).await;
    ping.send(Serverbound::Handshake(
        Handshake {
            protocol_version: 5,
            server_address: "localhost".into(),
            server_port: addr.port(),
            next_state: 1,
        }
        .into(),
    ))
    .await;
    ping.state = ConnectionState::Status;
    ping.send(Serverbound::Status(status::ServerQuery.into()))
        .await;
    match ping.recv().await {
        Clientbound::Status(StatusClientbound::ServerInfo(info)) => {
            let r = info.response;
            assert_eq!(r.description, Some(ChatComponent::text("Rust MVP")));
            assert_eq!(r.version.unwrap().protocol, 5);
            assert_eq!(r.players.unwrap().online, 0);
        }
        other => panic!("unexpected {other:?}"),
    }

    // Login and the join sequence, in vanilla order.
    let mut steve = Client::login(addr, "Steve").await;
    let PlayClientbound::JoinGame(join) = steve.recv_play().await else {
        panic!("S01 first")
    };
    assert_eq!(join.game_type, GameType::Creative);
    assert_eq!((join.dimension, join.level_type.as_str()), (0, "flat"));
    let PlayClientbound::CustomPayload(brand) = steve.recv_play().await else {
        panic!("MC|Brand second")
    };
    assert_eq!(
        (brand.channel.as_str(), brand.data.as_ref()),
        ("MC|Brand", &b"vanilla"[..])
    );
    assert!(matches!(steve.recv_play().await, PlayClientbound::SpawnPosition(s) if s.y == 4));
    let PlayClientbound::PlayerAbilities(abilities) = steve.recv_play().await else {
        panic!("S39")
    };
    assert!(abilities.creative_mode && abilities.allow_flying && abilities.invulnerable);
    assert!(matches!(steve.recv_play().await, PlayClientbound::HeldItemChange(h) if h.slot == 0));
    assert!(
        matches!(steve.recv_play().await, PlayClientbound::PlayerListItem(i) if i.name == "Steve")
    );
    let PlayClientbound::PlayerPosLook(spawn) = steve.recv_play().await else {
        panic!("S08")
    };
    assert_eq!(
        spawn.y,
        4.0 + 1.620_000_004_768_371_6,
        "eye height on the flat surface"
    );
    assert!(spawn.x.fract().abs() == 0.5 && spawn.z.fract().abs() == 0.5);
    assert!(matches!(
        steve.recv_play().await,
        PlayClientbound::TimeUpdate(_)
    ));

    // Spawn chunks: 7x7 for view distance 3, centre first, each a flat column.
    let centre = ((spawn.x as i32) >> 4, (spawn.z as i32) >> 4);
    let mut chunks = Vec::new();
    while chunks.len() < 49 {
        match steve.recv_play().await {
            PlayClientbound::ChunkData(c) => {
                assert!(c.ground_up_continuous);
                assert_eq!(c.primary_bit_mask, 1);
                let data = c.inflate().unwrap();
                assert_eq!((data[0], data[3 * 256]), (7, 2), "bedrock and grass");
                chunks.push((c.x, c.z));
            }
            PlayClientbound::KeepAlive(_)
            | PlayClientbound::TimeUpdate(_)
            | PlayClientbound::PlayerListItem(_) => {}
            other => panic!("unexpected during chunk stream: {other:?}"),
        }
    }
    assert_eq!(chunks[0], centre);
    let unique: HashSet<_> = chunks.iter().copied().collect();
    assert_eq!(unique.len(), 49);
    assert!(
        unique
            .iter()
            .all(|&(x, z)| (x - centre.0).abs() <= 3 && (z - centre.1).abs() <= 3)
    );

    // Confirm the teleport, then walk 32 blocks east: new chunks stream in
    // and the column that left the view is unloaded.
    let (mut x, y, z) = (spawn.x, 4.0, spawn.z);
    steve
        .play(serverbound::PlayerPosLook {
            x,
            y,
            stance: y + 1.62,
            z,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: true,
        })
        .await;
    for _ in 0..32 {
        x += 1.0;
        steve
            .play(serverbound::PlayerPosition {
                x,
                y,
                stance: y + 1.62,
                z,
                on_ground: true,
            })
            .await;
    }
    let mut loaded = HashSet::new();
    let mut unloaded = HashSet::new();
    let mut health = false;
    let deadline = tokio::time::Instant::now() + WAIT;
    while (loaded.len() < 14 || unloaded.len() < 14 || !health)
        && tokio::time::Instant::now() < deadline
    {
        match steve.recv_play().await {
            PlayClientbound::ChunkData(c) if c.primary_bit_mask == 0 => {
                unloaded.insert((c.x, c.z));
            }
            PlayClientbound::ChunkData(c) => {
                loaded.insert((c.x, c.z));
            }
            PlayClientbound::UpdateHealth(h) => {
                assert_eq!((h.health, h.food), (20.0, 20));
                health = true;
            }
            PlayClientbound::KeepAlive(k) => {
                steve.play(serverbound::KeepAlive { key: k.key }).await
            }
            _ => {}
        }
    }
    let new_centre = ((x as i32) >> 4, centre.1);
    assert!(health, "first accepted move syncs health");
    assert!(
        loaded.iter().all(|c| (c.0 - new_centre.0).abs() <= 3),
        "{loaded:?}"
    );
    assert!(loaded.iter().any(|c| c.0 == new_centre.0 + 3));
    assert!(
        unloaded.iter().all(|c| c.0 < new_centre.0 - 3),
        "{unloaded:?}"
    );

    // Keep-alive within ~2 s; illegal stance is kicked.
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        assert!(tokio::time::Instant::now() < deadline, "no keep-alive");
        if let PlayClientbound::KeepAlive(k) = steve.recv_play().await {
            steve.play(serverbound::KeepAlive { key: k.key }).await;
            break;
        }
    }

    // A second player: Steve sees the join message and list entry.
    let mut alex = Client::login(addr, "Alex").await;
    assert_eq!(
        describe_chat(&steve.recv_event().await).as_deref(),
        Some("multiplayer.player.joined:Alex")
    );
    assert!(
        matches!(steve.recv_event().await, PlayClientbound::PlayerListItem(i) if i.name == "Alex" && i.online)
    );

    // Alex sends an illegal stance and is kicked; Steve sees the leave.
    let PlayClientbound::PlayerPosLook(a_spawn) = (async {
        loop {
            if let p @ PlayClientbound::PlayerPosLook(_) = alex.recv_play().await {
                return p;
            }
        }
    })
    .await
    else {
        unreachable!()
    };
    let ay = a_spawn.y - 1.620_000_004_768_371_6;
    alex.play(serverbound::PlayerPosition {
        x: a_spawn.x,
        y: ay,
        stance: ay + 1.62,
        z: a_spawn.z,
        on_ground: true,
    })
    .await;
    alex.play(serverbound::PlayerPosition {
        x: a_spawn.x,
        y: ay,
        stance: ay + 5.0,
        z: a_spawn.z,
        on_ground: true,
    })
    .await;
    loop {
        if let PlayClientbound::Disconnect(d) = alex.recv_play().await {
            assert_eq!(d.reason, ChatComponent::text("Illegal stance"));
            break;
        }
    }
    assert_eq!(
        describe_chat(&steve.recv_event().await).as_deref(),
        Some("multiplayer.player.left:Alex")
    );
    assert!(
        matches!(steve.recv_event().await, PlayClientbound::PlayerListItem(i) if i.name == "Alex" && !i.online)
    );

    // Shutdown kicks with "Server closed".
    server.stop().await;
    loop {
        match steve.frame().await {
            Some(f) => {
                if let Some(Clientbound::Play(PlayClientbound::Disconnect(d))) =
                    decode_packet(ConnectionState::Play, f).unwrap()
                {
                    assert_eq!(d.reason, ChatComponent::text("Server closed"));
                    break;
                }
            }
            None => panic!("closed without S40"),
        }
    }
}
