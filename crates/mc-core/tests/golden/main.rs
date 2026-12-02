//! Golden-vector parity tests for `mc-core`.
//!
//! Every expected value in `vectors.rs` was produced by the vanilla 1.7.10
//! classes running on a JVM (see `tools/golden-java/`), so these tests prove
//! bit-for-bit parity rather than self-consistency.

#[rustfmt::skip]
mod vectors;

use mc_core::chat::{
    ChatComponent, ChatFormatting, ChatStyle, ClickAction, HoverAction, TranslationArg, Translator,
    filter_allowed_characters,
};
use mc_core::crypto::{
    Aes128Cfb8Decryptor, Aes128Cfb8Encryptor, ServerKeyPair, decode_public_key, server_hash_hex,
    sha1_java_hex,
};
use mc_core::java_fmt::{double_to_string, float_to_string};
use mc_core::math::{
    self, AxisAlignedBB, ChunkCoordIntPair, ChunkCoordinates, ChunkPosition, Vec3,
};
use mc_core::nbt::{self, NbtCompound, NbtList, NbtSizeTracker, Tag, mutf8};
use mc_core::random::fdlibm_log;
use mc_core::util::{offline_player_uuid, strip_control_codes, ticks_to_elapsed_time};
use mc_core::{JavaRandom, ResourceLocation};
use rsa::pkcs8::DecodePrivateKey;
use vectors::*;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("valid hex"))
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Exact `Math.pow(2, k)` for integer `k` (including subnormals and zero).
fn pow2(k: i32) -> f64 {
    match k {
        k if k > 1023 => f64::INFINITY,
        k if k >= -1022 => f64::from_bits(((k + 1023) as u64) << 52),
        k if k >= -1074 => f64::from_bits(1_u64 << (k + 1074)),
        _ => 0.0,
    }
}

/// `StatCollector` backed by the en_US entries the Java generator consulted.
struct Lang;

impl Translator for Lang {
    fn translate_to_local(&self, key: &str) -> String {
        LANG.iter()
            .find(|(k, _)| *k == key)
            .map_or_else(|| key.to_owned(), |(_, v)| (*v).to_owned())
    }
}

// ---------------------------------------------------------------- random

#[test]
fn java_random_sequences() {
    for case in RANDOM_CASES {
        let mut r = JavaRandom::new(case.seed);
        assert_eq!(r.next_int(), case.next_int, "seed {}", case.seed);
        assert_eq!(r.next_int_bounded(100), case.next_int_100);
        assert_eq!(r.next_int_bounded(16), case.next_int_16);
        assert_eq!(r.next_int_bounded((1 << 30) + 1), case.next_int_big);
        assert_eq!(r.next_long(), case.next_long);
        assert_eq!(r.next_boolean(), case.next_boolean);
        assert_eq!(r.next_float().to_bits(), case.next_float_bits);
        assert_eq!(r.next_double().to_bits(), case.next_double_bits);
        for g in case.gaussian_bits {
            assert_eq!(r.next_gaussian().to_bits(), g, "seed {}", case.seed);
        }
        let mut bytes = [0_u8; 7];
        r.next_bytes(&mut bytes);
        assert_eq!(hex(&bytes), case.bytes);
    }
}

#[test]
fn golden_java_random_spec_vector() {
    // 05_Testing_and_Verification.md: JavaRandom::new(12345) -> 5 x next_int(100).
    let mut r = JavaRandom::new(12345);
    let got: Vec<i32> = (0..5).map(|_| r.next_int_bounded(100)).collect();
    assert_eq!(got, [51, 80, 41, 28, 55]);
}

#[test]
fn gaussian_stream_matches() {
    let mut r = JavaRandom::new(42);
    let mut h = FNV_OFFSET;
    for _ in 0..10_000 {
        h = fnv(h, &r.next_gaussian().to_bits().to_be_bytes());
    }
    assert_eq!(h, GAUSSIAN_42_X10000_FNV);
}

