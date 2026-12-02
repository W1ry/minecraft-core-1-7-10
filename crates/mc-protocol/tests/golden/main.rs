//! Wire-format parity against vectors produced by the vanilla 1.7.10 classes
//! (`tools/golden-java/McProtocolGolden.java`).

#[rustfmt::skip]
mod vectors;

use bytes::{Bytes, BytesMut};
use mc_core::chat::{ChatComponent, ChatFormatting};
use mc_core::nbt::tag_id;
use mc_protocol::buffer::{PacketReader, PacketWrite, var_int_size};
use mc_protocol::cipher::StreamEncryptor;
use mc_protocol::legacy_ping::{self, LegacyPing, LegacyPingInfo};
use mc_protocol::packets::{handshake, login, play, status};
use mc_protocol::status_response::{
    PlayerCountData, SamplePlayer, ServerStatusResponse, VersionInfo,
};
use mc_protocol::types::{
    ChatVisibility, ClientStatusAction, Difficulty, GameType, ItemStackWire, UseEntityAction,
};
use mc_protocol::{
    Clientbound, ConnectionState, ProtocolError, Serverbound, decode_packet, encode_packet,
    split_frame, write_frame,
};
use uuid::Uuid;
use vectors::*;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn err_text(e: &ProtocolError) -> String {
    match e {
        ProtocolError::Underflow { .. } => "underflow".into(),
        other => other.to_string(),
    }
}

#[test]
fn var_ints() {
    for &(value, encoded, size) in VAR_INTS {
        let mut b = BytesMut::new();
        b.put_var_int(value);
        assert_eq!(hex(&b), encoded, "encode {value}");
        assert_eq!(var_int_size(value), size, "size {value}");
    }
    for &(input, expected) in VAR_INT_READS {
        let got = PacketReader::new(Bytes::from(unhex(input)))
            .read_var_int()
            .map_err(|e| err_text(&e));
        assert_eq!(got, expected.map_err(str::to_owned), "read {input}");
    }
}

#[test]
fn strings() {
    for &(s, encoded) in STRING_WRITES {
        let mut b = BytesMut::new();
        b.put_string(s).unwrap();
        assert_eq!(hex(&b), encoded, "write {s:?}");
    }
    for &(input, max, expected) in STRING_READS {
        let got = PacketReader::new(Bytes::from(unhex(input)))
            .read_string(max)
            .map_err(|e| err_text(&e));
        assert_eq!(
            got,
            expected.map(str::to_owned).map_err(str::to_owned),
            "read {input} max {max}"
        );
    }
    let mut b = BytesMut::new();
    let err = b.put_string(&"\u{e9}".repeat(16384)).unwrap_err();
    assert_eq!(err.to_string(), STRING_TOO_BIG);
}

#[test]
fn frame_splitter() {
    for &(input, expected) in FRAME_SPLITS {
        let mut src = BytesMut::from(&unhex(input)[..]);
        let mut frames = Vec::new();
        let got = loop {
            match split_frame(&mut src) {
                Ok(Some(f)) => frames.push(hex(&f)),
                Ok(None) => break Ok((frames.join(","), hex(&src))),
                Err(e) => break Err(e.to_string()),
            }
        };
        let expected = expected
            .map(|(f, rest)| (f.to_owned(), rest.to_owned()))
            .map_err(str::to_owned);
        assert_eq!(got, expected, "split {input}");
    }
}

#[test]
fn frame_prepender() {
    for &(len, expected) in FRAME_PREPENDS {
        let mut dst = BytesMut::new();
        let got = write_frame(&vec![0; len], &mut dst)
            .map(|()| hex(&dst[..dst.len() - len]))
            .map_err(|e| e.to_string());
        assert_eq!(
            got,
            expected.map(str::to_owned).map_err(str::to_owned),
            "len {len}"
        );
    }
}

fn notch() -> Uuid {
    Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap()
}

