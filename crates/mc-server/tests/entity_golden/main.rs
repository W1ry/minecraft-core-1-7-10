//! Player entity parity against `tools/golden-java/McEntityGolden.java`:
//! `S0C`/`S1C`/`S20` built from a real vanilla `EntityPlayer`, and
//! `multiplyBy32AndRound` for every size class.

#[rustfmt::skip]
mod vectors;

use bytes::BytesMut;
use mc_core::math::EntitySize;
use mc_core::profile::{GameProfile, ProfileProperty};
use mc_protocol::PacketBody;
use mc_protocol::packets::play::clientbound::{EntityMetadata, EntityProperties};
use mc_server::entity::PlayerEntity;
use mc_server::tracker::spawn_player_packet;
use uuid::Uuid;

fn hex(packet: &impl PacketBody) -> String {
    let mut b = BytesMut::new();
    packet.encode(&mut b).unwrap();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn rounding_matches_every_size_class() {
    let sizes = [
        EntitySize::Size1,
        EntitySize::Size2,
        EntitySize::Size3,
        EntitySize::Size4,
        EntitySize::Size5,
        EntitySize::Size6,
    ];
    for (size, expected) in sizes.iter().zip(vectors::ROUNDED) {
        let got: Vec<i32> = vectors::XS
            .iter()
            .map(|&x| size.multiply_by_32_and_round(x))
            .collect();
        assert_eq!(&got, expected, "{size:?}");
    }
    assert_eq!(EntitySize::from_width(0.6), EntitySize::Size2, "players");
}

#[test]
fn player_packets_match_vanilla() {
    let profile = GameProfile {
        id: Some(Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap()),
        name: "Notch".into(),
        properties: vec![ProfileProperty {
            name: "textures".into(),
            value: "dmFsdWU=".into(),
            signature: Some("c2ln".into()),
        }],
    };
    let mut entity = PlayerEntity::new(0.0);
    entity.set_absorption(-3.0);
    entity.set_health(17.5);
    entity.set_score(42);
    let spawn = spawn_player_packet(
        300,
        &profile,
        (10.3, 4.0, -7.9),
        (-123.4, -20.5),
        276,
        &entity,
    );
    assert_eq!(hex(&spawn), vectors::S0C);

    let metadata = |e: &mut PlayerEntity| EntityMetadata {
        entity_id: 300,
        metadata: e.watcher.take_changed().unwrap_or_default(),
    };
    assert_eq!(hex(&metadata(&mut entity)), vectors::S1C_FIRST);
    entity.set_sneaking(true);
    entity.set_sprinting(true);
    assert_eq!(hex(&metadata(&mut entity)), vectors::S1C_SNEAK_SPRINT);
    let properties = |e: &mut PlayerEntity| EntityProperties {
        entity_id: 300,
        attributes: e.take_dirty_attributes(),
    };
    assert_eq!(hex(&properties(&mut entity)), vectors::S20_SPRINT);
    entity.set_sprinting(false);
    assert_eq!(hex(&properties(&mut entity)), vectors::S20_STOP);
    assert_eq!(hex(&metadata(&mut entity)), vectors::S1C_STOP);
}
