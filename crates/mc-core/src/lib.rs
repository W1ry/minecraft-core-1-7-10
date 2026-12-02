//! `mc-core` — foundation crate of the Minecraft 1.7.10 headless core rewrite.
//!
//! Owns math (`MathHelper`, `Vec3`, `AxisAlignedBB`), the Java `Random` LCG,
//! binary NBT, chat components, JSON helpers and `CryptManager`
//! (RSA-1024, AES/CFB8, Mojang SHA-1 hex digest). It depends on no other
//! workspace crate; every other crate depends on it.
//!
//! Specification: `docs/rust-migration/04_Modules/Core_and_NBT.md`.

pub mod chat;
pub mod chunk;
pub mod crypto;
pub mod data_watcher;
pub mod error;
pub mod java_date;
pub mod java_fmt;
pub mod json;
pub mod math;
pub mod nbt;
pub mod profile;
pub mod random;
pub mod registry;
pub mod resource_location;
pub mod util;

pub use error::{CrashCategory, MinecraftError, ReportedException};
pub use profile::{GameProfile, ProfileProperty};
pub use random::JavaRandom;
pub use resource_location::ResourceLocation;

/// Wire protocol version spoken by vanilla 1.7.10 clients.
pub const PROTOCOL_VERSION: i32 = 5;

/// Version name reported in the server list ping (`ServerStatusResponse.version.name`).
pub const MINECRAFT_VERSION: &str = "1.7.10";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_constants_match_vanilla_1_7_10() {
        assert_eq!(PROTOCOL_VERSION, 5);
        assert_eq!(MINECRAFT_VERSION, "1.7.10");
    }
}