fn expected_serverbound(name: &str) -> Serverbound {
    use play::serverbound as c;
    let play = |p: play::PlayServerbound| Serverbound::Play(p);
    match name {
        "handshake" => Serverbound::Handshake(
            handshake::Handshake {
                protocol_version: 5,
                server_address: "localhost".into(),
                server_port: 25565,
                next_state: 2,
            }
            .into(),
        ),
        "server_query" => Serverbound::Status(status::ServerQuery.into()),
        "ping" => Serverbound::Status(
            status::Ping {
                client_time: 1_234_567_890_123,
            }
            .into(),
        ),
        "login_start" => Serverbound::Login(
            login::LoginStart {
                name: "Notch".into(),
            }
            .into(),
        ),
        "encryption_response" => Serverbound::Login(
            login::EncryptionResponse {
                shared_secret: Bytes::from_static(&[1, 2, 3]),
                verify_token: Bytes::from_static(&[4, 5, 6, 7]),
            }
            .into(),
        ),
        "c00_keep_alive" => play(c::KeepAlive { key: -559_038_737 }.into()),
        "c01_chat" => play(
            c::ChatMessage {
                message: "/say h\u{e9}llo \u{2603}".into(),
            }
            .into(),
        ),
        "c02_use_entity" => play(
            c::UseEntity {
                entity_id: 42,
                action: UseEntityAction::Attack,
            }
            .into(),
        ),
        "c03_player" => play(c::Player { on_ground: true }.into()),
        "c04_position" => play(
            c::PlayerPosition {
                x: 1.5,
                y: 64.0,
                stance: 65.62,
                z: -3.25,
                on_ground: false,
            }
            .into(),
        ),
        "c05_look" => play(
            c::PlayerLook {
                yaw: 90.5,
                pitch: -12.25,
                on_ground: true,
            }
            .into(),
        ),
        "c06_pos_look" => play(
            c::PlayerPosLook {
                x: -100.125,
                y: 70.0,
                stance: 71.62,
                z: 2e6,
                yaw: 359.9,
                pitch: 89.0,
                on_ground: true,
            }
            .into(),
        ),
        "c07_digging" => play(
            c::PlayerDigging {
                status: 2,
                x: 10,
                y: 64,
                z: -20,
                face: 1,
            }
            .into(),
        ),
        "c08_place_empty" => play(
            c::PlayerBlockPlacement {
                x: -1,
                y: 255,
                z: -1,
                direction: 255,
                stack: None,
                facing_x: 0.5,
                facing_y: 1.0,
                facing_z: 0.0,
            }
            .into(),
        ),
        // Decoding yields the byte-quantised cursor (0.3 * 16 -> 4 -> 0.25).
        "c08_place_stone" => play(
            c::PlayerBlockPlacement {
                x: 3,
                y: 63,
                z: -7,
                direction: 1,
                stack: Some(ItemStackWire {
                    item_id: 1,
                    count: 64,
                    damage: 0,
                    tag: None,
                }),
                facing_x: 0.9375,
                facing_y: 0.25,
                facing_z: 0.0,
            }
            .into(),
        ),
        "c09_held_item" => play(c::HeldItemChange { slot: 3 }.into()),
        "c0a_animation" => play(
            c::Animation {
                entity_id: 42,
                animation: 1,
            }
            .into(),
        ),
        "c0b_entity_action" => play(
            c::EntityAction {
                entity_id: 42,
                action: 4,
                jump_boost: 0,
            }
            .into(),
        ),
        "c0c_input" => play(
            c::Input {
                strafe: 0.98,
                forward: -0.5,
                jumping: true,
                sneaking: false,
            }
            .into(),
        ),
        "c0d_close_window" => play(c::CloseWindow { window_id: 5 }.into()),
        "c0e_click_window" => play(
            c::ClickWindow {
                window_id: 0,
                slot: 36,
                button: 1,
                action_number: 7,
                mode: 0,
                clicked_item: None,
            }
            .into(),
        ),
        "c0f_confirm" => play(
            c::ConfirmTransaction {
                window_id: 0,
                uid: 7,
                accepted: true,
            }
            .into(),
        ),
        "c11_enchant" => play(
            c::EnchantItem {
                window_id: 1,
                button: 2,
            }
            .into(),
        ),
        "c12_sign" => play(
            c::UpdateSign {
                x: 1,
                y: 64,
                z: -1,
                lines: ["a".into(), "b".into(), String::new(), "\u{a7}lZ".into()],
            }
            .into(),
        ),
        "c13_abilities" => play(
            play::PlayerAbilities {
                invulnerable: false,
                flying: true,
                allow_flying: true,
                creative_mode: false,
                fly_speed: 0.05,
                walk_speed: 0.1,
            }
            .into(),
        ),
        "c14_tab_complete" => play(
            c::TabComplete {
                message: "/he".into(),
            }
            .into(),
        ),
        "c15_settings" => play(
            c::ClientSettings {
                locale: "en_US".into(),
                view_distance: 2,
                chat_visibility: ChatVisibility::System,
                chat_colors: true,
                difficulty: Difficulty::Hard,
                show_cape: false,
            }
            .into(),
        ),
        "c16_status" => play(
            c::ClientStatus {
                status: ClientStatusAction::RequestStats,
            }
            .into(),
        ),
        "c17_payload" => play(
            c::CustomPayload {
                channel: "MC|Brand".into(),
                data: Bytes::from_static(b"vanilla"),
            }
            .into(),
        ),
        other => panic!("no expected serverbound packet for {other}"),
    }
}

