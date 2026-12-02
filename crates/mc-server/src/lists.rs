//! The dedicated server's player lists (`DedicatedPlayerList`): bans, IP
//! bans, operators and the whitelist, plus the login admission rules
//! (`ServerConfigurationManager.allowUserToConnect`).

use std::io;
use std::net::SocketAddr;
use std::path::Path;

use mc_core::GameProfile;
use mc_core::java_date;
use mc_storage::user_list::{
    BANNED_IPS_FILE, BANNED_PLAYERS_FILE, ListEntry, ListProfile, OPS_FILE, UserListError,
    WHITELIST_FILE, address_key,
};
use mc_storage::{IpBan, OpEntry, PlayerBan, UserList, WhitelistEntry};
use tracing::warn;

/// All four lists.
#[derive(Debug)]
pub struct ServerLists {
    /// `banned-players.json`.
    pub bans: UserList<PlayerBan>,
    /// `banned-ips.json`.
    pub ip_bans: UserList<IpBan>,
    /// `ops.json`.
    pub ops: UserList<OpEntry>,
    /// `whitelist.json`.
    pub whitelist: UserList<WhitelistEntry>,
    /// `white-list` property (`whiteListEnforced`).
    pub whitelist_enforced: bool,
}

fn load_and_save<E: ListEntry>(
    list: &mut UserList<E>,
    what: &str,
    now: i64,
) -> Result<(), UserListError> {
    if !list.load(now)? {
        warn!(
            "Failed to load {what}: {} does not exist",
            list.path().display()
        );
    }
    // Vanilla rewrites every list at startup, which also creates missing files.
    if let Err(e) = list.save() {
        warn!("Failed to save {what}: {e}");
    }
    Ok(())
}

impl ServerLists {
    /// `DedicatedPlayerList` construction: load each list from `dir` and
    /// write it back. A file that is not valid JSON aborts startup, as
    /// vanilla's Gson exception does.
    pub fn load(dir: &Path, whitelist_enforced: bool) -> io::Result<Self> {
        let now = java_date::now_millis();
        let mut lists = Self {
            bans: UserList::new(dir.join(BANNED_PLAYERS_FILE)),
            ip_bans: UserList::new(dir.join(BANNED_IPS_FILE)),
            ops: UserList::new(dir.join(OPS_FILE)),
            whitelist: UserList::new(dir.join(WHITELIST_FILE)),
            whitelist_enforced,
        };
        let abort = |e: UserListError| io::Error::other(e.to_string());
        load_and_save(&mut lists.bans, "user banlist", now).map_err(abort)?;
        load_and_save(&mut lists.ip_bans, "ip banlist", now).map_err(abort)?;
        load_and_save(&mut lists.ops, "operators list", now).map_err(abort)?;
        load_and_save(&mut lists.whitelist, "white-list", now).map_err(abort)?;
        Ok(lists)
    }

    /// `canJoin`: whitelist off, operator, or whitelisted.
    #[must_use]
    pub fn can_join(&self, profile: &GameProfile) -> bool {
        let Some(id) = profile.id else {
            return !self.whitelist_enforced;
        };
        !self.whitelist_enforced || self.ops.contains_id(id) || self.whitelist.contains_id(id)
    }

    /// `allowUserToConnect` minus the player limit: ban, whitelist, IP ban.
    ///
    /// Vanilla tests bans with `hasEntry` (ignoring expiry) and then reads
    /// them with `getEntry` (which deletes expired ones), so a player whose
    /// ban has expired hits a `NullPointerException` ("Internal server
    /// error"). Here an expired ban is removed and the player admitted.
    pub fn check(
        &mut self,
        address: SocketAddr,
        profile: &GameProfile,
        now: i64,
    ) -> Option<String> {
        if let Some(id) = profile.id
            && let Some(ban) = self.bans.get(&ListProfile::key_for(id), now)
        {
            let mut text = format!(
                "You are banned from this server!\nReason: {}",
                ban.ban.reason
            );
            if let Some(expires) = ban.ban.expires {
                text.push_str(&format!(
                    "\nYour ban will be removed on {}",
                    java_date::format_at(expires)
                ));
            }
            return Some(text);
        }
        if !self.can_join(profile) {
            return Some("You are not white-listed on this server!".into());
        }
        if let Some(ban) = self.ip_bans.get(&address_key(address), now) {
            let mut text = format!(
                "Your IP address is banned from this server!\nReason: {}",
                ban.ban.reason
            );
            if let Some(expires) = ban.ban.expires {
                text.push_str(&format!(
                    "\nYour ban will be removed on {}",
                    java_date::format_at(expires)
                ));
            }
            return Some(text);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_storage::user_list::BanDetails;
    use uuid::Uuid;

    fn lists() -> ServerLists {
        let dir = std::env::temp_dir().join(format!(
            "mc-srv-lists-{}-{}",
            std::process::id(),
            java_date::now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        ServerLists::load(&dir, false).unwrap()
    }

    fn profile(n: u128, name: &str) -> GameProfile {
        GameProfile {
            id: Some(Uuid::from_u128(n)),
            name: name.into(),
            properties: Vec::new(),
        }
    }

    #[test]
    fn admission_messages() {
        let mut l = lists();
        for f in [
            BANNED_PLAYERS_FILE,
            BANNED_IPS_FILE,
            OPS_FILE,
            WHITELIST_FILE,
        ] {
            assert!(
                l.bans.path().with_file_name(f).is_file(),
                "{f} created at startup"
            );
        }
        let addr: SocketAddr = "10.0.0.7:5000".parse().unwrap();
        let now = java_date::parse_zoned("2026-01-01 00:00:00 +0000").unwrap();
        let (a, b) = (profile(1, "A"), profile(2, "B"));
        assert_eq!(l.check(addr, &a, now), None);

        l.bans
            .add(PlayerBan {
                profile: ListProfile {
                    id: Uuid::from_u128(1),
                    name: "A".into(),
                },
                ban: BanDetails::new(now, None, Some(now + 3_600_000), Some("spam".into())),
            })
            .unwrap();
        assert_eq!(
            l.check(addr, &a, now).as_deref(),
            Some(
                "You are banned from this server!\nReason: spam\nYour ban will be removed on 2026-01-01 at 01:00:00 UTC"
            )
        );
        assert_eq!(
            l.check(addr, &a, now + 7_200_000),
            None,
            "expired ban lets the player in"
        );
        assert!(l.bans.is_empty());

        l.whitelist_enforced = true;
        assert_eq!(
            l.check(addr, &b, now).as_deref(),
            Some("You are not white-listed on this server!")
        );
        l.ops
            .add(OpEntry {
                profile: ListProfile {
                    id: Uuid::from_u128(2),
                    name: "B".into(),
                },
                level: 4,
            })
            .unwrap();
        assert_eq!(
            l.check(addr, &b, now),
            None,
            "operators bypass the whitelist"
        );

        l.ip_bans
            .add(IpBan {
                ip: "10.0.0.7".into(),
                ban: BanDetails::new(now, None, None, None),
            })
            .unwrap();
        assert_eq!(
            l.check(addr, &b, now).as_deref(),
            Some("Your IP address is banned from this server!\nReason: Banned by an operator.")
        );
    }
}
