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

    /// Next PLAY packet that is not a keep-alive, chunk, time or ping update,
    /// or entity tracking.
    async fn recv_event(&mut self) -> PlayClientbound {
        loop {
            let p = self.recv_play().await;
            match p {
                PlayClientbound::KeepAlive(k) => {
                    self.play(serverbound::KeepAlive { key: k.key }).await;
                }
                PlayClientbound::ChunkData(_) | PlayClientbound::TimeUpdate(_) => {}
                // Entity tracking of the other players.
                PlayClientbound::SpawnPlayer(_)
                | PlayClientbound::DestroyEntities(_)
                | PlayClientbound::EntityMetadata(_)
                | PlayClientbound::EntityProperties(_)
                | PlayClientbound::EntityEquipment(_)
                | PlayClientbound::EntityRelMove(_)
                | PlayClientbound::EntityLook(_)
                | PlayClientbound::EntityLookMove(_)
                | PlayClientbound::EntityTeleport(_)
                | PlayClientbound::EntityHeadLook(_)
                | PlayClientbound::Animation(_)
                | PlayClientbound::SpawnObject(_)
                | PlayClientbound::EntityVelocity(_)
                | PlayClientbound::CollectItem(_) => {}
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
    start_server_in(dir).await
}

async fn start_server_in(dir: std::path::PathBuf) -> ServerHandle {
    start_server_with(dir, &[]).await
}

async fn start_server_with(dir: std::path::PathBuf, extra: &[(&str, &str)]) -> ServerHandle {
    std::fs::create_dir_all(&dir).unwrap();
    let mut pm = PropertyManager::load(dir.join("server.properties"));
    pm.set("online-mode", "false");
    pm.set("view-distance", "3");
    pm.set("gamemode", "1");
    pm.set("motd", "Rust MVP");
    for (k, v) in extra {
        pm.set(k, *v);
    }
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
    // addSelfToInternalCraftingInventory: the window, then the cursor.
    assert!(matches!(
        steve.recv_play().await,
        PlayClientbound::WindowItems(w) if w.window_id == 0 && w.stacks.len() == 45
    ));
    assert!(matches!(
        steve.recv_play().await,
        PlayClientbound::SetSlot(s) if s.window_id == -1 && s.slot == -1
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
            | PlayClientbound::PlayerListItem(_)
            // The tracker's first update: own metadata and attributes.
            | PlayClientbound::EntityMetadata(_)
            | PlayClientbound::EntityProperties(_) => {}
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

/// Skips the join burst and returns the S08 spawn of a fresh login.
async fn spawn_of(c: &mut Client) -> mc_protocol::packets::play::clientbound::PlayerPosLook {
    loop {
        if let PlayClientbound::PlayerPosLook(p) = c.recv_play().await {
            return p;
        }
    }
}

/// Confirms the teleport and walks `steps` blocks east; returns the final feet position.
async fn walk_east(
    c: &mut Client,
    spawn: &mc_protocol::packets::play::clientbound::PlayerPosLook,
    steps: usize,
) -> (f64, f64, f64) {
    let (mut x, y, z) = (spawn.x, spawn.y - 1.620_000_004_768_371_6, spawn.z);
    c.play(serverbound::PlayerPosLook {
        x,
        y,
        stance: y + 1.62,
        z,
        yaw: 90.0,
        pitch: 10.0,
        on_ground: true,
    })
    .await;
    for _ in 0..steps {
        x += 1.0;
        c.play(serverbound::PlayerPosition {
            x,
            y,
            stance: y + 1.62,
            z,
            on_ground: true,
        })
        .await;
    }
    (x, y, z)
}

#[tokio::test(flavor = "multi_thread")]
async fn player_position_survives_relog_and_restart() {
    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-save-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);

    // Walk 20 blocks and log out.
    let mut c = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut c).await;
    let walked = walk_east(&mut c, &spawn, 20).await;
    // Let the server read the moves before the socket closes: closing with
    // unread incoming data resets the connection, which may drop them.
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(c);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Logging back in restores the position and rotation (read through the
    // save queue).
    let mut c = Client::login(addr, "Steve").await;
    let back = spawn_of(&mut c).await;
    assert_eq!((back.x, back.z), (walked.0, walked.2));
    assert_eq!((back.yaw, back.pitch), (90.0, 10.0));
    drop(c);
    tokio::time::sleep(Duration::from_millis(300)).await;
    server.stop().await;

    // Files on disk.
    let world = dir.join("world");
    for f in ["level.dat", "session.lock"] {
        assert!(world.join(f).is_file(), "{f} missing");
    }
    let regions: Vec<_> = std::fs::read_dir(world.join("region"))
        .expect("chunks are saved into region files")
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".mca"))
        .collect();
    assert!(!regions.is_empty(), "at least one .mca region file");
    let id = mc_core::util::offline_player_uuid("Steve");
    let player_file = world
        .join("playerdata")
        .join(format!("{}.dat", id.hyphenated()));
    let data = mc_core::nbt::read_compressed(std::fs::File::open(&player_file).unwrap()).unwrap();
    let pos = data.get_list("Pos", mc_core::nbt::tag_id::DOUBLE);
    assert_eq!(
        (pos.get_double_at(0), pos.get_double_at(2)),
        (walked.0, walked.2)
    );
    assert_eq!(data.get_int("playerGameType"), 1);
    assert_eq!(data.get_float("HealF"), 20.0);
    let level =
        mc_core::nbt::read_compressed(std::fs::File::open(world.join("level.dat")).unwrap())
            .unwrap();
    let level = level.get_compound("Data").unwrap().clone();
    assert_eq!(level.get_int("version"), 19133);
    assert_eq!(level.get_string("generatorName"), "flat");
    let saved_time = level.get_long("Time");
    assert!(saved_time > 0);

    // A restarted server loads both.
    let server = start_server_in(dir.clone()).await;
    let mut c = Client::login(addr_of(&server), "Steve").await;
    let mut time = None;
    let restored = loop {
        match c.recv_play().await {
            PlayClientbound::PlayerPosLook(p) => break p,
            PlayClientbound::TimeUpdate(t) => time = Some(t.total_world_time),
            _ => {}
        }
    };
    assert_eq!((restored.x, restored.z), (walked.0, walked.2));
    if time.is_none() {
        if let PlayClientbound::TimeUpdate(t) = c.recv_play().await {
            time = Some(t.total_world_time);
        }
    }
    assert!(
        time.unwrap() >= saved_time,
        "world time continues from level.dat"
    );
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn unmodelled_player_data_is_preserved() {
    use mc_core::nbt::{NbtCompound, NbtList, Tag, tag_id};

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-keep-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let id = mc_core::util::offline_player_uuid("Alex");
    let path = players.join(format!("{}.dat", id.hyphenated()));

    // A player file as vanilla would leave it: an inventory, an ender chest
    // and a bed spawn this server does not model yet.
    let mut item = NbtCompound::new();
    item.set_byte("Slot", 0);
    item.set_short("id", 276);
    item.set_byte("Count", 1);
    item.set_short("Damage", 12);
    let mut inventory = NbtList::default();
    inventory.push(Tag::Compound(item));
    let mut pos = NbtList::default();
    for v in [100.5, 4.0, -40.5] {
        pos.push(Tag::Double(v));
    }
    let mut saved = NbtCompound::new();
    saved.set_list("Pos", pos);
    saved.set_list("Inventory", inventory.clone());
    saved.set_int("SpawnX", 7);
    saved.set_int("XpLevel", 12);
    saved.set_int("playerGameType", 0);
    let mut f = std::fs::File::create(&path).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let mut c = Client::login(addr_of(&server), "Alex").await;
    let PlayClientbound::JoinGame(join) = c.recv_play().await else {
        panic!("S01 first")
    };
    assert_eq!(
        join.game_type,
        GameType::Survival,
        "saved game mode wins over the server default"
    );
    let spawn = spawn_of(&mut c).await;
    assert_eq!((spawn.x, spawn.z), (100.5, -40.5));
    drop(c);
    tokio::time::sleep(Duration::from_millis(300)).await;
    server.stop().await;

    let data = mc_core::nbt::read_compressed(std::fs::File::open(&path).unwrap()).unwrap();
    assert_eq!(data.get_list("Inventory", tag_id::COMPOUND), &inventory);
    assert_eq!(data.get_int("SpawnX"), 7);
    assert_eq!(data.get_int("XpLevel"), 12);
    assert!(data.contains_key("EnderItems") && data.contains_key("abilities"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn second_login_takes_over_with_fresh_state() {
    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-dup-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut first = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut first).await;
    let walked = walk_east(&mut first, &spawn, 12).await;
    // Let the server apply the moves before the second login arrives.
    tokio::time::sleep(Duration::from_millis(300)).await;

    let mut second = Client::login(addr, "Steve").await;
    let resumed = spawn_of(&mut second).await;
    assert_eq!(
        (resumed.x, resumed.z),
        (walked.0, walked.2),
        "state handed over without waiting for autosave"
    );
    loop {
        if let PlayClientbound::Disconnect(d) = first.recv_play().await {
            assert_eq!(
                d.reason,
                ChatComponent::text("You logged in from another location")
            );
            break;
        }
    }
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Logs in and returns the login-state disconnect text, if refused.
async fn try_login(addr: SocketAddr, name: &str) -> Result<Client, String> {
    let mut c = Client::connect(addr).await;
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
        Clientbound::Login(LoginClientbound::LoginSuccess(_)) => {
            c.state = ConnectionState::Play;
            Ok(c)
        }
        Clientbound::Login(LoginClientbound::Disconnect(d)) => match d.reason.content {
            mc_core::chat::ComponentContent::Text(t) => Err(t),
            other => Err(format!("{other:?}")),
        },
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn bans_whitelist_ops_and_usercache() {
    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-lists-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let id = |n: &str| {
        mc_core::util::offline_player_uuid(n)
            .hyphenated()
            .to_string()
    };
    std::fs::write(
        dir.join("banned-players.json"),
        format!(
            r#"[{{"uuid": "{}", "name": "Griefer", "created": "2014-06-25 12:00:00 +0000", "source": "Server", "expires": "forever", "reason": "Griefing"}}]"#,
            id("Griefer")
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("whitelist.json"),
        format!(r#"[{{"uuid": "{}", "name": "Alex"}}]"#, id("Alex")),
    )
    .unwrap();
    std::fs::write(
        dir.join("ops.json"),
        format!(
            r#"[{{"uuid": "{}", "name": "Admin", "level": 4}}]"#,
            id("Admin")
        ),
    )
    .unwrap();
    // Steve was last seen under another name.
    std::fs::write(
        dir.join("usercache.json"),
        format!(
            r#"[{{"name":"OldSteve","uuid":"{}","expiresOn":"2099-01-01 00:00:00 +0000"}}]"#,
            id("Steve")
        ),
    )
    .unwrap();

    let server = start_server_with(dir.clone(), &[("white-list", "true")]).await;
    let addr = addr_of(&server);
    assert!(
        dir.join("banned-ips.json").is_file(),
        "missing lists are created at startup"
    );

    assert_eq!(
        try_login(addr, "Griefer").await.err().as_deref(),
        Some("You are banned from this server!\nReason: Griefing")
    );
    assert_eq!(
        try_login(addr, "Steve").await.err().as_deref(),
        Some("You are not white-listed on this server!")
    );
    let mut alex = try_login(addr, "Alex").await.expect("whitelisted");
    let mut admin = try_login(addr, "Admin")
        .await
        .expect("operators bypass the whitelist");
    drop(admin.frame().await);
    server.stop().await;

    // Restart without the whitelist: Steve's rename is announced.
    let server = start_server_with(dir.clone(), &[("white-list", "false")]).await;
    let addr = addr_of(&server);
    let mut alex2 = try_login(addr, "Alex").await.unwrap();
    let _steve = try_login(addr, "Steve").await.unwrap();
    loop {
        if let PlayClientbound::Chat(c) = alex2.recv_play().await
            && let mc_core::chat::ComponentContent::Translation { key, args } = &c.message.content
            && key.starts_with("multiplayer.player.joined")
        {
            assert_eq!(key, "multiplayer.player.joined.renamed");
            assert!(matches!(&args[1], TranslationArg::Text(t) if t == "OldSteve"));
            break;
        }
    }
    server.stop().await;
    drop(alex.frame().await);

    let cache = std::fs::read_to_string(dir.join("usercache.json")).unwrap();
    assert!(
        cache.starts_with(r#"[{"name":"Steve""#),
        "most recent first: {cache}"
    );
    assert!(cache.contains("Alex") && cache.contains("Admin") && !cache.contains("OldSteve"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn creative_inventory_is_synced_and_saved() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-inv-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let stone = |count| ItemStackWire {
        item_id: 1,
        count,
        damage: 0,
        tag: None,
    };

    let mut c = Client::login(addr, "Steve").await;
    // Login sync: an empty window and the cursor.
    let items = loop {
        if let PlayClientbound::WindowItems(w) = c.recv_play().await {
            break w;
        }
    };
    assert_eq!(items.window_id, 0);
    assert_eq!(items.stacks.len(), 45);
    assert!(items.stacks.iter().all(Option::is_none));
    assert!(matches!(
        c.recv_play().await,
        PlayClientbound::SetSlot(s) if s.window_id == -1 && s.slot == -1 && s.stack.is_none()
    ));

    // Creative placement in the hotbar is echoed by detectAndSendChanges;
    // an oversized stack and an unknown item are ignored.
    c.play(serverbound::CreativeInventoryAction {
        slot: 40,
        stack: Some(stone(65)),
    })
    .await;
    c.play(serverbound::CreativeInventoryAction {
        slot: 41,
        stack: Some(ItemStackWire {
            item_id: 5000,
            count: 1,
            damage: 0,
            tag: None,
        }),
    })
    .await;
    c.play(serverbound::CreativeInventoryAction {
        slot: 36,
        stack: Some(stone(64)),
    })
    .await;
    c.play(serverbound::HeldItemChange { slot: 4 }).await;
    c.play(serverbound::HeldItemChange { slot: 9 }).await;
    loop {
        match c.recv_event().await {
            PlayClientbound::SetSlot(s) => {
                assert_eq!((s.window_id, s.slot, s.stack), (0, 36, Some(stone(64))));
                break;
            }
            PlayClientbound::UpdateHealth(_)
            | PlayClientbound::SetExperience(_)
            | PlayClientbound::EntityMetadata(_)
            | PlayClientbound::EntityProperties(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    drop(c);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Relog: the selection and the stack come back from playerdata.
    let mut c = Client::login(addr, "Steve").await;
    let held = loop {
        if let PlayClientbound::HeldItemChange(h) = c.recv_play().await {
            break h;
        }
    };
    assert_eq!(held.slot, 4);
    let items = loop {
        if let PlayClientbound::WindowItems(w) = c.recv_play().await {
            break w;
        }
    };
    assert_eq!(items.stacks[36], Some(stone(64)));
    assert_eq!(items.stacks.iter().flatten().count(), 1);
    drop(c);
    tokio::time::sleep(Duration::from_millis(300)).await;
    server.stop().await;

    let id = mc_core::util::offline_player_uuid("Steve");
    let path = dir
        .join("world")
        .join("playerdata")
        .join(format!("{}.dat", id.hyphenated()));
    let data = mc_core::nbt::read_compressed(std::fs::File::open(&path).unwrap()).unwrap();
    let inventory = data.get_list("Inventory", mc_core::nbt::tag_id::COMPOUND);
    assert_eq!(inventory.len(), 1);
    let entry = inventory.get_compound_at(0);
    assert_eq!(
        (
            entry.get_byte("Slot"),
            entry.get_short("id"),
            entry.get_byte("Count")
        ),
        (0, 1, 64)
    );
    assert_eq!(data.get_int("SelectedItemSlot"), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Waits until `c` received the chunk column `pos` (answering keep-alives).
async fn wait_for_chunk(c: &mut Client, pos: (i32, i32)) {
    loop {
        match c.recv_play().await {
            PlayClientbound::ChunkData(d) if (d.x, d.z) == pos => return,
            PlayClientbound::MapChunkBulk(b)
                if b.chunks.iter().any(|col| (col.x, col.z) == pos) =>
            {
                return;
            }
            PlayClientbound::KeepAlive(k) => c.play(serverbound::KeepAlive { key: k.key }).await,
            _ => {}
        }
    }
}

/// Next `S23` for `pos`, skipping everything else.
async fn block_change_at(
    c: &mut Client,
    pos: (i32, i32, i32),
) -> mc_protocol::packets::play::clientbound::BlockChange {
    tokio::time::timeout(Duration::from_secs(30), block_change_at_forever(c, pos))
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for a change at {pos:?}"))
}

async fn block_change_at_forever(
    c: &mut Client,
    pos: (i32, i32, i32),
) -> mc_protocol::packets::play::clientbound::BlockChange {
    // A single change comes as S23; several in one chunk in the same tick
    // (grass spreading nearby, say) as S22.
    loop {
        match c.recv_play().await {
            PlayClientbound::BlockChange(b) if (b.x, i32::from(b.y), b.z) == pos => return b,
            PlayClientbound::MultiBlockChange(m)
                if (m.chunk_x, m.chunk_z) == (pos.0 >> 4, pos.2 >> 4) =>
            {
                let key = ((pos.0 & 15) << 12 | (pos.2 & 15) << 8 | pos.1) as u16;
                if let Some(&(_, state)) = m.records.iter().rev().find(|(p, _)| *p == key) {
                    return mc_protocol::packets::play::clientbound::BlockChange {
                        x: pos.0,
                        y: pos.1 as u8,
                        z: pos.2,
                        block_id: i32::from(state >> 4),
                        metadata: (state & 15) as u8,
                    };
                }
            }
            PlayClientbound::KeepAlive(k) => c.play(serverbound::KeepAlive { key: k.key }).await,
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn creative_players_place_and_break_blocks() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-blocks-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);

    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    let alex_feet = walk_east(&mut alex, &alex_spawn, 0).await;

    // A grass block next to Steve that Alex is not standing on.
    let (fx, fz) = (feet.0.floor() as i32, feet.2.floor() as i32);
    let ground = [(2, 0), (-2, 0), (0, 2), (0, -2)]
        .iter()
        .map(|(dx, dz)| (fx + dx, 3, fz + dz))
        .find(|&(x, _, z)| {
            (f64::from(x) + 0.5 - alex_feet.0).abs() > 1.5
                || (f64::from(z) + 0.5 - alex_feet.2).abs() > 1.5
        })
        .unwrap();
    let above = (ground.0, 4, ground.2);
    wait_for_chunk(&mut alex, (above.0 >> 4, above.2 >> 4)).await;

    let stack = |id: i16| ItemStackWire {
        item_id: id,
        count: 64,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(stack(1)),
        })
        .await;
    let place = |id| serverbound::PlayerBlockPlacement {
        x: ground.0,
        y: ground.1 as u8,
        z: ground.2,
        direction: 1,
        stack: Some(stack(id)),
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    };
    steve.play(place(1)).await;

    // Steve: the clicked block and the placed one are re-sent at once.
    let clicked = block_change_at(&mut steve, ground).await;
    assert_eq!((clicked.block_id, clicked.metadata), (2, 0), "grass");
    let placed = block_change_at(&mut steve, above).await;
    assert_eq!(placed.block_id, 1, "stone placed");
    // Alex gets the flagged change on the next tick.
    let seen = block_change_at(&mut alex, above).await;
    assert_eq!(seen.block_id, 1);

    // A torch stands on the stone (metadata 5); breaking it clears the spot.
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 37,
            stack: Some(stack(50)),
        })
        .await;
    steve.play(serverbound::HeldItemChange { slot: 1 }).await;
    let torch_spot = (above.0, 5, above.2);
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: above.0,
            y: 4,
            z: above.2,
            direction: 1,
            stack: Some(stack(50)),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let torch = block_change_at(&mut steve, torch_spot).await;
    assert_eq!((torch.block_id, torch.metadata), (50, 5));
    steve
        .play(serverbound::PlayerDigging {
            status: 0,
            x: torch_spot.0,
            y: torch_spot.1 as u8,
            z: torch_spot.2,
            face: 1,
        })
        .await;
    // (the tick's re-send of the placed torch may come first)
    while block_change_at(&mut steve, torch_spot).await.block_id != 0 {}

    // Oak stairs face the player (yaw 90 from walk_east -> metadata 1).
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 38,
            stack: Some(stack(53)),
        })
        .await;
    steve.play(serverbound::HeldItemChange { slot: 2 }).await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: above.0,
            y: 4,
            z: above.2,
            direction: 1,
            stack: Some(stack(53)),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    // (the tick's re-send of the cleared spot may come first)
    let stairs = loop {
        let b = block_change_at(&mut steve, torch_spot).await;
        if b.block_id != 0 {
            break b;
        }
    };
    assert_eq!((stairs.block_id, stairs.metadata), (53, 1));

    // Creative break: Alex sees the 2001 effect and the change.
    steve
        .play(serverbound::PlayerDigging {
            status: 0,
            x: above.0,
            y: 4,
            z: above.2,
            face: 1,
        })
        .await;
    assert_eq!(block_change_at(&mut steve, above).await.block_id, 0);
    loop {
        match alex.recv_play().await {
            // (the torch broken above it gave an effect first)
            PlayClientbound::Effect(e) if i32::from(e.y) == 4 => {
                assert_eq!(
                    (e.effect_id, e.x, i32::from(e.y), e.z),
                    (2001, above.0, 4, above.2)
                );
                assert_eq!(e.data, 1, "stone, metadata 0");
                break;
            }
            PlayClientbound::KeepAlive(k) => alex.play(serverbound::KeepAlive { key: k.key }).await,
            _ => {}
        }
    }
    assert_eq!(block_change_at(&mut alex, above).await.block_id, 0);

    // Out of reach: ignored (no resync for digging).
    steve
        .play(serverbound::PlayerDigging {
            status: 0,
            x: ground.0 + 30,
            y: 3,
            z: ground.2,
            face: 1,
        })
        .await;
    drop((steve, alex));
    tokio::time::sleep(Duration::from_millis(300)).await;
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Next play packet matching `pick` (keep-alives answered, others skipped).
async fn next_matching<T>(c: &mut Client, pick: impl FnMut(&PlayClientbound) -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), next_matching_forever(c, pick))
        .await
        .expect("timed out waiting for a matching packet")
}

async fn next_matching_forever<T>(
    c: &mut Client,
    mut pick: impl FnMut(&PlayClientbound) -> Option<T>,
) -> T {
    loop {
        let p = c.recv_play().await;
        if let PlayClientbound::KeepAlive(k) = &p {
            c.play(serverbound::KeepAlive { key: k.key }).await;
            continue;
        }
        if let Some(v) = pick(&p) {
            return v;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn players_see_each_other() {
    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-track-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);

    let mut steve = Client::login(addr, "Steve").await;
    let steve_spawn = spawn_of(&mut steve).await;
    walk_east(&mut steve, &steve_spawn, 0).await;
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    let alex_feet = walk_east(&mut alex, &alex_spawn, 0).await;

    // Each sees the other spawn (S0C), with the full metadata.
    let alex_id = next_matching(&mut steve, |p| match p {
        PlayClientbound::SpawnPlayer(s) if s.name == "Alex" => Some(s.entity_id),
        _ => None,
    })
    .await;
    let steve_id = next_matching(&mut alex, |p| match p {
        PlayClientbound::SpawnPlayer(s) if s.name == "Steve" => {
            assert_eq!(s.metadata.len(), 9, "every watched object");
            Some(s.entity_id)
        }
        _ => None,
    })
    .await;
    assert_ne!(alex_id, steve_id);

    // Sneaking: Steve gets Alex's flags byte with bit 1 set.
    alex.play(serverbound::EntityAction {
        entity_id: alex_id,
        action: 1,
        jump_boost: 0,
    })
    .await;
    next_matching(&mut steve, |p| match p {
        PlayClientbound::EntityMetadata(m) if m.entity_id == alex_id => m
            .metadata
            .iter()
            .find(|e| e.id == 0)
            .filter(|e| e.value == mc_core::data_watcher::WatchedValue::Byte(2))
            .map(|_| ()),
        _ => None,
    })
    .await;

    // Alex walks two blocks: a relative move or teleport for Steve.
    for step in 1..=4 {
        alex.play(serverbound::PlayerPosition {
            x: alex_feet.0 + f64::from(step) * 0.5,
            y: alex_feet.1,
            stance: alex_feet.1 + 1.62,
            z: alex_feet.2,
            on_ground: true,
        })
        .await;
    }
    next_matching(&mut steve, |p| match p {
        PlayClientbound::EntityRelMove(m) if m.entity_id == alex_id && m.dx > 0 => Some(()),
        PlayClientbound::EntityLookMove(m) if m.entity_id == alex_id && m.dx > 0 => Some(()),
        PlayClientbound::EntityTeleport(t) if t.entity_id == alex_id => Some(()),
        _ => None,
    })
    .await;

    // Arm swing.
    alex.play(serverbound::Animation {
        entity_id: alex_id,
        animation: 1,
    })
    .await;
    next_matching(&mut steve, |p| match p {
        PlayClientbound::Animation(a) if a.entity_id == alex_id && a.animation == 0 => Some(()),
        _ => None,
    })
    .await;

    // Alex leaves: Steve gets S13.
    drop(alex);
    next_matching(&mut steve, |p| match p {
        PlayClientbound::DestroyEntities(d) if d.ids == [alex_id] => Some(()),
        _ => None,
    })
    .await;
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Follows item entity `id` on `c` (spawn, moves, teleports) until
/// `ticks` server ticks have passed; returns its last known position.
async fn follow_item(
    c: &mut Client,
    id: i32,
    start: (i32, i32, i32),
    wait: Duration,
) -> (f64, f64, f64) {
    let (mut x, mut y, mut z) = start;
    let deadline = tokio::time::Instant::now() + wait;
    while let Ok(p) = tokio::time::timeout_at(deadline, c.recv_play()).await {
        match p {
            PlayClientbound::KeepAlive(k) => c.play(serverbound::KeepAlive { key: k.key }).await,
            PlayClientbound::EntityRelMove(m) if m.entity_id == id => {
                (x, y, z) = (
                    x + i32::from(m.dx),
                    y + i32::from(m.dy),
                    z + i32::from(m.dz),
                );
            }
            PlayClientbound::EntityLookMove(m) if m.entity_id == id => {
                (x, y, z) = (
                    x + i32::from(m.dx),
                    y + i32::from(m.dy),
                    z + i32::from(m.dz),
                );
            }
            PlayClientbound::EntityTeleport(t) if t.entity_id == id => (x, y, z) = (t.x, t.y, t.z),
            _ => {}
        }
    }
    (
        f64::from(x) / 32.0,
        f64::from(y) / 32.0,
        f64::from(z) / 32.0,
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn items_are_thrown_seen_picked_up_and_saved() {
    use mc_core::data_watcher::WatchedValue;
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-items-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let stone = |count| ItemStackWire {
        item_id: 1,
        count,
        damage: 0,
        tag: None,
    };

    let mut steve = Client::login(addr, "Steve").await;
    let steve_spawn = spawn_of(&mut steve).await;
    walk_east(&mut steve, &steve_spawn, 0).await;
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(stone(5)),
        })
        .await;
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    walk_east(&mut alex, &alex_spawn, 0).await;
    let alex_id = next_matching(&mut steve, |p| match p {
        PlayClientbound::SpawnPlayer(s) if s.name == "Alex" => Some(s.entity_id),
        _ => None,
    })
    .await;

    // Q: one stone leaves the hotbar as an item entity both players see.
    steve
        .play(serverbound::PlayerDigging {
            status: 4,
            x: 0,
            y: 0,
            z: 0,
            face: 0,
        })
        .await;
    next_matching(&mut steve, |p| match p {
        // The creative echo (5) comes first.
        PlayClientbound::SetSlot(s)
            if s.window_id == 0 && s.slot == 36 && s.stack.as_ref().map(|w| w.count) == Some(4) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    let (item_id, start) = next_matching(&mut alex, |p| match p {
        PlayClientbound::SpawnObject(o) if o.kind == 2 => {
            assert_eq!(o.data, 1);
            Some((o.entity_id, (o.x, o.y, o.z)))
        }
        _ => None,
    })
    .await;
    next_matching(&mut alex, |p| match p {
        PlayClientbound::EntityMetadata(m) if m.entity_id == item_id => {
            let item = m
                .metadata
                .iter()
                .find(|e| e.id == 10)
                .map(|e| e.value.clone());
            match item {
                Some(WatchedValue::Item(Some(w))) => {
                    assert_eq!((w.id, w.count), (1, 1));
                    Some(())
                }
                other => panic!("item metadata {other:?}"),
            }
        }
        _ => None,
    })
    .await;
    next_matching(&mut alex, |p| match p {
        PlayClientbound::EntityVelocity(v) if v.entity_id == item_id => Some(()),
        _ => None,
    })
    .await;

    // After the 40-tick pickup delay Alex steps onto it and collects it.
    let (x, y, z) = follow_item(&mut alex, item_id, start, Duration::from_secs(3)).await;
    let feet = y - 0.125;
    alex.play(serverbound::PlayerPosition {
        x,
        y: feet,
        stance: feet + 1.62,
        z,
        on_ground: true,
    })
    .await;
    // onUpdateEntity runs at the position before a move applies, so the
    // next movement packet (a client sends one every tick) collects it.
    alex.play(serverbound::Player { on_ground: true }).await;
    next_matching(&mut alex, |p| match p {
        PlayClientbound::CollectItem(c) if c.collected_id == item_id => {
            assert_eq!(c.collector_id, alex_id);
            Some(())
        }
        _ => None,
    })
    .await;
    next_matching(&mut alex, |p| match p {
        PlayClientbound::SetSlot(s) if s.window_id == 0 && s.slot == 36 => {
            assert_eq!(s.stack.as_ref().map(|w| (w.item_id, w.count)), Some((1, 1)));
            Some(())
        }
        _ => None,
    })
    .await;
    next_matching(&mut alex, |p| match p {
        PlayClientbound::DestroyEntities(d) if d.ids.contains(&item_id) => Some(()),
        _ => None,
    })
    .await;
    next_matching(&mut steve, |p| match p {
        PlayClientbound::CollectItem(c) if c.collected_id == item_id => Some(()),
        _ => None,
    })
    .await;

    // Ctrl+Q throws the remaining four; they survive a restart.
    steve
        .play(serverbound::PlayerDigging {
            status: 3,
            x: 0,
            y: 0,
            z: 0,
            face: 0,
        })
        .await;
    next_matching(&mut steve, |p| match p {
        PlayClientbound::EntityMetadata(m) => {
            m.metadata
                .iter()
                .find(|e| e.id == 10)
                .and_then(|e| match &e.value {
                    WatchedValue::Item(Some(w)) if w.count == 4 => Some(()),
                    _ => None,
                })
        }
        _ => None,
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    drop(alex);
    drop(steve);
    tokio::time::sleep(Duration::from_millis(300)).await;
    server.stop().await;

    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let restored = next_matching(&mut steve, |p| match p {
        PlayClientbound::SpawnObject(o) if o.kind == 2 => Some(o.entity_id),
        _ => None,
    })
    .await;
    let saved = next_matching(&mut steve, |p| match p {
        PlayClientbound::EntityMetadata(m) if m.entity_id == restored => m
            .metadata
            .iter()
            .find(|e| e.id == 10)
            .and_then(|e| match &e.value {
                WatchedValue::Item(Some(w)) => Some((w.id, w.count)),
                _ => None,
            }),
        _ => None,
    })
    .await;
    assert_eq!(saved, (1, 4));
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_torch_drops_when_its_block_is_broken() {
    use mc_core::data_watcher::WatchedValue;
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-torch-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let above = (ground.0, 4, ground.2);
    let torch = ItemStackWire {
        item_id: 50,
        count: 64,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(torch.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(torch),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let placed = block_change_at(&mut steve, above).await;
    assert_eq!(
        (placed.block_id, placed.metadata),
        (50, 5),
        "torch standing on the ground"
    );

    // Breaking the ground knocks the torch off: it drops as an item.
    steve
        .play(serverbound::PlayerDigging {
            status: 0,
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            face: 1,
        })
        .await;
    let item = next_matching(&mut steve, |p| match p {
        PlayClientbound::SpawnObject(o) if o.kind == 2 => Some(o.entity_id),
        _ => None,
    })
    .await;
    let dropped = next_matching(&mut steve, |p| match p {
        PlayClientbound::EntityMetadata(m) if m.entity_id == item => m
            .metadata
            .iter()
            .find(|e| e.id == 10)
            .and_then(|e| match &e.value {
                WatchedValue::Item(Some(w)) => Some((w.id, w.count)),
                _ => None,
            }),
        _ => None,
    })
    .await;
    assert_eq!(dropped, (50, 1));
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn flint_and_steel_lights_a_fire() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-fire-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let above = (ground.0, 4, ground.2);
    let flint = ItemStackWire {
        item_id: 259,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(flint.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(flint),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let sound = next_matching(&mut steve, |p| match p {
        PlayClientbound::SoundEffect(s) if s.name == "fire.ignite" => Some((s.x, s.y, s.z)),
        _ => None,
    })
    .await;
    assert_eq!(
        sound,
        (above.0 * 8 + 4, above.1 * 8 + 4, above.2 * 8 + 4),
        "fire.ignite at the middle of the lit block"
    );
    let lit = block_change_at(&mut steve, above).await;
    assert_eq!(lit.block_id, 51, "fire on top of the clicked block");
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn buckets_pour_and_take_water() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-bucket-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let cell = (
        feet.0.floor() as i32,
        feet.1.floor() as i32,
        feet.2.floor() as i32,
    );
    // Looking straight down at the ground under the feet.
    steve
        .play(serverbound::PlayerLook {
            yaw: 0.0,
            pitch: 90.0,
            on_ground: true,
        })
        .await;
    for (item, block) in [(326, 8), (325, 0)] {
        let bucket = ItemStackWire {
            item_id: item,
            count: 1,
            damage: 0,
            tag: None,
        };
        steve
            .play(serverbound::CreativeInventoryAction {
                slot: 36,
                stack: Some(bucket.clone()),
            })
            .await;
        // The use-item packet a client sends when no block is targeted.
        steve
            .play(serverbound::PlayerBlockPlacement {
                x: -1,
                y: 255,
                z: -1,
                direction: 255,
                stack: Some(bucket),
                facing_x: 0.0,
                facing_y: 0.0,
                facing_z: 0.0,
            })
            .await;
        let change = block_change_at(&mut steve, cell).await;
        assert_eq!(change.block_id, block, "bucket {item} at the feet");
    }
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lily_pad_goes_on_poured_water() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-lily-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let cell = (
        feet.0.floor() as i32,
        feet.1.floor() as i32,
        feet.2.floor() as i32,
    );
    steve
        .play(serverbound::PlayerLook {
            yaw: 0.0,
            pitch: 90.0,
            on_ground: true,
        })
        .await;
    // Water poured under the feet, then a lily pad on it (both are used
    // without a targeted block, through the server's own ray trace).
    for (item, at, block) in [(326, cell, 8), (111, (cell.0, cell.1 + 1, cell.2), 111)] {
        let stack = ItemStackWire {
            item_id: item,
            count: 1,
            damage: 0,
            tag: None,
        };
        steve
            .play(serverbound::CreativeInventoryAction {
                slot: 36,
                stack: Some(stack.clone()),
            })
            .await;
        steve
            .play(serverbound::PlayerBlockPlacement {
                x: -1,
                y: 255,
                z: -1,
                direction: 255,
                stack: Some(stack),
                facing_x: 0.0,
                facing_y: 0.0,
                facing_z: 0.0,
            })
            .await;
        let change = block_change_at(&mut steve, at).await;
        assert_eq!(change.block_id, block, "item {item} at {at:?}");
    }
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sunflower_is_placed_and_broken_by_its_top() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-sunflower-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let lower = (ground.0, 4, ground.2);
    let upper = (ground.0, 5, ground.2);
    let sunflower = ItemStackWire {
        item_id: 175,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(sunflower.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(sunflower),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let placed = block_change_at(&mut steve, lower).await;
    assert_eq!((placed.block_id, placed.metadata), (175, 0));
    // walk_east faced the player east (yaw 90): the upper half's facing 3.
    let top = block_change_at(&mut steve, upper).await;
    assert_eq!((top.block_id, top.metadata), (175, 11));
    // Breaking the upper half in creative takes the lower half too.
    steve
        .play(serverbound::PlayerDigging {
            status: 0,
            x: upper.0,
            y: upper.1 as u8,
            z: upper.2,
            face: 1,
        })
        .await;
    let gone = next_matching(&mut steve, |p| match p {
        PlayClientbound::BlockChange(b)
            if (b.x, i32::from(b.y), b.z) == lower && b.block_id == 0 =>
        {
            Some(b.block_id)
        }
        PlayClientbound::MultiBlockChange(m) => m.records.iter().find_map(|&(pos, state)| {
            let (x, z, y) = (
                i32::from(pos >> 12),
                i32::from((pos >> 8) & 15),
                i32::from(pos & 255),
            );
            ((m.chunk_x * 16 + x, y, m.chunk_z * 16 + z) == lower && state >> 4 == 0).then_some(0)
        }),
        _ => None,
    })
    .await;
    assert_eq!(gone, 0);
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// The next `S35` of a filled pot at a position: its action and the item
/// and data in the pot.
async fn pot_update_at(c: &mut Client, at: (i32, i32, i32)) -> (u8, i32, i32) {
    next_matching(c, |p| match p {
        PlayClientbound::UpdateTileEntity(t) if (t.x, i32::from(t.y), t.z) == at => {
            // (the empty pot's own S35 comes first, with the placement)
            let nbt = t.nbt.as_ref().filter(|n| n.get_int("Item") != 0)?;
            Some((t.action, nbt.get_int("Item"), nbt.get_int("Data")))
        }
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flower_pot_is_filled_seen_and_kept_across_restart() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-pot-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let pot = (ground.0, 4, ground.2);
    let place = |item_id: i16, damage: i16, at: (i32, i32, i32)| {
        let stack = ItemStackWire {
            item_id,
            count: 1,
            damage,
            tag: None,
        };
        (
            serverbound::CreativeInventoryAction {
                slot: 36,
                stack: Some(stack.clone()),
            },
            serverbound::PlayerBlockPlacement {
                x: at.0,
                y: at.1 as u8,
                z: at.2,
                direction: 1,
                stack: Some(stack),
                facing_x: 0.5,
                facing_y: 1.0,
                facing_z: 0.5,
            },
        )
    };
    let (give, click) = place(390, 0, ground);
    steve.play(give).await;
    steve.play(click).await;
    let placed = block_change_at(&mut steve, pot).await;
    assert_eq!(placed.block_id, 140);
    // A red tulip (red_flower 4) clicked into the pot: the pot's metadata
    // becomes 4 and its tile entity goes out as S35 action 5.
    let (give, click) = place(38, 4, pot);
    steve.play(give).await;
    steve.play(click).await;
    assert_eq!(pot_update_at(&mut steve, pot).await, (5, 38, 4));
    drop(steve);
    server.stop().await;

    // After a restart the pot keeps its plant, and a player gets it with
    // the chunk.
    let server = start_server_in(dir.clone()).await;
    let mut alex = Client::login(addr_of(&server), "Alex").await;
    assert_eq!(pot_update_at(&mut alex, pot).await, (5, 38, 4));
    drop(alex);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// The block ids and metadata `c` is told for every position of `wanted`,
/// from S23 or S22, the latest change of each once all are seen.
async fn block_states_at(
    c: &mut Client,
    wanted: &[(i32, i32, i32)],
    done: impl Fn(&[(i32, u8)]) -> bool,
) -> Vec<(i32, u8)> {
    let mut seen: Vec<Option<(i32, u8)>> = vec![None; wanted.len()];
    loop {
        let changes = next_matching(c, |p| {
            let found: Vec<(usize, (i32, u8))> = match p {
                PlayClientbound::BlockChange(b) => wanted
                    .iter()
                    .position(|&w| w == (b.x, i32::from(b.y), b.z))
                    .map(|i| (i, (b.block_id, b.metadata)))
                    .into_iter()
                    .collect(),
                PlayClientbound::MultiBlockChange(m) => m
                    .records
                    .iter()
                    .filter_map(|&(pos, state)| {
                        let at = (
                            m.chunk_x * 16 + i32::from(pos >> 12),
                            i32::from(pos & 255),
                            m.chunk_z * 16 + i32::from((pos >> 8) & 15),
                        );
                        let i = wanted.iter().position(|&w| w == at)?;
                        Some((i, (i32::from(state >> 4), (state & 15) as u8)))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            (!found.is_empty()).then_some(found)
        })
        .await;
        for (i, state) in changes {
            seen[i] = Some(state);
        }
        if seen.iter().all(Option::is_some) {
            let states: Vec<(i32, u8)> = seen.iter().map(|s| s.unwrap()).collect();
            if done(&states) {
                return states;
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bed_is_placed_and_broken_by_its_head() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-bed-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let mut alex = Client::login(addr, "Alex").await;
    let _ = spawn_of(&mut alex).await;
    // walk_east faced Steve east (yaw 90): facing 1, the head one block west.
    let ground = (feet.0.floor() as i32 + 3, 3, feet.2.floor() as i32);
    let foot = (ground.0, 4, ground.2);
    let head = (ground.0 - 1, 4, ground.2);
    wait_for_chunk(&mut alex, (foot.0 >> 4, foot.2 >> 4)).await;
    let bed = ItemStackWire {
        item_id: 355,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(bed.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(bed),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    // Alex sees the foot (metadata 1) and the head (1 | 8).
    let placed = block_states_at(&mut alex, &[foot, head], |s| {
        s.iter().all(|&(id, _)| id == 26)
    })
    .await;
    assert_eq!(placed, vec![(26, 1), (26, 9)]);
    // Steve breaks the head in creative: the foot goes with it.
    steve
        .play(serverbound::PlayerDigging {
            status: 0,
            x: head.0,
            y: head.1 as u8,
            z: head.2,
            face: 1,
        })
        .await;
    let gone = block_states_at(&mut alex, &[foot, head], |s| {
        s.iter().all(|&(id, _)| id == 0)
    })
    .await;
    assert_eq!(gone, vec![(0, 0), (0, 0)]);
    drop(alex);
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hungry_player_eats_cake() {
    use mc_core::nbt::NbtCompound;
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-cake-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    // Alex comes back hungry, in survival.
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let id = mc_core::util::offline_player_uuid("Alex");
    let mut saved = NbtCompound::new();
    saved.set_int("playerGameType", 0);
    saved.set_int("foodLevel", 10);
    saved.set_float("foodSaturationLevel", 0.0);
    let mut f = std::fs::File::create(players.join(format!("{}.dat", id.hyphenated()))).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    walk_east(&mut alex, &alex_spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let cake = (ground.0, 4, ground.2);
    let item = ItemStackWire {
        item_id: 354,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(item.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(item),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    assert_eq!(block_change_at(&mut steve, cake).await.block_id, 92);

    // Alex steps next to it (a click must be within 8 blocks of the
    // player; spawns are spread out).
    alex.play(serverbound::PlayerPosition {
        x: f64::from(cake.0) + 2.5,
        y: 4.0,
        stance: 5.62,
        z: f64::from(cake.2) + 0.5,
        on_ground: true,
    })
    .await;
    alex.play(serverbound::PlayerBlockPlacement {
        x: cake.0,
        y: cake.1 as u8,
        z: cake.2,
        direction: 1,
        stack: None,
        facing_x: 0.5,
        facing_y: 0.5,
        facing_z: 0.5,
    })
    .await;
    // The next movement packet's onUpdateEntity sends the new food.
    alex.play(serverbound::Player { on_ground: true }).await;
    // One slice: food 10 -> 12, and Steve sees the cake's first bite.
    let food = next_matching(&mut alex, |p| match p {
        PlayClientbound::UpdateHealth(h) if h.food > 10 => Some(h.food),
        _ => None,
    })
    .await;
    assert_eq!(food, 12);
    let bitten = next_matching(&mut steve, |p| match p {
        PlayClientbound::BlockChange(b)
            if (b.x, i32::from(b.y), b.z) == cake && b.metadata == 1 =>
        {
            Some(b.block_id)
        }
        PlayClientbound::MultiBlockChange(m) => m.records.iter().find_map(|&(pos, state)| {
            let (x, z, y) = (
                i32::from(pos >> 12),
                i32::from((pos >> 8) & 15),
                i32::from(pos & 255),
            );
            ((m.chunk_x * 16 + x, y, m.chunk_z * 16 + z) == cake && state & 15 == 1)
                .then_some(i32::from(state >> 4))
        }),
        _ => None,
    })
    .await;
    assert_eq!(bitten, 92);
    drop((steve, alex));
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// The next `S28` 1005 (a record starting, or stopping with 0) at a
/// jukebox with the given data.
async fn record_effect(c: &mut Client, at: (i32, i32, i32), data: i32) -> i32 {
    next_matching(c, |p| match p {
        PlayClientbound::Effect(e)
            if e.effect_id == 1005 && (e.x, i32::from(e.y), e.z) == at && e.data == data =>
        {
            Some(e.data)
        }
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_plays_in_a_jukebox_and_pops_out() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-jukebox-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    walk_east(&mut alex, &alex_spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let jukebox = (ground.0, 4, ground.2);
    wait_for_chunk(&mut alex, (jukebox.0 >> 4, jukebox.2 >> 4)).await;
    let click =
        |at: (i32, i32, i32), stack: Option<ItemStackWire>| serverbound::PlayerBlockPlacement {
            x: at.0,
            y: at.1 as u8,
            z: at.2,
            direction: 1,
            stack,
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        };
    let wire = |item_id: i16| ItemStackWire {
        item_id,
        count: 1,
        damage: 0,
        tag: None,
    };
    // A jukebox, then record "cat" (2257) clicked into it: everyone near
    // hears it (S28 1005 with the record id).
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(wire(84)),
        })
        .await;
    steve.play(click(ground, Some(wire(84)))).await;
    assert_eq!(block_change_at(&mut steve, jukebox).await.block_id, 84);
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(wire(2257)),
        })
        .await;
    steve.play(click(jukebox, Some(wire(2257)))).await;
    assert_eq!(record_effect(&mut alex, jukebox, 2257).await, 2257);
    // An empty hand takes it out again: the music stops (1005 with 0).
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: None,
        })
        .await;
    steve.play(click(jukebox, None)).await;
    assert_eq!(record_effect(&mut alex, jukebox, 0).await, 0);
    drop((steve, alex));
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// The lines of the next `S33` of a sign at a position with a non-empty
/// first line.
async fn sign_update_at(c: &mut Client, at: (i32, i32, i32)) -> [String; 4] {
    next_matching(c, |p| match p {
        PlayClientbound::UpdateSign(s)
            if (s.x, i32::from(s.y), s.z) == at && !s.lines[0].is_empty() =>
        {
            Some(s.lines.clone())
        }
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_is_placed_written_seen_and_kept_across_restart() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-sign-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let mut alex = Client::login(addr_of(&server), "Alex").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let sign = (ground.0, 4, ground.2);
    let stack = ItemStackWire {
        item_id: 323,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(stack.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(stack),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    // The placing player gets the sign editor (S36).
    let opened = next_matching(&mut steve, |p| match p {
        PlayClientbound::SignEditorOpen(o) => Some((o.x, o.y, o.z)),
        _ => None,
    })
    .await;
    assert_eq!(opened, sign);
    // Its text goes to everyone as S33; a line with a section sign is
    // refused ("!?").
    let lines = [
        "Hello",
        "\u{a7}cRed",
        "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}",
        "",
    ];
    steve
        .play(serverbound::UpdateSign {
            x: sign.0,
            y: sign.1 as i16,
            z: sign.2,
            lines: lines.map(str::to_owned),
        })
        .await;
    let want = [
        "Hello",
        "!?",
        "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}",
        "",
    ]
    .map(str::to_owned);
    assert_eq!(sign_update_at(&mut alex, sign).await, want);
    // Another player cannot change it (the server only logs a warning);
    // the next text seen is the placer's again.
    alex.play(serverbound::UpdateSign {
        x: sign.0,
        y: sign.1 as i16,
        z: sign.2,
        lines: ["Griefed", "", "", ""].map(str::to_owned),
    })
    .await;
    steve
        .play(serverbound::UpdateSign {
            x: sign.0,
            y: sign.1 as i16,
            z: sign.2,
            lines: ["Again", "", "", ""].map(str::to_owned),
        })
        .await;
    assert_eq!(sign_update_at(&mut alex, sign).await[0], "Again");
    drop(steve);
    drop(alex);
    server.stop().await;

    // After a restart the text stays, and a player gets it with the chunk.
    let server = start_server_in(dir.clone()).await;
    let mut bob = Client::login(addr_of(&server), "Bob").await;
    assert_eq!(sign_update_at(&mut bob, sign).await[0], "Again");
    drop(bob);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Places a dispenser-like block (`item_id`) on `ground` facing east (the
/// player looks west: yaw 90), and right-clicks it open: the `S2D` and the
/// window's slots.
async fn place_and_open_dispenser(
    steve: &mut Client,
    item_id: i16,
    ground: (i32, i32, i32),
) -> (
    mc_protocol::packets::play::clientbound::OpenWindow,
    Vec<Option<mc_protocol::types::ItemStackWire>>,
) {
    use mc_protocol::types::ItemStackWire;
    let block = ItemStackWire {
        item_id,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::PlayerLook {
            yaw: 90.0,
            pitch: 0.0,
            on_ground: true,
        })
        .await;
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(block.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(block),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let at = (ground.0, ground.1 + 1, ground.2);
    let placed = block_change_at(steve, at).await;
    assert_eq!(
        (placed.block_id, placed.metadata),
        (i32::from(item_id), 5),
        "facing east"
    );
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: None,
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: at.0,
            y: at.1 as u8,
            z: at.2,
            direction: 1,
            stack: None,
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let open = next_matching(steve, |p| match p {
        PlayClientbound::OpenWindow(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    let slots = next_matching(steve, |p| match p {
        PlayClientbound::WindowItems(w) if w.window_id == open.window_id => Some(w.stacks.clone()),
        _ => None,
    })
    .await;
    (open, slots)
}

/// Shift-clicks the open window's `slot` (holding `stack`) and waits for
/// the server to accept it.
async fn shift_click(
    c: &mut Client,
    window_id: u8,
    slot: i16,
    action_number: i16,
    stack: mc_protocol::types::ItemStackWire,
) {
    c.play(serverbound::ClickWindow {
        window_id: window_id as i8,
        slot,
        button: 0,
        action_number,
        mode: 1,
        clicked_item: Some(stack),
    })
    .await;
    let ack = next_matching(c, |p| match p {
        PlayClientbound::ConfirmTransaction(t)
            if t.window_id == window_id && t.action_number == action_number =>
        {
            Some(t.accepted)
        }
        _ => None,
    })
    .await;
    assert!(ack, "the click is accepted");
}

/// Places a lever on `ground` and flips it on.
async fn place_and_flip_lever(c: &mut Client, ground: (i32, i32, i32)) {
    use mc_protocol::types::ItemStackWire;
    let lever = ItemStackWire {
        item_id: 69,
        count: 1,
        damage: 0,
        tag: None,
    };
    c.play(serverbound::CreativeInventoryAction {
        slot: 36,
        stack: Some(lever.clone()),
    })
    .await;
    c.play(serverbound::PlayerBlockPlacement {
        x: ground.0,
        y: ground.1 as u8,
        z: ground.2,
        direction: 1,
        stack: Some(lever.clone()),
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    })
    .await;
    let at = (ground.0, ground.1 + 1, ground.2);
    assert_eq!(block_change_at(c, at).await.block_id, 69);
    c.play(serverbound::PlayerBlockPlacement {
        x: at.0,
        y: at.1 as u8,
        z: at.2,
        direction: 1,
        stack: Some(lever),
        facing_x: 0.5,
        facing_y: 0.5,
        facing_z: 0.5,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dispenser_is_filled_and_fired_by_a_lever() {
    use mc_core::data_watcher::WatchedValue;
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-dispenser-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    walk_east(&mut alex, &alex_spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let dispenser = (ground.0, 4, ground.2);
    wait_for_chunk(&mut alex, (dispenser.0 >> 4, dispenser.2 >> 4)).await;
    let cobble = ItemStackWire {
        item_id: 4,
        count: 10,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 37,
            stack: Some(cobble.clone()),
        })
        .await;
    // Right-clicked open: S2D type 3, the dispenser's name, 9 slots.
    let (open, slots) = place_and_open_dispenser(&mut steve, 23, ground).await;
    assert_eq!(open.inventory_type, 3);
    assert_eq!(open.window_title, "container.dispenser");
    assert_eq!(open.slot_count, 9);
    assert!(!open.use_provided_title);
    assert_eq!(slots.len(), 45);
    assert_eq!(slots[37], Some(cobble.clone()), "hotbar 1");
    // The cobblestone shift-clicked in (first dispenser slot), then closed.
    shift_click(&mut steve, open.window_id, 37, 1, cobble.clone()).await;
    steve
        .play(serverbound::CloseWindow {
            window_id: open.window_id as i8,
        })
        .await;
    // A lever beside it, flipped on: one cobblestone flies out east, and
    // the other player sees it with the click (1000) and the smoke to the
    // east (2000, data 5).
    place_and_flip_lever(&mut steve, (ground.0, 3, ground.2 + 1)).await;
    let mut seen = (None, false, false);
    while seen.0.is_none() || !seen.1 || !seen.2 {
        let p = alex.recv_play().await;
        match p {
            PlayClientbound::KeepAlive(k) => alex.play(serverbound::KeepAlive { key: k.key }).await,
            PlayClientbound::SpawnObject(o) if o.kind == 2 => seen.0 = Some(o.entity_id),
            PlayClientbound::Effect(e) if (e.x, i32::from(e.y), e.z) == dispenser => {
                match (e.effect_id, e.data) {
                    (1000, 0) => seen.1 = true,
                    (2000, 5) => seen.2 = true,
                    other => panic!("unexpected effect {other:?}"),
                }
            }
            _ => {}
        }
    }
    let item_id = seen.0.unwrap();
    let item = next_matching(&mut alex, |p| match p {
        PlayClientbound::EntityMetadata(m) if m.entity_id == item_id => {
            match m
                .metadata
                .iter()
                .find(|e| e.id == 10)
                .map(|e| e.value.clone())
            {
                Some(WatchedValue::Item(Some(w))) => Some((w.id, w.count)),
                other => panic!("item metadata {other:?}"),
            }
        }
        _ => None,
    })
    .await;
    assert_eq!(item, (4, 1), "one cobblestone");
    drop((steve, alex));
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropper_feeds_a_chest() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-dropper-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let chest = (ground.0 + 1, 4, ground.2);
    let cobble = ItemStackWire {
        item_id: 4,
        count: 10,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 37,
            stack: Some(cobble.clone()),
        })
        .await;
    let (open, _) = place_and_open_dispenser(&mut steve, 158, ground).await;
    assert_eq!(open.inventory_type, 10);
    assert_eq!(open.window_title, "container.dropper");
    shift_click(&mut steve, open.window_id, 37, 1, cobble.clone()).await;
    steve
        .play(serverbound::CloseWindow {
            window_id: open.window_id as i8,
        })
        .await;
    // A chest in front of it.
    let chest_stack = ItemStackWire {
        item_id: 54,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(chest_stack.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: chest.0,
            y: 3,
            z: chest.2,
            direction: 1,
            stack: Some(chest_stack),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    assert_eq!(block_change_at(&mut steve, chest).await.block_id, 54);
    // The lever: one cobblestone goes into the chest (no item flies out).
    place_and_flip_lever(&mut steve, (ground.0, 3, ground.2 + 1)).await;
    let mut in_chest = None;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        steve
            .play(serverbound::PlayerBlockPlacement {
                x: chest.0,
                y: chest.1 as u8,
                z: chest.2,
                direction: 1,
                stack: None,
                facing_x: 0.5,
                facing_y: 1.0,
                facing_z: 0.5,
            })
            .await;
        let window = next_matching(&mut steve, |p| match p {
            PlayClientbound::OpenWindow(w) if w.inventory_type == 0 => Some(w.window_id),
            _ => None,
        })
        .await;
        let slots = next_matching(&mut steve, |p| match p {
            PlayClientbound::WindowItems(w) if w.window_id == window => Some(w.stacks.clone()),
            _ => None,
        })
        .await;
        steve
            .play(serverbound::CloseWindow {
                window_id: window as i8,
            })
            .await;
        if slots[0].is_some() {
            in_chest = slots[0].clone();
            break;
        }
    }
    let got = in_chest.expect("the dropper fed the chest");
    assert_eq!((got.item_id, got.count), (4, 1));
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_survival_player_fills_a_cauldron_and_takes_a_water_bottle() {
    use mc_core::nbt::{NbtCompound, NbtList, Tag};
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-cauldron-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    // Steve is a survival player with a water bucket (slot 0) and two
    // glass bottles (slot 1).
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let id = mc_core::util::offline_player_uuid("Steve");
    let mut inventory = NbtList::default();
    for (slot, item, count) in [(0, 326, 1), (1, 374, 2)] {
        let mut s = NbtCompound::new();
        s.set_byte("Slot", slot);
        s.set_short("id", item);
        s.set_byte("Count", count);
        s.set_short("Damage", 0);
        inventory.push(Tag::Compound(s));
    }
    let mut saved = NbtCompound::new();
    saved.set_list("Inventory", inventory);
    saved.set_int("playerGameType", 0);
    let path = players.join(format!("{}.dat", id.hyphenated()));
    let mut f = std::fs::File::create(&path).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    // Alex (creative) puts a cauldron down two blocks east of the spawn.
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    let alex_feet = walk_east(&mut alex, &alex_spawn, 0).await;
    let ground = (alex_feet.0.floor() as i32 + 2, 3, alex_feet.2.floor() as i32);
    let cauldron = (ground.0, 4, ground.2);
    let item = ItemStackWire {
        item_id: 380,
        count: 1,
        damage: 0,
        tag: None,
    };
    alex.play(serverbound::CreativeInventoryAction {
        slot: 36,
        stack: Some(item.clone()),
    })
    .await;
    alex.play(serverbound::PlayerBlockPlacement {
        x: ground.0,
        y: ground.1 as u8,
        z: ground.2,
        direction: 1,
        stack: Some(item),
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    })
    .await;
    assert_eq!(block_change_at(&mut alex, cauldron).await.block_id, 118);

    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    walk_east(&mut steve, &spawn, 0).await;
    // Spawns are spread out: Steve steps next to the cauldron.
    steve
        .play(serverbound::PlayerPosition {
            x: f64::from(cauldron.0) - 1.5,
            y: 4.0,
            stance: 5.62,
            z: f64::from(cauldron.2) + 0.5,
            on_ground: true,
        })
        .await;
    let click = |stack: ItemStackWire| serverbound::PlayerBlockPlacement {
        x: cauldron.0,
        y: cauldron.1 as u8,
        z: cauldron.2,
        direction: 1,
        stack: Some(stack),
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    };
    let wire = |item_id: i16, count: i8| ItemStackWire {
        item_id,
        count,
        damage: 0,
        tag: None,
    };
    let window_slot = |w: &mc_protocol::packets::play::clientbound::WindowItems, slot: usize| {
        w.stacks[slot].as_ref().map(|s| (s.item_id, s.count, s.damage))
    };
    // The cauldron's new metadata (S23 or S22) and the first window 0
    // contents that `ready` accepts, in whichever order they come.
    async fn level_and_window(
        c: &mut Client,
        pos: (i32, i32, i32),
        level: u8,
        ready: impl Fn(&mc_protocol::packets::play::clientbound::WindowItems) -> bool,
    ) -> mc_protocol::packets::play::clientbound::WindowItems {
        let mut seen_level = false;
        let mut window = None;
        tokio::time::timeout(Duration::from_secs(30), async {
            while !seen_level || window.is_none() {
                match c.recv_play().await {
                    PlayClientbound::BlockChange(b)
                        if (b.x, i32::from(b.y), b.z) == pos && b.metadata == level =>
                    {
                        seen_level = true;
                    }
                    PlayClientbound::MultiBlockChange(m)
                        if (m.chunk_x, m.chunk_z) == (pos.0 >> 4, pos.2 >> 4) =>
                    {
                        let key = ((pos.0 & 15) << 12 | (pos.2 & 15) << 8 | pos.1) as u16;
                        if m.records.iter().any(|&(p, st)| p == key && st & 15 == u16::from(level)) {
                            seen_level = true;
                        }
                    }
                    PlayClientbound::WindowItems(w) if w.window_id == 0 && ready(&w) => {
                        window = Some(w);
                    }
                    PlayClientbound::KeepAlive(k) => {
                        c.play(serverbound::KeepAlive { key: k.key }).await;
                    }
                    _ => {}
                }
            }
        })
        .await
        .expect("timed out waiting for the cauldron and the inventory");
        window.unwrap()
    }

    // The water bucket fills the cauldron (metadata 3) and becomes an
    // empty bucket (window slot 36 = hotbar 0).
    steve.play(click(wire(326, 1))).await;
    let items = level_and_window(&mut steve, cauldron, 3, |w| {
        window_slot(w, 36) == Some((325, 1, 0))
    })
    .await;
    assert_eq!(window_slot(&items, 37), Some((374, 2, 0)));

    // A glass bottle (hotbar 1) takes one level as a water bottle (potion
    // 373, damage 0) into the first empty slot (hotbar 2 = window 38).
    steve.play(serverbound::HeldItemChange { slot: 1 }).await;
    steve.play(click(wire(374, 2))).await;
    let items = level_and_window(&mut steve, cauldron, 2, |w| window_slot(w, 38).is_some()).await;
    assert_eq!(window_slot(&items, 38), Some((373, 1, 0)));
    assert_eq!(window_slot(&items, 37), Some((374, 1, 0)));
    assert_eq!(window_slot(&items, 36), Some((325, 1, 0)));
    // Alex sees the level go down too.
    loop {
        if block_change_at(&mut alex, cauldron).await.metadata == 2 {
            break;
        }
    }
    drop((steve, alex));
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dragon_egg_teleports_when_right_clicked() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-egg-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    walk_east(&mut alex, &alex_spawn, 0).await;
    let (x, z) = (feet.0.floor() as i32 + 2, feet.2.floor() as i32);
    wait_for_chunk(&mut alex, (x >> 4, z >> 4)).await;
    let stack = |id: i16| ItemStackWire {
        item_id: id,
        count: 64,
        damage: 0,
        tag: None,
    };
    let click = |y: i32, id: i16| serverbound::PlayerBlockPlacement {
        x,
        y: y as u8,
        z,
        direction: 1,
        stack: Some(stack(id)),
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    };
    // A stone pillar (y 4..=9) with the egg on top at y 10: every spot the
    // egg can teleport to (within 7 blocks up or down) is in the world.
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(stack(1)),
        })
        .await;
    for y in 3..9 {
        steve.play(click(y, 1)).await;
    }
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(stack(122)),
        })
        .await;
    steve.play(click(9, 122)).await;
    let egg = (x, 10, z);
    assert_eq!(block_change_at(&mut alex, egg).await.block_id, 122);

    // Right-clicking the egg (onBlockActivated consumes the click, so
    // nothing is placed): Alex sees it leave its spot and appear at another.
    steve.play(click(10, 122)).await;
    let (mut gone, mut moved_to) = (false, None);
    while !gone || moved_to.is_none() {
        let changes = next_matching(&mut alex, |p| match p {
            PlayClientbound::BlockChange(b) => {
                Some(vec![((b.x, i32::from(b.y), b.z), b.block_id)])
            }
            PlayClientbound::MultiBlockChange(m) => Some(
                m.records
                    .iter()
                    .map(|&(pos, state)| {
                        let at = (
                            m.chunk_x * 16 + i32::from(pos >> 12),
                            i32::from(pos & 255),
                            m.chunk_z * 16 + i32::from((pos >> 8) & 15),
                        );
                        (at, i32::from(state >> 4))
                    })
                    .collect(),
            ),
            _ => None,
        })
        .await;
        for (at, id) in changes {
            if at == egg && id == 0 {
                gone = true;
            } else if at != egg && id == 122 && moved_to.is_none() {
                moved_to = Some(at);
            }
        }
    }
    let to = moved_to.unwrap();
    assert!(
        (to.0 - x).abs() <= 15 && (to.1 - 10).abs() <= 7 && (to.2 - z).abs() <= 15,
        "teleported to {to:?}"
    );
    drop(alex);
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Right-clicks the block at a position with an empty hand and returns the
/// `S2D` and `S30` that answer it.
async fn open_window_at(
    c: &mut Client,
    (x, y, z): (i32, i32, i32),
) -> (
    mc_protocol::packets::play::clientbound::OpenWindow,
    Vec<Option<mc_protocol::types::ItemStackWire>>,
) {
    c.play(serverbound::PlayerBlockPlacement {
        x,
        y: y as u8,
        z,
        direction: 1,
        stack: None,
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    })
    .await;
    let open = next_matching(c, |p| match p {
        PlayClientbound::OpenWindow(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    let items = next_matching(c, |p| match p {
        PlayClientbound::WindowItems(w) if w.window_id == open.window_id => {
            Some(w.stacks.clone())
        }
        _ => None,
    })
    .await;
    (open, items)
}

#[tokio::test(flavor = "multi_thread")]
async fn ender_chests_share_the_players_items_and_keep_them_across_relog() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-ender-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let mut alex = Client::login(addr, "Alex").await;
    let spawn = spawn_of(&mut steve).await;
    let _ = spawn_of(&mut alex).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let (gx, gz) = (feet.0.floor() as i32 + 2, feet.2.floor() as i32);
    let (a, b) = ((gx, 4, gz), (gx, 4, gz + 2));

    let ender_stack = ItemStackWire {
        item_id: 130,
        count: 1,
        damage: 0,
        tag: None,
    };
    let diamonds = ItemStackWire {
        item_id: 264,
        count: 64,
        damage: 0,
        tag: None,
    };
    for (slot, stack) in [(36, &ender_stack), (37, &diamonds)] {
        steve
            .play(serverbound::CreativeInventoryAction {
                slot,
                stack: Some(stack.clone()),
            })
            .await;
    }
    for (x, y, z) in [a, b] {
        steve
            .play(serverbound::PlayerBlockPlacement {
                x,
                y: (y - 1) as u8,
                z,
                direction: 1,
                stack: Some(ender_stack.clone()),
                facing_x: 0.5,
                facing_y: 1.0,
                facing_z: 0.5,
            })
            .await;
        assert_eq!(block_change_at(&mut steve, (x, y, z)).await.block_id, 130);
    }

    // The first chest: S2D type 0, "container.enderchest", 27 slots, not custom.
    let (open, items) = open_window_at(&mut steve, a).await;
    assert_eq!(open.window_id, 1);
    assert_eq!(open.inventory_type, 0);
    assert_eq!(open.window_title, "container.enderchest");
    assert_eq!(open.slot_count, 27);
    assert!(!open.use_provided_title);
    assert_eq!(items.len(), 63);
    assert!(items[..27].iter().all(Option::is_none));
    assert_eq!(items[55], Some(diamonds.clone()));
    // Alex sees the lid open (S24 id 1 with one player).
    let lid = |pos: (i32, i32, i32), param: u8| {
        move |p: &PlayClientbound| match p {
            PlayClientbound::BlockAction(e)
                if (e.x, i32::from(e.y), e.z) == pos
                    && e.block_id == 130
                    && e.event_id == 1
                    && e.param == param =>
            {
                Some(())
            }
            _ => None,
        }
    };
    next_matching(&mut alex, lid(a, 1)).await;

    // Shift-click the diamonds (hotbar 1, window slot 55) into the chest.
    steve
        .play(serverbound::ClickWindow {
            window_id: 1,
            slot: 55,
            button: 0,
            action_number: 1,
            mode: 1,
            clicked_item: Some(diamonds.clone()),
        })
        .await;
    let ack = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(t) if t.window_id == 1 && t.action_number == 1 => {
            Some(t.accepted)
        }
        _ => None,
    })
    .await;
    assert!(ack);
    steve.play(serverbound::CloseWindow { window_id: 1 }).await;
    next_matching(&mut alex, lid(a, 0)).await;

    // The other chest shows the same items.
    let (open, items) = open_window_at(&mut steve, b).await;
    assert_eq!((open.window_id, open.slot_count), (2, 27));
    assert_eq!(items[0], Some(diamonds.clone()));
    assert_eq!(items[55], None);
    next_matching(&mut alex, lid(b, 1)).await;
    steve.play(serverbound::CloseWindow { window_id: 2 }).await;
    next_matching(&mut alex, lid(b, 0)).await;

    // EnderItems is saved: after a relog the chest still holds them.
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(steve);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let _ = walk_east(&mut steve, &spawn, 0).await;
    let (_, items) = open_window_at(&mut steve, a).await;
    assert_eq!(items[0], Some(diamonds));

    drop((steve, alex));
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lever_is_placed_and_flipped() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-lever-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let lever = (ground.0, 4, ground.2);
    let item = ItemStackWire {
        item_id: 69,
        count: 64,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(item.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(item.clone()),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let placed = block_change_at(&mut steve, lever).await;
    assert_eq!(placed.block_id, 69);
    assert!(matches!(placed.metadata, 5 | 6), "a lever on the floor");
    // Right-clicking it switches it on with a click.
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: lever.0,
            y: lever.1 as u8,
            z: lever.2,
            direction: 1,
            stack: Some(item),
            facing_x: 0.5,
            facing_y: 0.5,
            facing_z: 0.5,
        })
        .await;
    let click = next_matching(&mut steve, |p| match p {
        PlayClientbound::SoundEffect(s) if s.name == "random.click" => Some(s.pitch),
        _ => None,
    })
    .await;
    assert_eq!(
        click,
        (0.6_f32 * 63.0) as u8,
        "the higher click switching on"
    );
    let on = block_change_at(&mut steve, lever).await;
    assert_eq!((on.block_id, on.metadata), (69, placed.metadata | 8));
    // Redstone dust laid next to the lever on carries its power (15).
    let dust = ItemStackWire {
        item_id: 331,
        count: 64,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(dust.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2 + 1,
            direction: 1,
            stack: Some(dust),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let wire = (ground.0, 4, ground.2 + 1);
    let laid = next_matching(&mut steve, |p| match p {
        PlayClientbound::BlockChange(c)
            if (c.x, i32::from(c.y), c.z) == wire && c.metadata == 15 =>
        {
            Some(c.block_id)
        }
        _ => None,
    })
    .await;
    assert_eq!(laid, 55, "powered dust beside the lever");
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_presses_a_plate() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-plate-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let plate = (ground.0, 4, ground.2);
    let item = ItemStackWire {
        item_id: 72,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(item.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(item),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let placed = block_change_at(&mut steve, plate).await;
    assert_eq!((placed.block_id, placed.metadata), (72, 0));
    // Stepping onto it presses it with a click.
    steve
        .play(serverbound::PlayerPosition {
            x: f64::from(plate.0) + 0.5,
            y: feet.1,
            stance: feet.1 + 1.62,
            z: f64::from(plate.2) + 0.5,
            on_ground: true,
        })
        .await;
    let pressed = next_matching(&mut steve, |p| match p {
        PlayClientbound::BlockChange(c)
            if (c.x, i32::from(c.y), c.z) == plate && c.metadata == 1 =>
        {
            Some(c.block_id)
        }
        _ => None,
    })
    .await;
    assert_eq!(pressed, 72, "the plate pressed");
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_survival_player_digs_grass_by_hand() {
    use mc_core::data_watcher::WatchedValue;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-dig-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_with(dir.clone(), &[("gamemode", "0")]).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    walk_east(&mut alex, &alex_spawn, 0).await;
    let steve_id = next_matching(&mut alex, |p| match p {
        PlayClientbound::SpawnPlayer(s) if s.name == "Steve" => Some(s.entity_id),
        _ => None,
    })
    .await;
    let grass = (feet.0.floor() as i32 + 1, 3, feet.2.floor() as i32);
    let dig = |status| serverbound::PlayerDigging {
        status,
        x: grass.0,
        y: grass.1 as u8,
        z: grass.2,
        face: 1,
    };
    // Started and finished at once: 0.6 hardness by hand takes 18 ticks,
    // so the server breaks it when it is due.
    steve.play(dig(0)).await;
    steve.play(dig(2)).await;
    let cracks = next_matching(&mut alex, |p| match p {
        PlayClientbound::BlockBreakAnim(b) if (b.x, b.y, b.z) == grass => Some(*b),
        _ => None,
    })
    .await;
    assert_eq!(cracks.entity_id, steve_id, "Steve's cracks");
    // The finish packet came early: vanilla re-sends the grass, then the
    // change once it is broken.
    let resent = block_change_at(&mut steve, grass).await;
    assert_eq!(resent.block_id, 2, "re-sent while it is still there");
    let broken = block_change_at(&mut steve, grass).await;
    assert_eq!(broken.block_id, 0, "the grass is gone");
    // It drops a dirt block (Alex sees it; Steve got it before the change).
    let item_id = next_matching(&mut alex, |p| match p {
        PlayClientbound::SpawnObject(o) if o.kind == 2 => Some(o.entity_id),
        _ => None,
    })
    .await;
    next_matching(&mut alex, |p| match p {
        PlayClientbound::EntityMetadata(m) if m.entity_id == item_id => {
            match m
                .metadata
                .iter()
                .find(|e| e.id == 10)
                .map(|e| e.value.clone())
            {
                Some(WatchedValue::Item(Some(w))) => {
                    assert_eq!((w.id, w.count), (3, 1), "a dirt block");
                    Some(())
                }
                other => panic!("item metadata {other:?}"),
            }
        }
        _ => None,
    })
    .await;
    drop(steve);
    drop(alex);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn mining_diamond_ore_gives_experience() {
    use mc_core::nbt::{NbtCompound, NbtList, Tag};
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-xp-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    // Steve is a survival player with a diamond pickaxe.
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let id = mc_core::util::offline_player_uuid("Steve");
    let mut pick = NbtCompound::new();
    pick.set_byte("Slot", 0);
    pick.set_short("id", 278);
    pick.set_byte("Count", 1);
    pick.set_short("Damage", 0);
    let mut inventory = NbtList::default();
    inventory.push(Tag::Compound(pick));
    let mut saved = NbtCompound::new();
    saved.set_list("Inventory", inventory);
    saved.set_int("playerGameType", 0);
    let path = players.join(format!("{}.dat", id.hyphenated()));
    let mut f = std::fs::File::create(&path).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    // Alex (creative) puts diamond ore down two blocks east of the spawn.
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    let alex_feet = walk_east(&mut alex, &alex_spawn, 0).await;
    let ground = (
        alex_feet.0.floor() as i32 + 2,
        3,
        alex_feet.2.floor() as i32,
    );
    let ore = (ground.0, 4, ground.2);
    let item = ItemStackWire {
        item_id: 56,
        count: 1,
        damage: 0,
        tag: None,
    };
    alex.play(serverbound::CreativeInventoryAction {
        slot: 36,
        stack: Some(item.clone()),
    })
    .await;
    alex.play(serverbound::PlayerBlockPlacement {
        x: ground.0,
        y: ground.1 as u8,
        z: ground.2,
        direction: 1,
        stack: Some(item),
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    })
    .await;
    assert_eq!(block_change_at(&mut alex, ore).await.block_id, 56);

    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    walk_east(&mut steve, &spawn, 0).await;
    // Spawns are spread out: Steve steps next to the ore.
    let feet = (f64::from(ore.0) - 1.5, 4.0, f64::from(ore.2) + 0.5);
    steve
        .play(serverbound::PlayerPosition {
            x: feet.0,
            y: feet.1,
            stance: feet.1 + 1.62,
            z: feet.2,
            on_ground: true,
        })
        .await;
    let dig = |status| serverbound::PlayerDigging {
        status,
        x: ore.0,
        y: ore.1 as u8,
        z: ore.2,
        face: 1,
    };
    steve.play(dig(0)).await;
    steve.play(dig(2)).await;
    let orb = next_matching(&mut steve, |p| match p {
        PlayClientbound::SpawnExperienceOrb(o) => Some(*o),
        _ => None,
    })
    .await;
    // 3 to 7 experience, split into orbs (getXPSplit: 4 is 3 + 1, 6 is
    // 3 + 3, 7 is one orb of 7).
    assert!(
        matches!(orb.count, 1 | 3 | 7),
        "an orb of a split size: {orb:?}"
    );
    // The orb flies to Steve, who picks it up as he moves.
    let mut picked = None;
    for _ in 0..100 {
        steve
            .play(serverbound::PlayerPosition {
                x: feet.0,
                y: feet.1,
                stance: feet.1 + 1.62,
                z: feet.2,
                on_ground: true,
            })
            .await;
        if let Ok(Some(xp)) = tokio::time::timeout(Duration::from_millis(50), async {
            loop {
                match steve.recv_play().await {
                    PlayClientbound::SetExperience(x) if x.total >= 3 => return Some(x),
                    PlayClientbound::KeepAlive(k) => {
                        steve.play(serverbound::KeepAlive { key: k.key }).await;
                    }
                    _ => {}
                }
            }
        })
        .await
        {
            picked = Some(xp);
            break;
        }
    }
    let xp = picked.expect("the orbs were picked up");
    assert!(
        (3..=7).contains(&xp.total),
        "diamond ore gives 3 to 7: {xp:?}"
    );
    drop(steve);
    drop(alex);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lever_lights_a_lamp_and_plays_a_note_block() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-lamp-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let (gx, gz) = (feet.0.floor() as i32 + 2, feet.2.floor() as i32);
    let place = |item_id: i16, at: (i32, i32, i32)| serverbound::PlayerBlockPlacement {
        x: at.0,
        y: at.1 as u8,
        z: at.2,
        direction: 1,
        stack: Some(ItemStackWire {
            item_id,
            count: 1,
            damage: 0,
            tag: None,
        }),
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    };
    // A lamp and a note block on the grass, each with a lever beside it.
    for (item, at) in [
        (123, (gx, 3, gz)),
        (69, (gx + 1, 3, gz)),
        (25, (gx, 3, gz + 2)),
        (69, (gx + 1, 3, gz + 2)),
    ] {
        steve
            .play(serverbound::CreativeInventoryAction {
                slot: 36,
                stack: place(item, at).stack,
            })
            .await;
        steve.play(place(item, at)).await;
        let placed = block_change_at(&mut steve, (at.0, 4, at.2)).await;
        assert_eq!(placed.block_id, i32::from(item), "placed {item}");
    }
    let flip = |at: (i32, i32, i32)| serverbound::PlayerBlockPlacement {
        x: at.0,
        y: at.1 as u8,
        z: at.2,
        direction: 1,
        stack: None,
        facing_x: 0.5,
        facing_y: 0.5,
        facing_z: 0.5,
    };
    // The lever beside the lamp lights it.
    steve.play(flip((gx + 1, 4, gz))).await;
    // With the lever in the same tick, so S23 or S22.
    let lit = block_change_at(&mut steve, (gx, 4, gz)).await;
    assert_eq!(lit.block_id, 124, "the lamp is lit");
    // The lever beside the note block plays it: a block event and the
    // harp note (grass below).
    steve.play(flip((gx + 1, 4, gz + 2))).await;
    let event = next_matching(&mut steve, |p| match p {
        PlayClientbound::BlockAction(b) if (b.x, i32::from(b.y), b.z) == (gx, 4, gz + 2) => {
            Some(*b)
        }
        _ => None,
    })
    .await;
    assert_eq!((event.block_id, event.event_id, event.param), (25, 0, 0));
    next_matching(&mut steve, |p| match p {
        PlayClientbound::SoundEffect(s) if s.name == "note.harp" => Some(()),
        _ => None,
    })
    .await;
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_piston_extends_on_a_lever() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-piston-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 3, 3, feet.2.floor() as i32);
    let piston = (ground.0, 4, ground.2);
    let place = |item_id: i16, at: (i32, i32, i32)| serverbound::PlayerBlockPlacement {
        x: at.0,
        y: at.1 as u8,
        z: at.2,
        direction: 1,
        stack: Some(ItemStackWire {
            item_id,
            count: 1,
            damage: 0,
            tag: None,
        }),
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    };
    for (item, at) in [(33, ground), (69, (ground.0, ground.1, ground.2 + 1))] {
        steve
            .play(serverbound::CreativeInventoryAction {
                slot: 36,
                stack: place(item, at).stack,
            })
            .await;
        steve.play(place(item, at)).await;
        let _ = block_change_at(&mut steve, (at.0, 4, at.2)).await;
    }
    // Flip the lever next to it.
    let lever = (ground.0, 4, ground.2 + 1);
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: lever.0,
            y: lever.1 as u8,
            z: lever.2,
            direction: 1,
            stack: None,
            facing_x: 0.5,
            facing_y: 0.5,
            facing_z: 0.5,
        })
        .await;
    let action = next_matching(&mut steve, |p| match p {
        PlayClientbound::BlockAction(a) if (a.x, i32::from(a.y), a.z) == piston => {
            Some((a.event_id, a.block_id))
        }
        _ => None,
    })
    .await;
    assert_eq!(action, (0, 33), "the piston's extend event");
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_door_is_placed_and_opened() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-door-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    walk_east(&mut alex, &alex_spawn, 0).await;

    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let lower = (ground.0, 4, ground.2);
    let upper = (ground.0, 5, ground.2);
    wait_for_chunk(&mut alex, (lower.0 >> 4, lower.2 >> 4)).await;
    let door = ItemStackWire {
        item_id: 324,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(door.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(door),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    // walk_east faced the player east (yaw 90): facing 2, hinge bit clear.
    let placed = block_change_at(&mut steve, lower).await;
    assert_eq!((placed.block_id, placed.metadata), (64, 2));
    // Both halves changed in one chunk: Alex gets them as one S22.
    let top = next_matching(&mut alex, |p| match p {
        PlayClientbound::MultiBlockChange(m) => m.records.iter().find_map(|&(pos, state)| {
            let (x, z, y) = (
                i32::from(pos >> 12),
                i32::from((pos >> 8) & 15),
                i32::from(pos & 255),
            );
            ((m.chunk_x * 16 + x, y, m.chunk_z * 16 + z) == upper)
                .then_some((state >> 4, state & 15))
        }),
        PlayClientbound::BlockChange(b) if (b.x, i32::from(b.y), b.z) == upper => {
            Some((b.block_id as u16, u16::from(b.metadata)))
        }
        _ => None,
    })
    .await;
    assert_eq!(top, (64, 8));

    // Alex steps next to it (a click must be within 8 blocks) and opens it
    // with an empty hand: Steve sees the sound effect and the open lower
    // half.
    alex.play(serverbound::PlayerPosition {
        x: f64::from(lower.0) + 2.5,
        y: 4.0,
        stance: 5.62,
        z: f64::from(lower.2) + 0.5,
        on_ground: true,
    })
    .await;
    alex.play(serverbound::PlayerBlockPlacement {
        x: lower.0,
        y: lower.1 as u8,
        z: lower.2,
        direction: 1,
        stack: None,
        facing_x: 0.5,
        facing_y: 0.5,
        facing_z: 0.5,
    })
    .await;
    next_matching(&mut steve, |p| match p {
        PlayClientbound::Effect(e) if e.effect_id == 1003 => {
            assert_eq!((e.x, i32::from(e.y), e.z), lower);
            Some(())
        }
        _ => None,
    })
    .await;
    loop {
        let b = block_change_at(&mut steve, lower).await;
        if b.metadata & 4 != 0 {
            assert_eq!((b.block_id, b.metadata), (64, 6));
            break;
        }
    }
    drop((steve, alex));
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn sand_falls_when_its_support_is_broken() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-sand-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let (gx, gz) = (feet.0.floor() as i32 + 2, feet.2.floor() as i32);
    let stack = |id: i16| ItemStackWire {
        item_id: id,
        count: 64,
        damage: 0,
        tag: None,
    };
    let place = |id: i16, y: u8| serverbound::PlayerBlockPlacement {
        x: gx,
        y,
        z: gz,
        direction: 1,
        stack: Some(stack(id)),
        facing_x: 0.5,
        facing_y: 1.0,
        facing_z: 0.5,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(stack(1)),
        })
        .await;
    steve.play(place(1, 3)).await;
    assert_eq!(block_change_at(&mut steve, (gx, 4, gz)).await.block_id, 1);
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(stack(12)),
        })
        .await;
    steve.play(place(12, 4)).await;
    loop {
        if block_change_at(&mut steve, (gx, 5, gz)).await.block_id == 12 {
            break;
        }
    }

    // Breaking the stone lets the sand fall as an entity, then land.
    steve
        .play(serverbound::PlayerDigging {
            status: 0,
            x: gx,
            y: 4,
            z: gz,
            face: 1,
        })
        .await;
    let (data, x, z) = next_matching(&mut steve, |p| match p {
        PlayClientbound::SpawnObject(o) if o.kind == 70 => Some((o.data, o.x, o.z)),
        _ => None,
    })
    .await;
    assert_eq!(data, 12, "sand, metadata 0");
    assert_eq!((x, z), (gx * 32 + 16, gz * 32 + 16));
    let landed = next_matching(&mut steve, |p| match p {
        PlayClientbound::BlockChange(b)
            if (b.x, i32::from(b.y), b.z) == (gx, 4, gz) && b.block_id == 12 =>
        {
            Some(())
        }
        PlayClientbound::MultiBlockChange(m) => m
            .records
            .iter()
            .any(|&(pos, state)| {
                let (x, z, y) = (
                    i32::from(pos >> 12),
                    i32::from((pos >> 8) & 15),
                    i32::from(pos & 255),
                );
                (m.chunk_x * 16 + x, y, m.chunk_z * 16 + z) == (gx, 4, gz) && state >> 4 == 12
            })
            .then_some(()),
        _ => None,
    })
    .await;
    assert_eq!(landed, ());
    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn survival_player_takes_fall_damage() {
    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-fall-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_with(dir.clone(), &[("gamemode", "0"), ("pvp", "true")]).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;

    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    walk_east(&mut alex, &alex_spawn, 0).await;
    let steve_id = next_matching(&mut alex, |p| match p {
        PlayClientbound::SpawnPlayer(s) if s.name == "Steve" => Some(s.entity_id),
        _ => None,
    })
    .await;

    // Fall ~10 blocks (14.0 -> 4.0) and land on the flat world surface;
    // the next packet's onUpdateEntity sends the new health.
    for (y, on_ground) in [(14.0, false), (4.0, false), (4.0, true), (4.0, true)] {
        steve
            .play(serverbound::PlayerPosition {
                x: feet.0,
                y,
                stance: y + 1.62,
                z: feet.2,
                on_ground,
            })
            .await;
    }

    let health = next_matching(&mut steve, |p| match p {
        PlayClientbound::UpdateHealth(h) if h.health < 20.0 => Some(h.health),
        _ => None,
    })
    .await;
    assert!(
        health < 20.0 && health > 0.0,
        "expected fall damage, got {health}"
    );

    let status = next_matching(&mut alex, |p| match p {
        PlayClientbound::EntityStatus(s) if s.entity_id == steve_id && s.status == 2 => Some(*s),
        _ => None,
    })
    .await;
    assert_eq!(status.status, 2);

    drop(steve);
    drop(alex);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn void_death_drops_inventory_and_respawns() {
    use mc_core::nbt::{NbtCompound, NbtList, Tag};
    use mc_protocol::types::ClientStatusAction;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-void-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let id = mc_core::util::offline_player_uuid("Steve");
    let mut diamond = NbtCompound::new();
    diamond.set_byte("Slot", 0);
    diamond.set_short("id", 264);
    diamond.set_byte("Count", 1);
    diamond.set_short("Damage", 0);
    let mut inventory = NbtList::default();
    inventory.push(Tag::Compound(diamond));
    let mut saved = NbtCompound::new();
    saved.set_list("Inventory", inventory);
    saved.set_int("playerGameType", 0);
    let path = players.join(format!("{}.dat", id.hyphenated()));
    let mut f = std::fs::File::create(&path).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;

    let mut dead_health = false;
    let mut death_chat = false;
    let mut dropped_item = false;
    for _ in 0..120 {
        steve
            .play(serverbound::PlayerPosition {
                x: feet.0,
                y: -65.0,
                stance: -65.0 + 1.62,
                z: feet.2,
                on_ground: false,
            })
            .await;
        while let Ok(pkt) = tokio::time::timeout(Duration::from_millis(5), steve.recv_play()).await
        {
            match pkt {
                PlayClientbound::UpdateHealth(h) if h.health <= 0.0 => dead_health = true,
                PlayClientbound::Chat(c) => {
                    let json = c.message.to_json();
                    if json.contains("death.attack.outOfWorld")
                        || json.contains("death.fell.accident.generic")
                    {
                        death_chat = true;
                    }
                }
                PlayClientbound::SpawnObject(o) if o.kind == 2 => dropped_item = true,
                PlayClientbound::KeepAlive(k) => {
                    steve.play(serverbound::KeepAlive { key: k.key }).await;
                }
                _ => {}
            }
        }
        if dead_health && death_chat && dropped_item {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(dead_health, "expected S06 with health <= 0");
    assert!(death_chat, "expected death message chat");
    assert!(dropped_item, "expected dropped inventory item");

    steve
        .play(serverbound::ClientStatus {
            status: ClientStatusAction::PerformRespawn,
        })
        .await;
    next_matching(&mut steve, |p| match p {
        PlayClientbound::Respawn(_) => Some(()),
        _ => None,
    })
    .await;
    let respawn_pos = spawn_of(&mut steve).await;
    walk_east(&mut steve, &respawn_pos, 0).await;
    let fresh_health = next_matching(&mut steve, |p| match p {
        PlayClientbound::UpdateHealth(h) if h.health == 20.0 => Some(h.health),
        _ => None,
    })
    .await;
    assert_eq!(fresh_health, 20.0);

    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn crafting_planks_in_player_grid() {
    use mc_core::nbt::{NbtCompound, NbtList, Tag};
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-craft-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let id = mc_core::util::offline_player_uuid("Steve");
    let mut log = NbtCompound::new();
    log.set_byte("Slot", 0);
    log.set_short("id", 17);
    log.set_byte("Count", 1);
    log.set_short("Damage", 0);
    let mut inventory = NbtList::default();
    inventory.push(Tag::Compound(log));
    let mut saved = NbtCompound::new();
    saved.set_list("Inventory", inventory);
    saved.set_int("playerGameType", 0);
    let path = players.join(format!("{}.dat", id.hyphenated()));
    let mut f = std::fs::File::create(&path).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;

    let log_wire = ItemStackWire {
        item_id: 17,
        count: 1,
        damage: 0,
        tag: None,
    };
    let planks_wire = ItemStackWire {
        item_id: 5,
        count: 4,
        damage: 0,
        tag: None,
    };

    // Wait for initial S30 WindowItems showing the log in slot 36.
    let initial = next_matching(&mut steve, |p| match p {
        PlayClientbound::WindowItems(w) if w.window_id == 0 => Some(w.stacks.clone()),
        _ => None,
    })
    .await;
    assert_eq!(initial[36], Some(log_wire.clone()));

    // 1. Pick up log from slot 36.
    steve
        .play(serverbound::ClickWindow {
            window_id: 0,
            slot: 36,
            button: 0,
            action_number: 1,
            mode: 0,
            clicked_item: Some(log_wire.clone()),
        })
        .await;
    let ack1 = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(c) if c.action_number == 1 => Some(c.accepted),
        _ => None,
    })
    .await;
    assert!(ack1);

    // 2. Place log into 2x2 grid slot 1.
    steve
        .play(serverbound::ClickWindow {
            window_id: 0,
            slot: 1,
            button: 0,
            action_number: 2,
            mode: 0,
            clicked_item: None,
        })
        .await;
    let ack2 = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(c) if c.action_number == 2 => Some(c.accepted),
        _ => None,
    })
    .await;
    assert!(ack2);

    // 3. Take 4 oak planks from crafting result slot 0.
    steve
        .play(serverbound::ClickWindow {
            window_id: 0,
            slot: 0,
            button: 0,
            action_number: 3,
            mode: 0,
            clicked_item: Some(planks_wire.clone()),
        })
        .await;
    let ack3 = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(c) if c.action_number == 3 => Some(c.accepted),
        _ => None,
    })
    .await;
    assert!(ack3);

    // 4. Place planks into hotbar slot 36.
    steve
        .play(serverbound::ClickWindow {
            window_id: 0,
            slot: 36,
            button: 0,
            action_number: 4,
            mode: 0,
            clicked_item: None,
        })
        .await;
    let ack4 = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(c) if c.action_number == 4 => Some(c.accepted),
        _ => None,
    })
    .await;
    assert!(ack4);

    // 5. Desynced click (wrong clicked_item) -> S32 accepted=false + S30 + S2F(-1, -1).
    steve
        .play(serverbound::ClickWindow {
            window_id: 0,
            slot: 36,
            button: 0,
            action_number: 5,
            mode: 0,
            clicked_item: None,
        })
        .await;
    let nack5 = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(c) if c.action_number == 5 => Some(c.accepted),
        _ => None,
    })
    .await;
    assert!(!nack5);
    let resync_window = next_matching(&mut steve, |p| match p {
        PlayClientbound::WindowItems(w) if w.window_id == 0 => Some(w.stacks.clone()),
        _ => None,
    })
    .await;
    assert_eq!(resync_window[36], None);
    assert_eq!(resync_window[1], None);
    let resync_cursor = next_matching(&mut steve, |p| match p {
        PlayClientbound::SetSlot(s) if s.window_id == -1 && s.slot == -1 => Some(s.stack.clone()),
        _ => None,
    })
    .await;
    assert_eq!(resync_cursor, Some(planks_wire.clone()));

    // 6. Confirm transaction re-enables window clicks.
    steve
        .play(serverbound::ConfirmTransaction {
            window_id: 0,
            uid: 5,
            accepted: true,
        })
        .await;
    steve
        .play(serverbound::ClickWindow {
            window_id: 0,
            slot: 36,
            button: 0,
            action_number: 6,
            mode: 0,
            clicked_item: None,
        })
        .await;
    let ack6 = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(c) if c.action_number == 6 => Some(c.accepted),
        _ => None,
    })
    .await;
    assert!(ack6);

    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_crafts_a_chest_on_a_workbench() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-workbench-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let ground = (feet.0.floor() as i32 + 2, 3, feet.2.floor() as i32);
    let table_pos = (ground.0, 4, ground.2);

    let table_item = ItemStackWire {
        item_id: 58,
        count: 1,
        damage: 0,
        tag: None,
    };
    let planks_8 = ItemStackWire {
        item_id: 5,
        count: 8,
        damage: 0,
        tag: None,
    };
    let chest_1 = ItemStackWire {
        item_id: 54,
        count: 1,
        damage: 0,
        tag: None,
    };

    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(table_item.clone()),
        })
        .await;
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 37,
            stack: Some(planks_8.clone()),
        })
        .await;

    // Place the crafting table.
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: ground.0,
            y: ground.1 as u8,
            z: ground.2,
            direction: 1,
            stack: Some(table_item),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let placed = block_change_at(&mut steve, table_pos).await;
    assert_eq!(placed.block_id, 58);

    // Right-click the crafting table -> S2D OpenWindow + S30 WindowItems (46 slots).
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: table_pos.0,
            y: table_pos.1 as u8,
            z: table_pos.2,
            direction: 1,
            stack: None,
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let open = next_matching(&mut steve, |p| match p {
        PlayClientbound::OpenWindow(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(open.window_id, 1);
    assert_eq!(open.inventory_type, 1);
    assert_eq!(open.window_title, "Crafting");
    assert_eq!(open.slot_count, 9);
    assert!(open.use_provided_title);

    let items1 = next_matching(&mut steve, |p| match p {
        PlayClientbound::WindowItems(w) if w.window_id == 1 => Some(w.stacks.clone()),
        _ => None,
    })
    .await;
    assert_eq!(items1.len(), 46);
    assert_eq!(items1[38], Some(planks_8.clone()));

    let mut action = 1i16;
    let mut click = |slot: i16, button: i8, clicked_item: Option<ItemStackWire>| {
        let act = action;
        action += 1;
        serverbound::ClickWindow {
            window_id: 1,
            slot,
            button,
            action_number: act,
            mode: 0,
            clicked_item,
        }
    };

    // Pick 8 planks from hotbar slot 38, place 1 into each of 1..=4, 6..=9.
    steve.play(click(38, 0, Some(planks_8))).await;
    for s in [1i16, 2, 3, 4, 6, 7, 8, 9] {
        steve.play(click(s, 1, None)).await;
    }
    // Take chest from result slot 0 and place into hotbar slot 39.
    steve.play(click(0, 0, Some(chest_1.clone()))).await;
    steve.play(click(39, 0, None)).await;

    for expected_act in 1..action {
        let ack = next_matching(&mut steve, |p| match p {
            PlayClientbound::ConfirmTransaction(c)
                if c.window_id == 1 && c.action_number == expected_act =>
            {
                Some(c.accepted)
            }
            _ => None,
        })
        .await;
        assert!(ack, "action {expected_act} should be accepted");
    }

    // Close the workbench (C0D).
    steve.play(serverbound::CloseWindow { window_id: 1 }).await;

    // Reopen the workbench -> window_id increments to 2, chest is in slot 39, planks are gone.
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: table_pos.0,
            y: table_pos.1 as u8,
            z: table_pos.2,
            direction: 1,
            stack: None,
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let open2 = next_matching(&mut steve, |p| match p {
        PlayClientbound::OpenWindow(w) if w.window_id == 2 => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(open2.window_id, 2);
    let items2 = next_matching(&mut steve, |p| match p {
        PlayClientbound::WindowItems(w) if w.window_id == 2 => Some(w.stacks.clone()),
        _ => None,
    })
    .await;
    assert_eq!(items2[38], None);
    assert_eq!(items2[39], Some(chest_1));

    // Breaking the workbench closes the open window via S2E CloseWindow.
    steve
        .play(serverbound::PlayerDigging {
            status: 0,
            x: table_pos.0,
            y: table_pos.1 as u8,
            z: table_pos.2,
            face: 1,
        })
        .await;
    let closed = next_matching(&mut steve, |p| match p {
        PlayClientbound::CloseWindow(c) => Some(c.window_id),
        _ => None,
    })
    .await;
    assert_eq!(closed, 2);

    drop(steve);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn chest_open_store_lid_events_and_persist_across_restart() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-chest-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let mut alex = Client::login(addr_of(&server), "Alex").await;
    let spawn = spawn_of(&mut steve).await;
    let _ = spawn_of(&mut alex).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let (gx, gz) = (feet.0.floor() as i32 + 2, feet.2.floor() as i32);

    let chest_stack = ItemStackWire {
        item_id: 54,
        count: 1,
        damage: 0,
        tag: None,
    };
    let diamonds = ItemStackWire {
        item_id: 264,
        count: 64,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(chest_stack.clone()),
        })
        .await;
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 37,
            stack: Some(diamonds.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: gx,
            y: 3,
            z: gz,
            direction: 1,
            stack: Some(chest_stack),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    assert_eq!(block_change_at(&mut steve, (gx, 4, gz)).await.block_id, 54);

    // Open chest: Steve gets S2D (type 0, "container.chest", 27 slots, use_provided_title=false) + S30.
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: gx,
            y: 4,
            z: gz,
            direction: 1,
            stack: None,
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let open = next_matching(&mut steve, |p| match p {
        PlayClientbound::OpenWindow(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(open.window_id, 1);
    assert_eq!(open.inventory_type, 0);
    assert_eq!(open.window_title, "container.chest");
    assert_eq!(open.slot_count, 27);
    assert!(!open.use_provided_title);

    let items = next_matching(&mut steve, |p| match p {
        PlayClientbound::WindowItems(w) if w.window_id == 1 => Some(w.stacks.clone()),
        _ => None,
    })
    .await;
    assert_eq!(items.len(), 63);
    assert_eq!(items[55], Some(diamonds.clone()));

    // Alex sees S24 lid-open block event (id 1, param 1).
    let lid_open = next_matching(&mut alex, |p| match p {
        PlayClientbound::BlockAction(a)
            if (a.x, i32::from(a.y), a.z) == (gx, 4, gz) && a.block_id == 54 =>
        {
            Some((a.event_id, a.param))
        }
        _ => None,
    })
    .await;
    assert_eq!(lid_open, (1, 1));

    // Shift-click diamonds from hotbar 1 (slot 55) into chest slot 0.
    steve
        .play(serverbound::ClickWindow {
            window_id: 1,
            slot: 55,
            button: 0,
            action_number: 1,
            mode: 1,
            clicked_item: Some(diamonds.clone()),
        })
        .await;
    let ack = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(t) if t.window_id == 1 && t.action_number == 1 => {
            Some(t.accepted)
        }
        _ => None,
    })
    .await;
    assert!(ack);

    // Close chest (C0D) -> Alex sees S24 lid-close block event (id 1, param 0).
    steve.play(serverbound::CloseWindow { window_id: 1 }).await;
    let lid_close = next_matching(&mut alex, |p| match p {
        PlayClientbound::BlockAction(a)
            if (a.x, i32::from(a.y), a.z) == (gx, 4, gz) && a.block_id == 54 && a.param == 0 =>
        {
            Some((a.event_id, a.param))
        }
        _ => None,
    })
    .await;
    assert_eq!(lid_close, (1, 0));

    drop((steve, alex));
    server.stop().await;

    // Restart server and verify the diamonds are still in chest slot 0.
    let server2 = start_server_in(dir.clone()).await;
    let mut steve2 = Client::login(addr_of(&server2), "Steve").await;
    let spawn2 = spawn_of(&mut steve2).await;
    let _ = walk_east(&mut steve2, &spawn2, 0).await;
    steve2
        .play(serverbound::PlayerBlockPlacement {
            x: gx,
            y: 4,
            z: gz,
            direction: 1,
            stack: None,
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let open2 = next_matching(&mut steve2, |p| match p {
        PlayClientbound::OpenWindow(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(open2.slot_count, 27);
    let items2 = next_matching(&mut steve2, |p| match p {
        PlayClientbound::WindowItems(w) if w.window_id == open2.window_id => Some(w.stacks.clone()),
        _ => None,
    })
    .await;
    assert_eq!(items2[0], Some(diamonds));

    drop(steve2);
    server2.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn furnace_smelt_xp_and_resume_across_restart() {
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-furnace-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_in(dir.clone()).await;
    let mut steve = Client::login(addr_of(&server), "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;
    let (gx, gz) = (feet.0.floor() as i32 + 2, feet.2.floor() as i32);

    let furnace_stack = ItemStackWire {
        item_id: 61,
        count: 1,
        damage: 0,
        tag: None,
    };
    let iron_ore = ItemStackWire {
        item_id: 15,
        count: 2,
        damage: 0,
        tag: None,
    };
    let coal = ItemStackWire {
        item_id: 263,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(furnace_stack.clone()),
        })
        .await;
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 37,
            stack: Some(iron_ore.clone()),
        })
        .await;
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 38,
            stack: Some(coal.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: gx,
            y: 3,
            z: gz,
            direction: 1,
            stack: Some(furnace_stack),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    assert_eq!(block_change_at(&mut steve, (gx, 4, gz)).await.block_id, 61);

    // Open furnace: S2D type 2, "container.furnace", 3 slots, use_provided_title=false.
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: gx,
            y: 4,
            z: gz,
            direction: 1,
            stack: None,
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let open = next_matching(&mut steve, |p| match p {
        PlayClientbound::OpenWindow(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(open.window_id, 1);
    assert_eq!(open.inventory_type, 2);
    assert_eq!(open.window_title, "container.furnace");
    assert_eq!(open.slot_count, 3);
    assert!(!open.use_provided_title);

    let items = next_matching(&mut steve, |p| match p {
        PlayClientbound::WindowItems(w) if w.window_id == 1 => Some(w.stacks.clone()),
        _ => None,
    })
    .await;
    assert_eq!(items.len(), 39);
    assert_eq!(items[31], Some(iron_ore.clone()));
    assert_eq!(items[32], Some(coal.clone()));

    // Shift-click iron ore (slot 31) -> input slot 0, then coal (slot 32) -> fuel slot 1.
    steve
        .play(serverbound::ClickWindow {
            window_id: 1,
            slot: 31,
            button: 0,
            action_number: 1,
            mode: 1,
            clicked_item: Some(iron_ore),
        })
        .await;
    let ack1 = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(c) if c.action_number == 1 => Some(c.accepted),
        _ => None,
    })
    .await;
    assert!(ack1);

    steve
        .play(serverbound::ClickWindow {
            window_id: 1,
            slot: 32,
            button: 0,
            action_number: 2,
            mode: 1,
            clicked_item: Some(coal),
        })
        .await;
    let ack2 = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(c) if c.action_number == 2 => Some(c.accepted),
        _ => None,
    })
    .await;
    assert!(ack2);

    // Wait for lit_furnace (62), S31 progress (item burn time 1600, cook progress > 0), and 1st iron ingot (265).
    assert_eq!(block_change_at(&mut steve, (gx, 4, gz)).await.block_id, 62);
    let prop_burn = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        next_matching(&mut steve, |p| match p {
            PlayClientbound::WindowProperty(w)
                if w.window_id == 1 && w.property == 2 && w.value == 1600 =>
            {
                Some(w.value)
            }
            _ => None,
        }),
    )
    .await
    .expect("timed out waiting for S31 prop 2 = 1600");
    assert_eq!(prop_burn, 1600);

    let cook_progress = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        next_matching(&mut steve, |p| match p {
            PlayClientbound::WindowProperty(w)
                if w.window_id == 1 && w.property == 0 && w.value > 0 =>
            {
                Some(w.value)
            }
            _ => None,
        }),
    )
    .await
    .expect("timed out waiting for S31 prop 0 > 0");
    assert!(cook_progress > 0);

    let smelted = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        next_matching(&mut steve, |p| match p {
            PlayClientbound::SetSlot(s)
                if s.window_id == 1
                    && s.slot == 2
                    && s.stack.as_ref().is_some_and(|st| st.item_id == 265) =>
            {
                s.stack.clone()
            }
            _ => None,
        }),
    )
    .await
    .expect("timed out waiting for 1st iron ingot");
    assert_eq!(smelted.count, 1);

    // Take the iron ingot from slot 2 (shift-click).
    steve
        .play(serverbound::ClickWindow {
            window_id: 1,
            slot: 2,
            button: 0,
            action_number: 3,
            mode: 1,
            clicked_item: Some(smelted),
        })
        .await;
    let ack3 = next_matching(&mut steve, |p| match p {
        PlayClientbound::ConfirmTransaction(c) if c.action_number == 3 => Some(c.accepted),
        _ => None,
    })
    .await;
    assert!(ack3);

    // Wait until the 2nd iron ore is mid-smelt, then restart the server.
    let mid_cook = next_matching(&mut steve, |p| match p {
        PlayClientbound::WindowProperty(w)
            if w.window_id == 1 && w.property == 0 && w.value >= 10 =>
        {
            Some(w.value)
        }
        _ => None,
    })
    .await;
    assert!(mid_cook >= 10);

    drop(steve);
    server.stop().await;

    let server2 = start_server_in(dir.clone()).await;
    let mut steve2 = Client::login(addr_of(&server2), "Steve").await;
    let spawn2 = spawn_of(&mut steve2).await;
    let _ = walk_east(&mut steve2, &spawn2, 0).await;

    // Open the furnace again and verify it resumed mid-smelt and finishes the 2nd iron ingot.
    steve2
        .play(serverbound::PlayerBlockPlacement {
            x: gx,
            y: 4,
            z: gz,
            direction: 1,
            stack: None,
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    let open2 = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        next_matching(&mut steve2, |p| match p {
            PlayClientbound::OpenWindow(w) => Some(w.clone()),
            _ => None,
        }),
    )
    .await
    .expect("timed out waiting for open2");
    let wid2 = open2.window_id;
    let init_burn = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        next_matching(&mut steve2, |p| match p {
            PlayClientbound::WindowProperty(w) if w.window_id == wid2 && w.property == 1 => {
                Some(w.value)
            }
            _ => None,
        }),
    )
    .await
    .expect("timed out waiting for init_burn");
    assert!(
        init_burn > 0,
        "furnace burnTime should resume after restart"
    );

    let smelted2 = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        next_matching(&mut steve2, |p| match p {
            PlayClientbound::SetSlot(s)
                if s.window_id == wid2 as i8
                    && s.slot == 2
                    && s.stack.as_ref().is_some_and(|st| st.item_id == 265) =>
            {
                s.stack.clone()
            }
            _ => None,
        }),
    )
    .await
    .expect("timed out waiting for smelted2");
    assert_eq!(smelted2.count, 1);

    drop(steve2);
    server2.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

async fn walk_to(c: &mut Client, from: (f64, f64, f64), to: (f64, f64, f64), on_ground: bool) {
    let steps = 8;
    for i in 1..=steps {
        let t = f64::from(i) / f64::from(steps);
        let x = from.0 + (to.0 - from.0) * t;
        let y = from.1 + (to.1 - from.1) * t;
        let z = from.2 + (to.2 - from.2) * t;
        c.play(serverbound::PlayerPosition {
            x,
            y,
            stance: y + 1.62,
            z,
            on_ground,
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn player_in_lava_burns() {
    use mc_core::data_watcher::WatchedValue;
    use mc_core::nbt::NbtCompound;
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-lava-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let mut saved = NbtCompound::new();
    saved.set_int("playerGameType", 0);
    let path = players.join(format!(
        "{}.dat",
        mc_core::util::offline_player_uuid("Steve").hyphenated()
    ));
    let mut f = std::fs::File::create(&path).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    let alex_feet = walk_east(&mut alex, &alex_spawn, 0).await;
    let lava_pos = (
        alex_feet.0.floor() as i32,
        alex_feet.1.floor() as i32,
        alex_feet.2.floor() as i32,
    );

    // Alex looks straight down and pours a lava bucket at her feet.
    alex.play(serverbound::PlayerLook {
        yaw: 0.0,
        pitch: 90.0,
        on_ground: true,
    })
    .await;
    let lava_bucket = ItemStackWire {
        item_id: 327,
        count: 1,
        damage: 0,
        tag: None,
    };
    alex.play(serverbound::CreativeInventoryAction {
        slot: 36,
        stack: Some(lava_bucket.clone()),
    })
    .await;
    alex.play(serverbound::PlayerBlockPlacement {
        x: -1,
        y: 255,
        z: -1,
        direction: 255,
        stack: Some(lava_bucket),
        facing_x: 0.0,
        facing_y: 0.0,
        facing_z: 0.0,
    })
    .await;
    let placed = block_change_at(&mut alex, lava_pos).await;
    assert!(
        matches!(placed.block_id, 10 | 11),
        "expected lava, got {placed:?}"
    );

    let mut steve = Client::login(addr, "Steve").await;
    let steve_spawn = spawn_of(&mut steve).await;
    let steve_feet = walk_east(&mut steve, &steve_spawn, 0).await;
    let steve_id = next_matching(&mut alex, |p| match p {
        PlayClientbound::SpawnPlayer(s) if s.name == "Steve" => Some(s.entity_id),
        _ => None,
    })
    .await;

    // Wait out the 60-tick (3 s) spawn invulnerability, then step into lava.
    tokio::time::sleep(std::time::Duration::from_millis(3200)).await;
    walk_to(
        &mut steve,
        steve_feet,
        (
            f64::from(lava_pos.0) + 0.5,
            f64::from(lava_pos.1),
            f64::from(lava_pos.2) + 0.5,
        ),
        false,
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    steve.play(serverbound::Player { on_ground: false }).await;

    let health = next_matching(&mut steve, |p| match p {
        PlayClientbound::UpdateHealth(h) if h.health < 20.0 => Some(h.health),
        _ => None,
    })
    .await;
    assert!(health < 20.0);

    let burning = next_matching(&mut alex, |p| match p {
        PlayClientbound::EntityMetadata(m) if m.entity_id == steve_id => {
            m.metadata.iter().find_map(|e| match (e.id, &e.value) {
                (0, WatchedValue::Byte(b)) if b & 1 != 0 => Some(true),
                _ => None,
            })
        }
        _ => None,
    })
    .await;
    assert!(burning);

    drop(steve);
    drop(alex);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn player_underwater_loses_air_and_drowns() {
    use mc_core::nbt::NbtCompound;
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-drown-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let mut saved = NbtCompound::new();
    saved.set_int("playerGameType", 0);
    let path = players.join(format!(
        "{}.dat",
        mc_core::util::offline_player_uuid("Steve").hyphenated()
    ));
    let mut f = std::fs::File::create(&path).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    let alex_feet = walk_east(&mut alex, &alex_spawn, 0).await;
    let bx = alex_feet.0.floor() as i32 + 2;
    let bz = alex_feet.2.floor() as i32;

    // Dig a 2-deep pit at (bx, 2..3, bz) and pour water at y=3 and y=2.
    for y in [3_i32, 2] {
        alex.play(serverbound::PlayerDigging {
            status: 0,
            x: bx,
            y: y as u8,
            z: bz,
            face: 1,
        })
        .await;
        block_change_at(&mut alex, (bx, y, bz)).await;
    }
    let water = ItemStackWire {
        item_id: 326,
        count: 1,
        damage: 0,
        tag: None,
    };
    alex.play(serverbound::CreativeInventoryAction {
        slot: 36,
        stack: Some(water.clone()),
    })
    .await;
    for y in [1_i32, 2] {
        alex.play(serverbound::PlayerBlockPlacement {
            x: bx,
            y: y as u8,
            z: bz,
            direction: 1,
            stack: Some(water.clone()),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
        block_change_at(&mut alex, (bx, y + 1, bz)).await;
    }

    let mut steve = Client::login(addr, "Steve").await;
    let steve_spawn = spawn_of(&mut steve).await;
    let steve_feet = walk_east(&mut steve, &steve_spawn, 0).await;
    tokio::time::sleep(std::time::Duration::from_millis(3200)).await;
    // Stand at y = 2.0 so eyes (3.62) are inside water at y = 3.
    walk_to(
        &mut steve,
        steve_feet,
        (f64::from(bx) + 0.5, 2.0, f64::from(bz) + 0.5),
        true,
    )
    .await;
    for _ in 0..325 {
        steve.play(serverbound::Player { on_ground: true }).await;
    }

    let health = next_matching(&mut steve, |p| match p {
        PlayClientbound::UpdateHealth(h) if h.health < 20.0 => Some(h.health),
        _ => None,
    })
    .await;
    assert!(
        (health - 18.0).abs() < 1e-4 || (health - 19.0).abs() < 1e-4,
        "expected 18.0 (or 19.0 after regen) after drown, got {health}"
    );

    drop(steve);
    drop(alex);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn pvp_hit_and_pvp_disabled() {
    use mc_protocol::types::UseEntityAction;

    // 1. pvp = true: Steve hits Alex -> S1A 2, S12 knockback, S06 drops.
    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-pvp-on-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server = start_server_with(dir.clone(), &[("gamemode", "0"), ("pvp", "true")]).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let steve_spawn = spawn_of(&mut steve).await;
    let steve_feet = walk_east(&mut steve, &steve_spawn, 0).await;

    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    let alex_feet = walk_east(&mut alex, &alex_spawn, 0).await;
    let alex_id = next_matching(&mut steve, |p| match p {
        PlayClientbound::SpawnPlayer(s) if s.name == "Alex" => Some(s.entity_id),
        _ => None,
    })
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(3200)).await;
    walk_to(
        &mut alex,
        alex_feet,
        (steve_feet.0 + 1.0, steve_feet.1, steve_feet.2),
        true,
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    steve
        .play(serverbound::UseEntity {
            entity_id: alex_id,
            action: UseEntityAction::Attack,
        })
        .await;

    let status = next_matching(&mut alex, |p| match p {
        PlayClientbound::EntityStatus(s) if s.entity_id == alex_id && s.status == 2 => {
            Some(s.status)
        }
        _ => None,
    })
    .await;
    assert_eq!(status, 2);
    let vel = next_matching(&mut alex, |p| match p {
        PlayClientbound::EntityVelocity(v) if v.entity_id == alex_id => Some(v.velocity),
        _ => None,
    })
    .await;
    assert!(vel.1 > 0, "expected upward knockback, got {vel:?}");
    alex.play(serverbound::Player { on_ground: true }).await;
    let health = next_matching(&mut alex, |p| match p {
        PlayClientbound::UpdateHealth(h) if h.health < 20.0 => Some(h.health),
        _ => None,
    })
    .await;
    assert!((health - 19.0).abs() < 1e-4);

    drop(steve);
    drop(alex);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);

    // 2. pvp = false: nothing happens.
    let dir2 = std::env::temp_dir().join(format!(
        "mc-e2e-pvp-off-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let server2 = start_server_with(dir2.clone(), &[("gamemode", "0"), ("pvp", "false")]).await;
    let addr2 = addr_of(&server2);
    let mut steve2 = Client::login(addr2, "Steve").await;
    let steve2_spawn = spawn_of(&mut steve2).await;
    let steve2_feet = walk_east(&mut steve2, &steve2_spawn, 0).await;

    let mut alex2 = Client::login(addr2, "Alex").await;
    let alex2_spawn = spawn_of(&mut alex2).await;
    let alex2_feet = walk_east(&mut alex2, &alex2_spawn, 0).await;
    let alex2_id = next_matching(&mut steve2, |p| match p {
        PlayClientbound::SpawnPlayer(s) if s.name == "Alex" => Some(s.entity_id),
        _ => None,
    })
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(3200)).await;
    walk_to(
        &mut alex2,
        alex2_feet,
        (steve2_feet.0 + 1.0, steve2_feet.1, steve2_feet.2),
        true,
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    steve2
        .play(serverbound::UseEntity {
            entity_id: alex2_id,
            action: UseEntityAction::Attack,
        })
        .await;
    let got_hurt = tokio::time::timeout(
        std::time::Duration::from_millis(300),
        next_matching(&mut alex2, |p| match p {
            PlayClientbound::UpdateHealth(h) if h.health < 20.0 => Some(()),
            PlayClientbound::EntityStatus(s) if s.entity_id == alex2_id && s.status == 2 => {
                Some(())
            }
            _ => None,
        }),
    )
    .await;
    assert!(got_hurt.is_err(), "expected no damage with pvp=false");

    drop(steve2);
    drop(alex2);
    server2.stop().await;
    let _ = std::fs::remove_dir_all(&dir2);
}

#[tokio::test(flavor = "multi_thread")]
async fn enchanting_table_enchants_pickaxe() {
    use mc_core::nbt::{NbtCompound, NbtList, Tag, tag_id};
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-enchant-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let id = mc_core::util::offline_player_uuid("Alex");
    let mut saved = NbtCompound::new();
    saved.set_int("playerGameType", 0);
    saved.set_int("XpLevel", 30);
    let mut inv_list = NbtList::new();
    let mut pick = NbtCompound::new();
    pick.set_byte("Slot", 0);
    pick.set_short("id", 278);
    pick.set_byte("Count", 1);
    pick.set_short("Damage", 0);
    inv_list.push(Tag::Compound(pick));
    saved.insert("Inventory", Tag::List(inv_list));
    let mut f = std::fs::File::create(players.join(format!("{}.dat", id.hyphenated()))).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;

    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    let alex_feet = walk_east(&mut alex, &alex_spawn, 0).await;

    let gx = feet.0.floor() as i32 + 2;
    let gz = if (alex_feet.0.floor() as i32, alex_feet.2.floor() as i32)
        == (gx, feet.2.floor() as i32)
    {
        feet.2.floor() as i32 + 1
    } else {
        feet.2.floor() as i32
    };
    let table_item = ItemStackWire {
        item_id: 116,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(table_item.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: gx,
            y: 3,
            z: gz,
            direction: 1,
            stack: Some(table_item),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    assert_eq!(block_change_at(&mut steve, (gx, 4, gz)).await.block_id, 116);

    // Alex steps beside the table and right-clicks it.
    walk_to(
        &mut alex,
        alex_feet,
        (f64::from(gx) + 1.5, 4.0, f64::from(gz) + 0.5),
        true,
    )
    .await;
    alex.play(serverbound::PlayerBlockPlacement {
        x: gx,
        y: 4,
        z: gz,
        direction: 1,
        stack: None,
        facing_x: 0.5,
        facing_y: 0.5,
        facing_z: 0.5,
    })
    .await;

    let open = next_matching(&mut alex, |p| match p {
        PlayClientbound::OpenWindow(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(open.inventory_type, 4);
    assert_eq!(open.window_title, "");
    assert_eq!(open.slot_count, 9);
    assert!(!open.use_provided_title);

    // Shift-click the diamond pickaxe (hotbar 0 = window slot 28) into slot 0.
    alex.play(serverbound::ClickWindow {
        window_id: open.window_id as i8,
        slot: 28,
        button: 0,
        action_number: 1,
        mode: 1,
        clicked_item: Some(ItemStackWire {
            item_id: 278,
            count: 1,
            damage: 0,
            tag: None,
        }),
    })
    .await;

    let prop2 = next_matching(&mut alex, |p| match p {
        PlayClientbound::WindowProperty(w)
            if w.window_id == open.window_id && w.property == 2 && w.value > 0 =>
        {
            Some(w.value)
        }
        _ => None,
    })
    .await;
    assert!(prop2 > 0, "expected positive enchantment level, got {prop2}");

    // Click slot 2 (bottom button) to enchant.
    alex.play(serverbound::EnchantItem {
        window_id: open.window_id as i8,
        button: 2,
    })
    .await;

    let enchanted = next_matching(&mut alex, |p| match p {
        PlayClientbound::SetSlot(s)
            if s.window_id == open.window_id as i8
                && s.slot == 0
                && s.stack
                    .as_ref()
                    .and_then(|st| st.tag.as_ref())
                    .is_some_and(|t| t.has_key_of_type("ench", tag_id::LIST)) =>
        {
            s.stack.clone()
        }
        _ => None,
    })
    .await;
    assert_eq!(enchanted.item_id, 278);

    // Trigger a tick so SetExperience is sent if not already flushed.
    alex.play(serverbound::Player { on_ground: true }).await;
    let xp = next_matching(&mut alex, |p| match p {
        PlayClientbound::SetExperience(e) if i32::from(e.level) == 30 - i32::from(prop2) => {
            Some(e.level)
        }
        _ => None,
    })
    .await;
    assert_eq!(i32::from(xp), 30 - i32::from(prop2));

    drop(steve);
    drop(alex);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn anvil_repairs_and_renames_pickaxe() {
    use mc_core::nbt::{NbtCompound, NbtList, Tag};
    use mc_protocol::types::ItemStackWire;

    let dir = std::env::temp_dir().join(format!(
        "mc-e2e-anvil-{}-{}",
        std::process::id(),
        rand_suffix()
    ));
    let players = dir.join("world").join("playerdata");
    std::fs::create_dir_all(&players).unwrap();
    let id = mc_core::util::offline_player_uuid("Alex");
    let mut saved = NbtCompound::new();
    saved.set_int("playerGameType", 0);
    saved.set_int("XpLevel", 20);
    let mut inv_list = NbtList::new();
    let mut pick = NbtCompound::new();
    pick.set_byte("Slot", 0);
    pick.set_short("id", 257);
    pick.set_byte("Count", 1);
    pick.set_short("Damage", 200);
    inv_list.push(Tag::Compound(pick));
    let mut ingot = NbtCompound::new();
    ingot.set_byte("Slot", 1);
    ingot.set_short("id", 265);
    ingot.set_byte("Count", 2);
    ingot.set_short("Damage", 0);
    inv_list.push(Tag::Compound(ingot));
    saved.insert("Inventory", Tag::List(inv_list));
    let mut f = std::fs::File::create(players.join(format!("{}.dat", id.hyphenated()))).unwrap();
    mc_core::nbt::write_compressed(&saved, &mut f).unwrap();
    drop(f);

    let server = start_server_in(dir.clone()).await;
    let addr = addr_of(&server);
    let mut steve = Client::login(addr, "Steve").await;
    let spawn = spawn_of(&mut steve).await;
    let feet = walk_east(&mut steve, &spawn, 0).await;

    let mut alex = Client::login(addr, "Alex").await;
    let alex_spawn = spawn_of(&mut alex).await;
    let alex_feet = walk_east(&mut alex, &alex_spawn, 0).await;

    let gx = feet.0.floor() as i32 + 2;
    let gz = if (alex_feet.0.floor() as i32, alex_feet.2.floor() as i32)
        == (gx, feet.2.floor() as i32)
    {
        feet.2.floor() as i32 + 1
    } else {
        feet.2.floor() as i32
    };
    let anvil_item = ItemStackWire {
        item_id: 145,
        count: 1,
        damage: 0,
        tag: None,
    };
    steve
        .play(serverbound::CreativeInventoryAction {
            slot: 36,
            stack: Some(anvil_item.clone()),
        })
        .await;
    steve
        .play(serverbound::PlayerBlockPlacement {
            x: gx,
            y: 3,
            z: gz,
            direction: 1,
            stack: Some(anvil_item),
            facing_x: 0.5,
            facing_y: 1.0,
            facing_z: 0.5,
        })
        .await;
    assert_eq!(block_change_at(&mut steve, (gx, 4, gz)).await.block_id, 145);

    // Alex steps beside the anvil and right-clicks it.
    walk_to(
        &mut alex,
        alex_feet,
        (f64::from(gx) + 1.5, 4.0, f64::from(gz) + 0.5),
        true,
    )
    .await;
    alex.play(serverbound::PlayerBlockPlacement {
        x: gx,
        y: 4,
        z: gz,
        direction: 1,
        stack: None,
        facing_x: 0.5,
        facing_y: 0.5,
        facing_z: 0.5,
    })
    .await;

    let open = next_matching(&mut alex, |p| match p {
        PlayClientbound::OpenWindow(w) => Some(w.clone()),
        _ => None,
    })
    .await;
    assert_eq!(open.inventory_type, 8);
    assert_eq!(open.window_title, "Repairing");
    assert_eq!(open.slot_count, 9);
    assert!(open.use_provided_title);

    // Shift-click the damaged iron pickaxe (hotbar 0 = window slot 30) and iron ingots (slot 31).
    alex.play(serverbound::ClickWindow {
        window_id: open.window_id as i8,
        slot: 30,
        button: 0,
        action_number: 1,
        mode: 1,
        clicked_item: Some(ItemStackWire {
            item_id: 257,
            count: 1,
            damage: 200,
            tag: None,
        }),
    })
    .await;
    alex.play(serverbound::ClickWindow {
        window_id: open.window_id as i8,
        slot: 31,
        button: 0,
        action_number: 2,
        mode: 1,
        clicked_item: Some(ItemStackWire {
            item_id: 265,
            count: 2,
            damage: 0,
            tag: None,
        }),
    })
    .await;

    let repair_cost = next_matching(&mut alex, |p| match p {
        PlayClientbound::WindowProperty(w)
            if w.window_id == open.window_id && w.property == 0 && w.value > 0 =>
        {
            Some(w.value)
        }
        _ => None,
    })
    .await;
    assert!(repair_cost > 0, "expected positive repair cost");

    // Rename through MC|ItemName.
    alex.play(serverbound::CustomPayload {
        channel: "MC|ItemName".to_owned(),
        data: bytes::Bytes::from_static(b"MinerPick"),
    })
    .await;

    let out_stack = next_matching(&mut alex, |p| match p {
        PlayClientbound::SetSlot(s)
            if s.window_id == open.window_id as i8
                && s.slot == 2
                && s.stack
                    .as_ref()
                    .and_then(|st| st.tag.as_ref())
                    .and_then(|t| t.get_compound("display").ok())
                    .map(|d| d.get_string("Name") == "MinerPick")
                    == Some(true) =>
        {
            s.stack.clone()
        }
        _ => None,
    })
    .await;
    assert_eq!(out_stack.item_id, 257);
    assert!(out_stack.damage < 200);

    let renamed_cost = next_matching(&mut alex, |p| match p {
        PlayClientbound::WindowProperty(w)
            if w.window_id == open.window_id && w.property == 0 && w.value > repair_cost =>
        {
            Some(w.value)
        }
        _ => None,
    })
    .await;
    assert!(renamed_cost > repair_cost);

    // Shift-click the output slot (slot 2) to take the repaired, renamed pickaxe.
    alex.play(serverbound::ClickWindow {
        window_id: open.window_id as i8,
        slot: 2,
        button: 0,
        action_number: 3,
        mode: 1,
        clicked_item: Some(out_stack),
    })
    .await;

    alex.play(serverbound::Player { on_ground: true }).await;
    let xp = next_matching(&mut alex, |p| match p {
        PlayClientbound::SetExperience(e)
            if i32::from(e.level) == 20 - i32::from(renamed_cost) =>
        {
            Some(e.level)
        }
        _ => None,
    })
    .await;
    assert_eq!(i32::from(xp), 20 - i32::from(renamed_cost));

    drop(steve);
    drop(alex);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}