fn expected_clientbound(name: &str) -> Clientbound {
    use play::clientbound as s;
    let play = |p: play::PlayClientbound| Clientbound::Play(p);
    match name {
        "server_info" => Clientbound::Status(
            status::ServerInfo {
                response: ServerStatusResponse {
                    description: Some(
                        ChatComponent::text("A <Minecraft> Server")
                            .with_color(ChatFormatting::Gold),
                    ),
                    players: Some(PlayerCountData {
                        max: 20,
                        online: 1,
                        sample: vec![SamplePlayer {
                            id: Some(notch()),
                            name: "Notch".into(),
                        }],
                    }),
                    version: Some(VersionInfo {
                        name: "1.7.10".into(),
                        protocol: 5,
                    }),
                    favicon: Some("data:image/png;base64,AA==".into()),
                },
            }
            .into(),
        ),
        "pong" => Clientbound::Status(
            status::Pong {
                client_time: 1_234_567_890_123,
            }
            .into(),
        ),
        "login_disconnect" => Clientbound::Login(
            login::LoginDisconnect {
                reason: ChatComponent::text("Kicked").with_color(ChatFormatting::Red),
            }
            .into(),
        ),
        "encryption_request" => Clientbound::Login(
            login::EncryptionRequest {
                server_id: String::new(),
                public_key: Bytes::from_static(&[0x30, 0x03, 0x02, 0x01, 0x05]),
                verify_token: Bytes::from_static(&[9, 8, 7, 6]),
            }
            .into(),
        ),
        "login_success" => Clientbound::Login(
            login::LoginSuccess {
                uuid: Some(notch()),
                name: "Notch".into(),
            }
            .into(),
        ),
        "s00_keep_alive" => play(s::KeepAlive { key: 7 }.into()),
        "s01_join_game" => play(
            s::JoinGame {
                entity_id: 17,
                game_type: GameType::Creative,
                hardcore: true,
                dimension: 0,
                difficulty: Difficulty::Normal,
                max_players: 20,
                level_type: "flat".into(),
            }
            .into(),
        ),
        "s01_join_game_survival" => play(
            s::JoinGame {
                entity_id: 1,
                game_type: GameType::Survival,
                hardcore: false,
                dimension: -1,
                difficulty: Difficulty::Peaceful,
                max_players: 8,
                level_type: "default".into(),
            }
            .into(),
        ),
        "s02_chat" => play(
            s::Chat {
                message: ChatComponent::text("hi"),
            }
            .into(),
        ),
        "s03_time_frozen" => play(s::TimeUpdate::new(1000, 6000, false).into()),
        "s03_time_zero_frozen" => play(s::TimeUpdate::new(5, 0, false).into()),
        "s03_time_running" => play(s::TimeUpdate::new(24000, 18000, true).into()),
        "s05_spawn" => play(s::SpawnPosition { x: 0, y: 64, z: 0 }.into()),
        "s06_health" => play(
            s::UpdateHealth {
                health: 20.0,
                food: 20,
                saturation: 5.0,
            }
            .into(),
        ),
        "s09_held_item" => play(s::HeldItemChange { slot: 3 }.into()),
        "s22_multi_block" => play(
            s::MultiBlockChange {
                chunk_x: -3,
                chunk_z: 7,
                records: vec![
                    (1 << 12 | 3 << 8 | 66, 35 << 4 | 14),
                    (15 << 12 | 79, 1 << 4),
                    (5 << 12 | 5 << 8 | 200, 0),
                ],
            }
            .into(),
        ),
        "s23_block_change" => play(
            s::BlockChange {
                x: -1_234_567,
                y: 200,
                z: 89,
                block_id: 35,
                metadata: 14,
            }
            .into(),
        ),
        "s24_block_action" => play(
            s::BlockAction {
                x: -1_234_567,
                y: 200,
                z: 89,
                event_id: 1,
                param: 5,
                block_id: 29,
            }
            .into(),
        ),
        "s33_update_sign" => play(
            s::UpdateSign {
                x: -1_234_567,
                y: 200,
                z: 89,
                lines: [
                    "Hello".into(),
                    String::new(),
                    "\u{a7}cRed".into(),
                    "fifteen chars!!".into(),
                ],
            }
            .into(),
        ),
        "s35_update_tile_entity_empty" => play(
            s::UpdateTileEntity {
                x: -1_234_567,
                y: 200,
                z: 89,
                action: 5,
                nbt: None,
            }
            .into(),
        ),
        "s36_sign_editor_open" => play(
            s::SignEditorOpen {
                x: -1_234_567,
                y: 200,
                z: 89,
            }
            .into(),
        ),
        "s25_block_break_anim" => play(
            s::BlockBreakAnim {
                entity_id: 1_234_567,
                x: -30_000_000,
                y: 255,
                z: 89,
                progress: 255,
            }
            .into(),
        ),
        "s28_effect" => play(
            s::Effect {
                effect_id: 2001,
                x: -5,
                y: 300_i32 as u8,
                z: 7,
                data: 1 + (3 << 12),
                broadcast: false,
            }
            .into(),
        ),
        "s29_sound" => play(
            s::SoundEffect::new(
                "dig.stone",
                f64::from(-10.0_f32 + 0.5),
                f64::from(64.0_f32 + 0.5),
                3.5,
                1.0,
                0.8 * 0.8,
            )
            .into(),
        ),
        "s29_sound_clamped" => {
            play(s::SoundEffect::new("random.pop", 1e10, -0.1, 0.0, 0.2, 9.0).into())
        }
        "s04_equipment" => play(
            s::EntityEquipment {
                entity_id: 5,
                slot: 0,
                stack: Some(wire_stack(276, 1, 7)),
            }
            .into(),
        ),
        "s04_equipment_empty" => play(
            s::EntityEquipment {
                entity_id: -2,
                slot: 4,
                stack: None,
            }
            .into(),
        ),
        "s0b_animation" => play(
            s::Animation {
                entity_id: 300,
                animation: 0,
            }
            .into(),
        ),
        "s0d_collect" => play(
            s::CollectItem {
                collected_id: 77,
                collector_id: -3,
            }
            .into(),
        ),
        "s0e_spawn_object" => play(
            s::SpawnObject::new(
                42,
                2,
                1,
                [-12.34, 70.5, 1000.99],
                123.4,
                -45.6,
                [0.1234, -4.5, 3.95],
            )
            .into(),
        ),
        "s11_spawn_xp_orb" => play(s::SpawnExperienceOrb::new(42, [-12.34, 70.5, 1000.99], 1237).into()),
        "s07_respawn" => play(
            s::Respawn {
                dimension: -1,
                difficulty: mc_protocol::types::Difficulty::Hard,
                game_type: GameType::Adventure,
                level_type: "flat".into(),
            }
            .into(),
        ),
        "s19_entity_status" => play(
            s::EntityStatus {
                entity_id: -42,
                status: 2,
            }
            .into(),
        ),
        "s0e_spawn_object_no_data" => play(
            s::SpawnObject::new(
                42,
                60,
                0,
                [-12.34, 70.5, 1000.99],
                123.4,
                -45.6,
                [0.1234, -4.5, 3.95],
            )
            .into(),
        ),
        "s12_velocity" => play(s::EntityVelocity::new(42, [-0.051, 9.0, -1.0e-5]).into()),
        "s13_destroy" => play(
            s::DestroyEntities {
                ids: vec![3, -7, 1_000_000],
            }
            .into(),
        ),
        "s14_entity" => play(s::EntityIdle { entity_id: 42 }.into()),
        "s15_rel_move" => play(
            s::EntityRelMove {
                entity_id: 42,
                dx: 3,
                dy: -128,
                dz: 127,
            }
            .into(),
        ),
        "s16_look" => play(
            s::EntityLook {
                entity_id: 42,
                yaw: -64,
                pitch: 10,
            }
            .into(),
        ),
        "s17_look_move" => play(
            s::EntityLookMove {
                entity_id: 42,
                dx: 1,
                dy: 2,
                dz: -3,
                yaw: 64,
                pitch: -10,
            }
            .into(),
        ),
        "s18_teleport" => play(
            s::EntityTeleport {
                entity_id: 42,
                x: -320,
                y: 2176,
                z: 16,
                yaw: 32,
                pitch: -5,
            }
            .into(),
        ),
        "s19_head_look" => play(
            s::EntityHeadLook {
                entity_id: 42,
                head_yaw: -100,
            }
            .into(),
        ),
        "s1c_metadata" => play(
            s::EntityMetadata {
                entity_id: 42,
                metadata: golden_watcher().all(),
            }
            .into(),
        ),
        "s20_properties" => play(
            s::EntityProperties {
                entity_id: 42,
                attributes: vec![
                    s::AttributeSnapshot {
                        key: "generic.maxHealth".into(),
                        base: 20.0,
                        modifiers: vec![],
                    },
                    s::AttributeSnapshot {
                        key: "generic.movementSpeed".into(),
                        base: 0.100_000_001_490_116_12,
                        modifiers: vec![s::ModifierSnapshot {
                            uuid_most: 0x662A_6B8D_DA3E_4C1C_u64 as i64,
                            uuid_least: 0x8813_96EA_6097_278D_u64 as i64,
                            amount: 0.300_000_011_920_928_96,
                            operation: 2,
                        }],
                    },
                ],
            }
            .into(),
        ),
        "s0c_spawn_player" => play(
            s::SpawnPlayer {
                entity_id: 300,
                uuid: "069a79f4-44e9-4726-a5be-fca90e38aaf5".into(),
                name: "Notch".into(),
                properties: vec![s::ProfilePropertyWire {
                    name: "textures".into(),
                    value: "dmFsdWU=".into(),
                    signature: "c2ln".into(),
                }],
                x: -16,
                y: 128,
                z: 1000,
                yaw: -90,
                pitch: 20,
                current_item: 276,
                metadata: golden_watcher().all(),
            }
            .into(),
        ),
        "s2d_open_window_workbench" => play(
            s::OpenWindow {
                window_id: 1,
                inventory_type: 1,
                window_title: "Crafting".into(),
                slot_count: 9,
                use_provided_title: true,
                entity_id: None,
            }
            .into(),
        ),
        "s2d_open_window_horse" => play(
            s::OpenWindow {
                window_id: 2,
                inventory_type: 11,
                window_title: "Horse".into(),
                slot_count: 17,
                use_provided_title: false,
                entity_id: Some(42),
            }
            .into(),
        ),
        "s2e_close_window" => play(s::CloseWindow { window_id: 1 }.into()),
        "s2f_set_slot_empty" => play(
            s::SetSlot {
                window_id: -1,
                slot: -1,
                stack: None,
            }
            .into(),
        ),
        "s2f_set_slot" => play(
            s::SetSlot {
                window_id: 0,
                slot: 36,
                stack: Some(wire_stack(1, 64, 0)),
            }
            .into(),
        ),
        "s30_window_items" => play(
            s::WindowItems {
                window_id: 0,
                stacks: vec![
                    None,
                    Some(wire_stack(276, 1, 12)),
                    None,
                    Some(wire_stack(35, 3, 14)),
                    Some(wire_stack(260, -2, 0)),
                ],
            }
            .into(),
        ),
        "s31_window_property" => play(
            s::WindowProperty {
                window_id: 2,
                property: 1,
                value: 1600,
            }
            .into(),
        ),
        "s1f_experience" => play(
            s::SetExperience {
                bar: 0.5,
                level: 17,
                total: 1234,
            }
            .into(),
        ),
        "s08_pos_look" => play(
            s::PlayerPosLook {
                x: 0.5,
                y: 64.0 + f64::from(1.62_f32),
                z: 0.5,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: false,
            }
            .into(),
        ),
        "s38_player_list" => play(
            s::PlayerListItem {
                name: "Notch".into(),
                online: true,
                ping: 42,
            }
            .into(),
        ),
        "s39_abilities" => play(
            play::PlayerAbilities {
                invulnerable: true,
                flying: false,
                allow_flying: true,
                creative_mode: true,
                fly_speed: 0.05,
                walk_speed: 0.1,
            }
            .into(),
        ),
        "s3f_payload" => play(
            s::CustomPayload {
                channel: "MC|Brand".into(),
                data: Bytes::from_static(b"vanilla"),
            }
            .into(),
        ),
        "s40_disconnect" => play(
            s::Disconnect {
                reason: ChatComponent::translation("disconnect.timeout", Vec::new()),
            }
            .into(),
        ),
        other => panic!("no expected clientbound packet for {other}"),
    }
}

