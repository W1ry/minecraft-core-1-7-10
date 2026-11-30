//! `net.minecraft.util.ResourceLocation` — a `domain:path` identifier.

use std::fmt;

/// Default domain used when none is given.
pub const DEFAULT_DOMAIN: &str = "minecraft";

/// A namespaced identifier such as `minecraft:stone`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceLocation {
    domain: String,
    path: String,
}

impl ResourceLocation {
    /// `new ResourceLocation(domain, path)`: an empty domain falls back to
    /// `"minecraft"`. The domain is kept verbatim (no lower-casing).
    pub fn new(domain: &str, path: impl Into<String>) -> Self {
        let domain = if domain.is_empty() {
            DEFAULT_DOMAIN.to_owned()
        } else {
            domain.to_owned()
        };
        Self {
            domain,
            path: path.into(),
        }
    }

    /// `new ResourceLocation("domain:path")`.
    ///
    /// Java quirk preserved: the text before the first `:` only becomes the
    /// domain when it is longer than one UTF-16 unit (`indexOf(':') > 1`), so
    /// `"a:b"` and `":b"` both parse as `minecraft:b`. The domain is
    /// lower-cased; the path is not.
    pub fn parse(s: &str) -> Self {
        match s.find(':') {
            Some(idx) => {
                let prefix = &s[..idx];
                let domain = if prefix.encode_utf16().count() > 1 {
                    prefix.to_lowercase()
                } else {
                    DEFAULT_DOMAIN.to_owned()
                };
                Self {
                    domain,
                    path: s[idx + 1..].to_owned(),
                }
            }
            None => Self {
                domain: DEFAULT_DOMAIN.to_owned(),
                path: s.to_owned(),
            },
        }
    }

    /// `getResourceDomain()`.
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// `getResourcePath()`.
    pub fn path(&self) -> &str {
        &self.path
    }
}

impl fmt::Display for ResourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.domain, self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_matches_java_constructor() {
        let cases = [
            ("stone", "minecraft:stone"),
            ("minecraft:stone", "minecraft:stone"),
            ("TestMod:Ruby_Ore", "testmod:Ruby_Ore"),
            ("a:b", "minecraft:b"),
            (":b", "minecraft:b"),
            ("ab:", "ab:"),
            ("x:y:z", "minecraft:y:z"),
            ("mod:y:z", "mod:y:z"),
        ];
        for (input, want) in cases {
            assert_eq!(ResourceLocation::parse(input).to_string(), want, "{input}");
        }
    }

    #[test]
    fn two_arg_constructor_defaults_empty_domain() {
        assert_eq!(
            ResourceLocation::new("", "air").to_string(),
            "minecraft:air"
        );
        assert_eq!(ResourceLocation::new("Mod", "x").domain(), "Mod");
    }
}