#[test]
fn strict_math_log_matches_fdlibm() {
    for (x, want) in STRICT_LOG_SAMPLES {
        assert_eq!(
            fdlibm_log(f64::from_bits(*x)).to_bits(),
            *want,
            "log({})",
            f64::from_bits(*x)
        );
    }
    let mut r = JavaRandom::new(7);
    let mut h = FNV_OFFSET;
    for _ in 0..200_000 {
        let d = r.next_double();
        let k = r.next_int_bounded(2100) - 1080;
        h = fnv(h, &fdlibm_log(d * pow2(k)).to_bits().to_be_bytes());
    }
    assert_eq!(h, STRICT_LOG_FNV);
}

#[test]
fn random_integer_in_range() {
    let mut r = JavaRandom::new(99);
    let got: Vec<i32> = (0..8)
        .map(|_| math::get_random_integer_in_range(&mut r, -5, 5))
        .collect();
    assert_eq!(got, RANDOM_INT_IN_RANGE_99);
}

// ---------------------------------------------------------------- math

#[test]
fn sin_table_is_bit_identical() {
    let mut h = FNV_OFFSET;
    for v in math::SIN_TABLE.iter() {
        h = fnv(h, &v.to_bits().to_be_bytes());
    }
    assert_eq!(h, SIN_TABLE_FNV);
    for (a, s, c) in SIN_COS_SAMPLES {
        let a = f32::from_bits(*a);
        assert_eq!(math::sin(a).to_bits(), *s, "sin({a})");
        assert_eq!(math::cos(a).to_bits(), *c, "cos({a})");
    }
}

#[test]
fn double_to_int_conversions() {
    for (x, floor, floor_long, ceil, trunc, abs_floor) in DOUBLE_INT_SAMPLES {
        let x = f64::from_bits(*x);
        assert_eq!(math::floor_double(x), *floor, "floor_double({x})");
        assert_eq!(
            math::floor_double_long(x),
            *floor_long,
            "floor_double_long({x})"
        );
        assert_eq!(
            math::ceiling_double_int(x),
            *ceil,
            "ceiling_double_int({x})"
        );
        assert_eq!(
            math::truncate_double_to_int(x),
            *trunc,
            "truncateDoubleToInt({x})"
        );
        assert_eq!(math::abs_floor(x), *abs_floor, "func_154353_e({x})");
    }
    for (x, floor, ceil) in FLOAT_INT_SAMPLES {
        let x = f32::from_bits(*x);
        assert_eq!(math::floor_float(x), *floor, "floor_float({x})");
        assert_eq!(math::ceiling_float_int(x), *ceil, "ceiling_float_int({x})");
    }
}

#[test]
fn integer_helpers() {
    for (v, b, want) in BUCKET_INT {
        assert_eq!(math::bucket_int(*v, *b), *want, "bucketInt({v}, {b})");
    }
    for (x, pow2, log2, abs) in INT_POW2_SAMPLES {
        assert_eq!(
            math::round_up_to_power_of_two(*x),
            *pow2,
            "roundUpToPowerOfTwo({x})"
        );
        assert_eq!(
            math::calculate_log_base_two(*x),
            *log2,
            "calculateLogBaseTwo({x})"
        );
        assert_eq!(math::abs_int(*x), *abs, "abs_int({x})");
    }
    for (v, i, want) in ROUND_UP {
        assert_eq!(math::round_up(*v, *i), *want, "func_154354_b({v}, {i})");
    }
    for (a, want) in WRAP_ANGLE_FLOAT {
        assert_eq!(
            math::wrap_angle_to_180_float(f32::from_bits(*a)).to_bits(),
            *want,
            "wrapAngleTo180_float({})",
            f32::from_bits(*a)
        );
    }
}

#[test]
fn coordinate_hashes_and_packing() {
    for (x, y, z, h) in CHUNK_COORDINATES_HASH {
        assert_eq!(
            ChunkCoordinates::new(*x, *y, *z).java_hash_code(),
            *h,
            "({x},{y},{z})"
        );
    }
    for (x, y, z, h) in CHUNK_POSITION_HASH {
        assert_eq!(
            ChunkPosition::new(*x, *y, *z).java_hash_code(),
            *h,
            "({x},{y},{z})"
        );
    }
    for (x, z, packed, h) in CHUNK_PAIR {
        assert_eq!(
            ChunkCoordIntPair::chunk_xz_to_long(*x, *z),
            *packed,
            "({x},{z})"
        );
        assert_eq!(
            ChunkCoordIntPair::new(*x, *z).java_hash_code(),
            *h,
            "({x},{z})"
        );
    }
}