/// Encodes `packet` with the frame codec and compares against Java's bytes.
fn assert_encodes<P: mc_protocol::PacketSet>(
    state: ConnectionState,
    packet: &P,
    java_frame: &[u8],
    name: &str,
) {
    let mut scratch = BytesMut::new();
    let mut dst = BytesMut::new();
    encode_packet(state, packet, &mut scratch, &mut dst).unwrap();
    let mut expected = BytesMut::new();
    write_frame(java_frame, &mut expected).unwrap();
    assert_eq!(hex(&dst), hex(&expected), "encode {name}");
}

#[test]
fn packets_match_vanilla_bytes() {
    for case in PACKETS {
        let state = ConnectionState::from_id(case.state).unwrap();
        let mut frame = BytesMut::new();
        frame.put_var_int(case.id);
        frame.extend_from_slice(&unhex(case.body));
        let frame = frame.freeze();
        if case.clientbound {
            let expected = expected_clientbound(case.name);
            assert_encodes(state, &expected, &frame, case.name);
            let decoded: Clientbound = decode_packet(state, frame.clone()).unwrap().unwrap();
            assert_eq!(decoded, expected, "decode {}", case.name);
        } else {
            let expected = expected_serverbound(case.name);
            let decoded: Serverbound = decode_packet(state, frame.clone()).unwrap().unwrap();
            assert_eq!(decoded, expected, "decode {}", case.name);
            // Re-encoding the decoded value must reproduce the vanilla bytes
            // (the expected value of c08_place_stone is the quantised decode).
            assert_encodes(state, &decoded, &frame, case.name);
        }
    }
}

