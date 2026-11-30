//! `ServerStatusResponse`: the JSON body of `S00PacketServerInfo`.
//!
//! Serialisation follows the vanilla Gson adapters: keys in the order
//! `description`, `players` (`max`, `online`, `sample[{id, name}]`),
//! `version` (`name`, `protocol`), `favicon`; absent parts are omitted, an
//! empty sample list is omitted, and strings use Gson's HTML-safe escaping.

use mc_core::chat::ChatComponent;
use mc_core::json::to_gson_string;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::error::ProtocolError;

/// One `players.sample` entry (`GameProfile`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SamplePlayer {
    /// Profile id; vanilla writes `""` when it is `null`.
    pub id: Option<Uuid>,
    /// Player name.
    pub name: String,
}

/// `ServerStatusResponse.PlayerCountData`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerCountData {
    /// `max`.
    pub max: i32,
    /// `online`.
    pub online: i32,
    /// `sample` (omitted from JSON when empty).
    pub sample: Vec<SamplePlayer>,
}

/// `ServerStatusResponse.MinecraftProtocolVersionIdentifier`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionInfo {
    /// `name` (`"1.7.10"`).
    pub name: String,
    /// `protocol` (`5`).
    pub protocol: i32,
}

/// `ServerStatusResponse`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ServerStatusResponse {
    /// `description` (the MOTD component).
    pub description: Option<ChatComponent>,
    /// `players`.
    pub players: Option<PlayerCountData>,
    /// `version`.
    pub version: Option<VersionInfo>,
    /// `favicon` (`data:image/png;base64,…`).
    pub favicon: Option<String>,
}

impl ServerStatusResponse {
    /// The Gson JSON tree.
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        let mut root = Map::new();
        if let Some(description) = &self.description {
            root.insert("description".into(), description.to_json_value());
        }
        if let Some(players) = &self.players {
            let mut p = Map::new();
            p.insert("max".into(), players.max.into());
            p.insert("online".into(), players.online.into());
            if !players.sample.is_empty() {
                let sample = players
                    .sample
                    .iter()
                    .map(|s| {
                        let mut o = Map::new();
                        let id = s.id.map(|u| u.hyphenated().to_string()).unwrap_or_default();
                        o.insert("id".into(), id.into());
                        o.insert("name".into(), s.name.clone().into());
                        Value::Object(o)
                    })
                    .collect();
                p.insert("sample".into(), Value::Array(sample));
            }
            root.insert("players".into(), Value::Object(p));
        }
        if let Some(version) = &self.version {
            let mut v = Map::new();
            v.insert("name".into(), version.name.clone().into());
            v.insert("protocol".into(), version.protocol.into());
            root.insert("version".into(), Value::Object(v));
        }
        if let Some(favicon) = &self.favicon {
            root.insert("favicon".into(), favicon.clone().into());
        }
        Value::Object(root)
    }

    /// `GSON.toJson(response)`.
    #[must_use]
    pub fn to_json(&self) -> String {
        to_gson_string(&self.to_json_value())
    }

    /// Parses the status JSON as the vanilla client does.
    ///
    /// Parsing is strict JSON (Gson accepts some lenient syntax); field types
    /// follow `JsonUtils`: strings accept any primitive, integers require numbers.
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let value: Value =
            serde_json::from_str(json).map_err(|e| ProtocolError::InvalidJson(e.to_string()))?;
        let root = expect_object(&value, "status")?;
        let description = match root.get("description") {
            Some(d) => ChatComponent::from_json_value(d)?,
            None => None,
        };
        let players = root
            .get("players")
            .map(|p| {
                let p = expect_object(p, "players")?;
                let mut data = PlayerCountData {
                    max: int_field(p, "max")?,
                    online: int_field(p, "online")?,
                    sample: Vec::new(),
                };
                if let Some(Value::Array(sample)) = p.get("sample") {
                    for (i, entry) in sample.iter().enumerate() {
                        let entry = expect_object(entry, &format!("player[{i}]"))?;
                        let id = string_field(entry, "id")?;
                        let id =
                            Uuid::try_parse(&id).map_err(|_| ProtocolError::InvalidUuid(id))?;
                        data.sample.push(SamplePlayer {
                            id: Some(id),
                            name: string_field(entry, "name")?,
                        });
                    }
                }
                Ok::<_, ProtocolError>(data)
            })
            .transpose()?;
        let version = root
            .get("version")
            .map(|v| {
                let v = expect_object(v, "version")?;
                Ok::<_, ProtocolError>(VersionInfo {
                    name: string_field(v, "name")?,
                    protocol: int_field(v, "protocol")?,
                })
            })
            .transpose()?;
        let favicon = root
            .contains_key("favicon")
            .then(|| string_field(root, "favicon"))
            .transpose()?;
        Ok(Self {
            description,
            players,
            version,
            favicon,
        })
    }
}

fn expect_object<'a>(
    value: &'a Value,
    name: &str,
) -> Result<&'a Map<String, Value>, ProtocolError> {
    value
        .as_object()
        .ok_or_else(|| ProtocolError::InvalidJson(format!("Expected {name} to be a JsonObject")))
}

fn string_field(obj: &Map<String, Value>, key: &str) -> Result<String, ProtocolError> {
    match obj.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        Some(Value::Bool(b)) => Ok(b.to_string()),
        Some(_) => Err(ProtocolError::InvalidJson(format!(
            "Expected {key} to be a string"
        ))),
        None => Err(ProtocolError::InvalidJson(format!(
            "Missing {key}, expected to find a string"
        ))),
    }
}

fn int_field(obj: &Map<String, Value>, key: &str) -> Result<i32, ProtocolError> {
    match obj.get(key) {
        Some(Value::Number(n)) => n
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| ProtocolError::InvalidJson(format!("Expected {key} to be an Int"))),
        Some(_) => Err(ProtocolError::InvalidJson(format!(
            "Expected {key} to be a Int"
        ))),
        None => Err(ProtocolError::InvalidJson(format!(
            "Missing {key}, expected to find a Int"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ServerStatusResponse {
        ServerStatusResponse {
            description: Some(ChatComponent::text("A Minecraft Server")),
            players: Some(PlayerCountData {
                max: 20,
                online: 1,
                sample: vec![SamplePlayer {
                    id: Some(Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef)),
                    name: "Steve".into(),
                }],
            }),
            version: Some(VersionInfo {
                name: "1.7.10".into(),
                protocol: 5,
            }),
            favicon: None,
        }
    }

    #[test]
    fn key_order_and_round_trip() {
        let json = sample().to_json();
        assert_eq!(
            json,
            "{\"description\":\"A Minecraft Server\",\"players\":{\"max\":20,\"online\":1,\
             \"sample\":[{\"id\":\"01234567-89ab-cdef-0123-456789abcdef\",\"name\":\"Steve\"}]},\
             \"version\":{\"name\":\"1.7.10\",\"protocol\":5}}"
        );
        assert_eq!(ServerStatusResponse::from_json(&json).unwrap(), sample());
    }

    #[test]
    fn empty_sample_is_omitted() {
        let mut s = sample();
        s.players.as_mut().unwrap().sample.clear();
        s.description = None;
        s.favicon = Some("data:image/png;base64,AA==".into());
        assert_eq!(
            s.to_json(),
            "{\"players\":{\"max\":20,\"online\":1},\"version\":{\"name\":\"1.7.10\",\"protocol\":5},\
             \"favicon\":\"data:image/png;base64,AA\\u003d\\u003d\"}"
        );
    }
}