#[test]
fn aabb_and_vec3_geometry() {
    let unit = AxisAlignedBB::new(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    for (ray, want) in INTERCEPTS {
        let got = unit.calculate_intercept(
            Vec3::new(ray[0], ray[1], ray[2]),
            Vec3::new(ray[3], ray[4], ray[5]),
        );
        let got = got.map(|i| {
            (
                i.side_hit,
                [
                    i.hit_vec.x.to_bits(),
                    i.hit_vec.y.to_bits(),
                    i.hit_vec.z.to_bits(),
                ],
            )
        });
        assert_eq!(got, *want, "ray {ray:?}");
    }

    let p = AxisAlignedBB::new(-0.3, 1.25, 0.2, 0.3, 3.05, 0.8);
    let side = AxisAlignedBB::new(1.1, 0.2, 0.2, 1.7, 2.0, 0.8);
    assert_eq!(
        [
            unit.calculate_y_offset(&p, -0.5).to_bits(),
            unit.calculate_x_offset(&side, -0.5).to_bits(),
            unit.calculate_z_offset(&side, -0.5).to_bits(),
        ],
        COLLISION_OFFSETS
    );

    let mut v = Vec3::new(1.5, -2.25, 3.0);
    v.rotate_around_y(0.7);
    v.rotate_around_x(-1.3);
    v.rotate_around_z(2.9);
    assert_eq!([v.x.to_bits(), v.y.to_bits(), v.z.to_bits()], VEC3_ROTATED);
    let n = Vec3::new(3.0, 4.0, 12.0).normalize();
    assert_eq!(
        [n.x.to_bits(), n.y.to_bits(), n.z.to_bits()],
        VEC3_NORMALIZED
    );
    assert_eq!(
        Vec3::new(0.1, 0.2, 0.3)
            .distance_to(Vec3::new(7.7, -8.8, 9.9))
            .to_bits(),
        VEC3_DISTANCE
    );
}

// ---------------------------------------------------------------- strings

#[test]
fn string_helpers() {
    for (input, want) in RESOURCE_LOCATIONS {
        assert_eq!(
            ResourceLocation::parse(input).to_string(),
            *want,
            "{input:?}"
        );
    }
    for (ticks, want) in ELAPSED_TIME {
        assert_eq!(ticks_to_elapsed_time(*ticks), *want, "{ticks}");
    }
    for (input, want) in STRIP_CONTROL_CODES {
        assert_eq!(strip_control_codes(input), *want, "{input:?}");
    }
    assert_eq!(
        filter_allowed_characters(FILTER_ALLOWED.0),
        FILTER_ALLOWED.1
    );
}

#[test]
fn java_number_formatting() {
    for (bits, want) in DOUBLE_TO_STRING {
        assert_eq!(double_to_string(f64::from_bits(*bits)), *want);
    }
    for (bits, want) in FLOAT_TO_STRING {
        assert_eq!(float_to_string(f32::from_bits(*bits)), *want);
    }
    let mut r = JavaRandom::new(3);
    let mut h = FNV_OFFSET;
    for _ in 0..20_000 {
        let d = f64::from_bits(r.next_long() as u64);
        let f = f32::from_bits(r.next_int() as u32);
        h = fnv(h, double_to_string(d).as_bytes());
        h = fnv(h, float_to_string(f).as_bytes());
    }
    assert_eq!(h, NUMBER_TO_STRING_FNV);
}

#[test]
fn modified_utf8_matches_write_utf() {
    for (s, want) in WRITE_UTF {
        let mut out = Vec::new();
        mutf8::write_utf(&mut out, s).expect("encodable");
        assert_eq!(hex(&out), *want, "{s:?}");
        let back = mutf8::read_utf(&mut out.as_slice()).expect("decodable");
        assert_eq!(back.text, *s);
    }
}

// ---------------------------------------------------------------- nbt

#[test]
fn nbt_sample_round_trips_byte_for_byte() {
    let raw = unhex(NBT_SAMPLE);
    let mut tracker = NbtSizeTracker::new(nbt::NETWORK_NBT_LIMIT);
    let c = nbt::read_with_tracker(raw.as_slice(), &mut tracker).expect("vanilla NBT parses");
    assert_eq!(tracker.space_read(), NBT_SAMPLE_SPACE_READ);
    let mut out = Vec::new();
    nbt::write(&c, &mut out).expect("write");
    assert_eq!(hex(&out), NBT_SAMPLE);

    for (key, b, s, i, l, f, d, string) in NBT_GETTERS {
        assert_eq!(c.get_byte(key), *b, "getByte({key})");
        assert_eq!(c.get_short(key), *s, "getShort({key})");
        assert_eq!(c.get_int(key), *i, "getInteger({key})");
        assert_eq!(c.get_long(key), *l, "getLong({key})");
        assert_eq!(c.get_float(key).to_bits(), *f, "getFloat({key})");
        assert_eq!(c.get_double(key).to_bits(), *d, "getDouble({key})");
        if *string != "<map-order>" {
            assert_eq!(c.get_string(key), *string, "getString({key})");
        }
    }

    let gz = nbt::compress(&c).expect("compress");
    assert_eq!(nbt::read_compressed(gz.as_slice()).expect("gunzip"), c);
}

#[test]
fn nbt_to_string_formats() {
    let tags = [
        Tag::Byte(1),
        Tag::Short(-2),
        Tag::Int(3),
        Tag::Long(4),
        Tag::Float(5.5),
        Tag::Double(6.0),
        Tag::ByteArray(vec![0; 3]),
        Tag::String("s\"q".into()),
        Tag::IntArray(vec![1, 2]),
        Tag::Float(1e10),
        Tag::Double(1e-5),
    ];
    for (tag, want) in tags.into_iter().zip(NBT_TO_STRING) {
        let mut one = NbtCompound::new();
        one.insert("k", tag.clone());
        let mut list = NbtList::new();
        list.push(tag);
        let mut wrap = NbtCompound::new();
        wrap.set_list("l", list);
        assert_eq!(format!("{one}|{wrap}"), *want);
    }
}

#[test]
fn nbt_network_size_limit() {
    for (n, ok) in NBT_TRACKER_LIMIT {
        let mut c = NbtCompound::new();
        c.set_byte_array("a", vec![0; *n as usize]);
        let gz = nbt::compress(&c).expect("compress");
        let result = nbt::decompress(&gz, &mut NbtSizeTracker::new(nbt::NETWORK_NBT_LIMIT));
        assert_eq!(result.is_ok(), *ok, "byte array of {n}");
    }
    // 05_Testing_and_Verification.md NBTSizeTracker quirk.
    assert!(
        NbtSizeTracker::new(2_097_152)
            .add_space_read(16_777_216)
            .is_ok()
    );
    assert!(
        NbtSizeTracker::new(2_097_152)
            .add_space_read(16_777_224)
            .is_err()
    );
}

// ---------------------------------------------------------------- chat

fn built_components() -> Vec<ChatComponent> {
    let plain = ChatComponent::text("plain <&> 'q' = \"x\"");

    let mut styled = ChatComponent::text("Hello").with_style(
        ChatStyle::default()
            .with_color(ChatFormatting::Gold)
            .with_bold(true)
            .with_italic(false)
            .with_click_event(ClickAction::RunCommand, "/spawn")
            .with_hover_event(HoverAction::ShowText, ChatComponent::text("tip")),
    );
    styled.append_text("!");
    let mut child = ChatComponent::text("B").with_style(
        ChatStyle::default()
            .with_underlined(true)
            .with_strikethrough(true)
            .with_obfuscated(true),
    );
    child.append_text("C");
    styled.append_sibling(child);

    let arg = ChatComponent::text("Steve").with_color(ChatFormatting::Aqua);
    let tr = ChatComponent::translation(
        "chat.type.text",
        vec![
            arg.clone().into(),
            "hello".into(),
            TranslationArg::Text(42.to_string()),
        ],
    );

    let mut fmt =
        ChatComponent::translation("<%s> %2$s and %1$s (100%%)", vec![arg.into(), "x".into()])
            .with_color(ChatFormatting::Yellow);
    fmt.append_text(" end");

    let join = ChatComponent::translation("multiplayer.player.joined", vec!["Alex".into()])
        .with_color(ChatFormatting::Yellow);

    let mut root = ChatComponent::text("").with_color(ChatFormatting::Red);
    let inner = ChatComponent::translation(
        "death.attack.%s",
        vec![ChatComponent::text("Zombie").into()],
    )
    .with_style(ChatStyle::default().with_bold(true));
    root.append_sibling(inner);
    root.append_text("tail");

    vec![plain, styled, tr, fmt, join, root]
}

#[test]
fn chat_components_built_like_java() {
    let built = built_components();
    assert_eq!(built.len(), CHAT_BUILT.len());
    for (c, (json, unformatted, formatted)) in built.iter().zip(CHAT_BUILT) {
        assert_eq!(c.to_json(), *json);
        assert_eq!(
            c.unformatted_text(&Lang).expect("formats"),
            *unformatted,
            "{json}"
        );
        assert_eq!(
            c.formatted_text(&Lang).expect("formats"),
            *formatted,
            "{json}"
        );
        let back = ChatComponent::from_json(json)
            .expect("parses")
            .expect("non-null");
        assert_eq!(back.to_json(), *json, "re-serialization of {json}");
    }
}

#[test]
fn chat_components_parsed_like_java() {
    for (input, json, unformatted, formatted) in CHAT_PARSED {
        let c = ChatComponent::from_json(input)
            .expect("parses")
            .expect("non-null");
        assert_eq!(c.to_json(), *json, "{input}");
        assert_eq!(
            c.unformatted_text(&Lang).expect("formats"),
            *unformatted,
            "{input}"
        );
        assert_eq!(
            c.formatted_text(&Lang).expect("formats"),
            *formatted,
            "{input}"
        );
    }
    for input in CHAT_INVALID {
        assert!(
            ChatComponent::from_json(input).is_err(),
            "{input} must be rejected"
        );
    }
}

#[test]
fn gson_html_safe_escaping() {
    assert_eq!(
        mc_core::json::to_gson_string(&serde_json::Value::String(GSON_ESCAPES.0.to_owned())),
        GSON_ESCAPES.1
    );
}

// ---------------------------------------------------------------- crypto

#[test]
fn mojang_hashes_and_offline_uuids() {
    for (name, want) in SHA1_HEX {
        assert_eq!(sha1_java_hex(name.as_bytes()), *want, "{name}");
    }
    for (name, want) in OFFLINE_UUIDS {
        assert_eq!(offline_player_uuid(name).to_string(), *want, "{name}");
    }
}

#[test]
fn rsa_interop_with_java_keys() {
    let private = rsa::RsaPrivateKey::from_pkcs8_der(&unhex(RSA_PRIVATE_PKCS8)).expect("PKCS#8");
    let pair = ServerKeyPair::from_private_key(private).expect("key pair");
    // Our X.509 encoding is byte-identical to `PublicKey.getEncoded()`.
    assert_eq!(hex(pair.public_key_der()), RSA_PUBLIC_X509);
    assert_eq!(
        &decode_public_key(&unhex(RSA_PUBLIC_X509)).expect("decode"),
        pair.public_key()
    );
    let secret = pair
        .decrypt_shared_key(&unhex(RSA_ENCRYPTED_SECRET))
        .expect("decrypts Java ciphertext");
    assert_eq!(hex(&secret), RSA_SECRET);
    for (server_id, want) in SERVER_HASHES {
        assert_eq!(
            server_hash_hex(server_id, pair.public_key_der(), &secret),
            *want,
            "serverId {server_id:?}"
        );
    }
}

#[test]
fn aes_cfb8_matches_java_cipher() {
    let key = [0x01_u8; 16];
    let mut plain: Vec<u8> = (0..300_u32).map(|i| (i * 7) as u8).collect();
    plain[..5].copy_from_slice(&[5, 0, 1, 2, 3]);
    let expected = unhex(AES_CFB8_CIPHERTEXT);

    for split in [1_usize, 2, 5, 17, 299] {
        let mut buf = plain.clone();
        let mut enc = Aes128Cfb8Encryptor::new(&key);
        let (a, b) = buf.split_at_mut(split);
        enc.encrypt(a);
        enc.encrypt(b);
        assert_eq!(buf, expected, "split at {split}");

        let mut dec = Aes128Cfb8Decryptor::new(&key);
        let (a, b) = buf.split_at_mut(300 - split);
        dec.decrypt(a);
        dec.decrypt(b);
        assert_eq!(buf, plain);
    }
}