#[test]
fn wrong_state_is_unregistered() {
    let p = Clientbound::Play(play::clientbound::KeepAlive { key: 1 }.into());
    let err = encode_packet(
        ConnectionState::Login,
        &p,
        &mut BytesMut::new(),
        &mut BytesMut::new(),
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "Can't serialize unregistered packet");
}

fn frame_with_id(id: i32, body: &str) -> Bytes {
    let mut f = BytesMut::new();
    f.put_var_int(id);
    f.extend_from_slice(&unhex(body));
    f.freeze()
}

#[test]
fn chunk_data_inflates_like_the_client() {
    let frame = frame_with_id(0x21, S21_BODY);
    let Some(Clientbound::Play(play::PlayClientbound::ChunkData(chunk))) =
        decode_packet(ConnectionState::Play, frame.clone()).unwrap()
    else {
        panic!("not S21");
    };
    assert_eq!(
        (chunk.x, chunk.z, chunk.ground_up_continuous),
        (-3, 12, true)
    );
    assert_eq!((chunk.primary_bit_mask, chunk.add_bit_mask), (1, 0));
    let inflated = chunk.inflate().unwrap();
    assert_eq!((inflated.len(), fnv(&inflated)), S21_INFLATED);
    let packet = Clientbound::Play(chunk.into());
    assert_encodes(ConnectionState::Play, &packet, &frame, "s21");
}

