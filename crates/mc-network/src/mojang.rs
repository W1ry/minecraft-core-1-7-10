//! `YggdrasilMinecraftSessionService.hasJoinedServer` over HTTPS.

use std::time::Duration;

use mc_core::{GameProfile, ProfileProperty};
use serde_json::Value;
use uuid::Uuid;

use crate::context::{AuthUnavailable, HasJoinedFuture, SessionService};

/// Production session server endpoint used by authlib 1.5.
pub const HAS_JOINED_URL: &str = "https://sessionserver.mojang.com/session/minecraft/hasJoined";

/// authlib's connect/read timeout.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Mojang session server client.
#[derive(Debug, Clone)]
pub struct MojangSessionService {
    client: reqwest::Client,
    url: String,
}

impl MojangSessionService {
    /// Client for the production endpoint.
    pub fn new() -> Result<Self, AuthUnavailable> {
        Self::with_url(HAS_JOINED_URL)
    }

    /// Client for another endpoint (tests, proxies).
    pub fn with_url(url: impl Into<String>) -> Result<Self, AuthUnavailable> {
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| AuthUnavailable(e.to_string()))?;
        Ok(Self {
            client,
            url: url.into(),
        })
    }

    async fn request(
        &self,
        username: &str,
        server_hash: &str,
    ) -> Result<Option<GameProfile>, AuthUnavailable> {
        let url = has_joined_url(&self.url, username, server_hash);
        let unavailable = |e: reqwest::Error| {
            AuthUnavailable(format!("Cannot contact authentication server: {e}"))
        };
        // authlib reads the error stream for non-2xx responses, so the body
        // is interpreted the same way whatever the status code.
        let body = self
            .client
            .get(url)
            .send()
            .await
            .map_err(unavailable)?
            .text()
            .await
            .map_err(unavailable)?;
        parse_has_joined(&body, username)
    }
}

impl SessionService for MojangSessionService {
    fn has_joined<'a>(&'a self, username: &'a str, server_hash: &'a str) -> HasJoinedFuture<'a> {
        Box::pin(self.request(username, server_hash))
    }
}

/// `HttpAuthenticationService.buildQuery` + `concatenateURL`.
#[must_use]
pub fn has_joined_url(base: &str, username: &str, server_hash: &str) -> String {
    format!(
        "{base}?username={}&serverId={}",
        url_encode(username),
        url_encode(server_hash)
    )
}

/// `URLEncoder.encode(s, "UTF-8")`: unreserved `A-Za-z0-9.-*_`, space as
/// `+`, everything else `%XX` (upper-case) per UTF-8 byte.
fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(char::from(b))
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Interprets a `hasJoined` response body like authlib:
/// - empty body (HTTP 204) -> `None` (invalid session);
/// - JSON with a non-blank `error` -> `None` (`AuthenticationException`);
/// - JSON with an `id` -> profile named after the *login* name, with
///   the signed `properties`;
/// - anything unparseable -> [`AuthUnavailable`].
pub fn parse_has_joined(
    body: &str,
    login_name: &str,
) -> Result<Option<GameProfile>, AuthUnavailable> {
    if body.trim().is_empty() {
        return Ok(None);
    }
    let bad = |what: &str| AuthUnavailable(format!("Cannot contact authentication server: {what}"));
    let json: Value = serde_json::from_str(body).map_err(|e| bad(&e.to_string()))?;
    let Some(obj) = json.as_object() else {
        return Err(bad("response is not a JSON object"));
    };
    if obj
        .get("error")
        .and_then(Value::as_str)
        .is_some_and(|e| !e.trim().is_empty())
    {
        return Ok(None);
    }
    let Some(id) = obj.get("id").and_then(Value::as_str) else {
        return Ok(None);
    };
    let id = Uuid::try_parse(id).map_err(|_| bad("malformed profile id"))?;
    let mut properties = Vec::new();
    if let Some(Value::Array(list)) = obj.get("properties") {
        for p in list {
            let field = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_owned);
            let (Some(name), Some(value)) = (field("name"), field("value")) else {
                return Err(bad("malformed profile property"));
            };
            properties.push(ProfileProperty {
                name,
                value,
                signature: field("signature"),
            });
        }
    }
    Ok(Some(GameProfile {
        id: Some(id),
        name: login_name.to_owned(),
        properties,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_encoding() {
        assert_eq!(
            has_joined_url(
                "https://x/hasJoined",
                "Notch",
                "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28"
            ),
            "https://x/hasJoined?username=Notch&serverId=-7c9d5b0044c130109a5d7b5fb5c317c02b4e28"
        );
        assert_eq!(url_encode("a b+é"), "a+b%2B%C3%A9");
    }

    #[test]
    fn parses_profile_with_properties() {
        let body = r#"{"id":"069a79f444e94726a5befca90e38aaf5","name":"notch","properties":[{"name":"textures","value":"e30=","signature":"c2ln"}]}"#;
        let p = parse_has_joined(body, "Notch").unwrap().unwrap();
        assert_eq!(
            p.id,
            Some(Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap())
        );
        assert_eq!(p.name, "Notch", "authlib keeps the login name");
        assert_eq!(p.properties[0].signature.as_deref(), Some("c2ln"));
    }

    #[test]
    fn invalid_session_and_outage() {
        assert_eq!(parse_has_joined("", "Notch").unwrap(), None);
        assert_eq!(
            parse_has_joined(
                r#"{"error":"ForbiddenOperationException","errorMessage":"x"}"#,
                "Notch"
            )
            .unwrap(),
            None
        );
        assert!(parse_has_joined("<html>503</html>", "Notch").is_err());
        assert!(parse_has_joined(r#"{"id":"not-a-uuid"}"#, "Notch").is_err());
    }
}