#[test]
fn map_chunk_bulk_splits_like_the_client() {
    let frame = frame_with_id(0x26, S26_BODY);
    let Some(Clientbound::Play(play::PlayClientbound::MapChunkBulk(bulk))) =
        decode_packet(ConnectionState::Play, frame.clone()).unwrap()
    else {
        panic!("not S26");
    };
    assert!(bulk.sky_light);
    let coords: Vec<_> = bulk.chunks.iter().map(|c| (c.x, c.z)).collect();
    assert_eq!(coords, [(0, 0), (1, -1)]);
    let slices: Vec<_> = bulk
        .inflate()
        .unwrap()
        .iter()
        .map(|c| (c.len(), fnv(c)))
        .collect();
    assert_eq!(slices, S26_CHUNKS);
    let packet = Clientbound::Play(bulk.into());
    assert_encodes(ConnectionState::Play, &packet, &frame, "s26");
}

#[test]
fn creative_action_with_tagged_item() {
    let frame = frame_with_id(0x10, C10_SWORD_BODY);
    let Some(Serverbound::Play(play::PlayServerbound::CreativeInventoryAction(action))) =
        decode_packet(ConnectionState::Play, frame).unwrap()
    else {
        panic!("not C10");
    };
    assert_eq!(action.slot, 36);
    let stack = action.stack.unwrap();
    assert_eq!((stack.item_id, stack.count, stack.damage), (276, 1, 5));
    let tag = stack.tag.unwrap();
    let ench = tag.get_list("ench", tag_id::COMPOUND);
    assert_eq!(ench.len(), 1);
    assert_eq!(ench.get_compound_at(0).get_short("id"), 16);
    assert_eq!(ench.get_compound_at(0).get_short("lvl"), 5);
}

#[test]
fn update_tile_entity_with_flower_pot_nbt() {
    use mc_protocol::packets::PacketBody;
    let decode = |frame: Bytes| match decode_packet(ConnectionState::Play, frame).unwrap() {
        Some(Clientbound::Play(play::PlayClientbound::UpdateTileEntity(p))) => p,
        other => panic!("not S35: {other:?}"),
    };
    let p = decode(frame_with_id(0x35, S35_FLOWER_POT_BODY));
    assert_eq!((p.x, p.y, p.z, p.action), (12, 64, -7, 5));
    let nbt = p.nbt.clone().unwrap();
    assert_eq!(nbt.get_string("id"), "FlowerPot");
    assert_eq!((nbt.get_int("x"), nbt.get_int("y"), nbt.get_int("z")), (12, 64, -7));
    assert_eq!((nbt.get_int("Item"), nbt.get_int("Data")), (6, 3));
    // Re-encoded with Rust's own GZIP, it decodes to the same packet.
    let mut body = BytesMut::new();
    p.encode(&mut body).unwrap();
    assert_eq!(decode(frame_with_id(0x35, &hex(&body))), p);
}

#[test]
fn decoder_outcomes() {
    for (state, frame, expected) in DECODE_OUTCOMES {
        let state = ConnectionState::from_id(*state).unwrap();
        let got = decode_packet::<Serverbound>(state, Bytes::from(unhex(frame)));
        match (expected, got) {
            (Ok(()), Ok(Some(_))) => {}
            (Err(Outcome::Io(msg)), Err(e)) => assert_eq!(&e.to_string(), msg, "frame {frame}"),
            (Err(Outcome::Runtime(_)), Err(_)) => {}
            (_, got) => panic!("frame {frame}: Java and Rust disagree, Rust gave {got:?}"),
        }
    }
}

#[test]
fn legacy_ping_replies() {
    let info = LegacyPingInfo {
        motd: LEGACY_MOTD,
        version: "1.7.10",
        online: 3,
        max: 20,
    };
    let reply = |kind| {
        hex(&legacy_ping::encode_response(&legacy_ping::response_text(
            kind, &info,
        )))
    };
    assert_eq!(reply(LegacyPing::Pre13), LEGACY_PRE13);
    assert_eq!(reply(LegacyPing::V14), LEGACY_V14);
    assert_eq!(reply(LegacyPing::V16), LEGACY_V14);
}

#[test]
fn aes_stream_matches_java_cipher() {
    let plain: Vec<u8> = (0..100u32).map(|i| (i * 7 + 3) as u8).collect();
    for split in [1, 16, 37, 100] {
        let mut buf = plain.clone();
        let mut enc = StreamEncryptor::new(b"0123456789abcdef");
        for chunk in buf.chunks_mut(split) {
            enc.encrypt(chunk);
        }
        assert_eq!(hex(&buf), AES_STREAM, "split {split}");
    }
}

/// `hasPriority()` as overridden by the vanilla packet classes.
#[test]
fn priority_flags_match_vanilla() {
    let prioritised = [
        "handshake",
        "server_query",
        "ping",
        "server_info",
        "pong",
        "login_disconnect",
        "login_success",
        "c00_keep_alive",
        "s00_keep_alive",
        "s40_disconnect",
    ];
    for case in PACKETS {
        let priority = if case.clientbound {
            mc_protocol::PacketSet::has_priority(&expected_clientbound(case.name))
        } else {
            mc_protocol::PacketSet::has_priority(&expected_serverbound(case.name))
        };
        assert_eq!(priority, prioritised.contains(&case.name), "{}", case.name);
    }
}

fn wire_stack(item_id: i16, count: i8, damage: i16) -> mc_protocol::types::ItemStackWire {
    mc_protocol::types::ItemStackWire {
        item_id,
        count,
        damage,
        tag: None,
    }
}

/// The watcher the generator builds for S1C/S0C (added in this order).
fn golden_watcher() -> mc_core::data_watcher::DataWatcher {
    use mc_core::data_watcher::{DataWatcher, WatchedItem, WatchedValue as V};
    let mut w = DataWatcher::new();
    for (id, v) in [
        (0, V::Byte(2)),
        (1, V::Short(300)),
        (6, V::Float(20.0)),
        (16, V::Byte(0)),
        (17, V::Float(0.0)),
        (18, V::Int(-5)),
        (10, V::String("Name".into())),
        (
            12,
            V::Item(Some(WatchedItem {
                id: 1,
                count: 3,
                damage: 1,
                tag: None,
            })),
        ),
        (20, V::Coords(1, -2, 3)),
    ] {
        w.add(id, v).unwrap();
    }
    w
}
