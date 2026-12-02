//! `ChatStyle`, `ClickEvent`, `HoverEvent`.
//!
//! Java chains styles through a mutable `parentStyle` pointer that
//! `appendSibling`/`setChatStyle` keep re-wiring. Here a [`ChatStyle`] only
//! holds its own (explicit) fields; the parent chain is supplied by the
//! component tree during traversal through [`StyleChain`], which yields the
//! same resolved values as Java's getters.

use super::{ChatComponent, ChatFormatting};

/// `ClickEvent.Action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClickAction {
    OpenUrl,
    OpenFile,
    RunCommand,
    TwitchUserInfo,
    SuggestCommand,
}

impl ClickAction {
    const ALL: [ClickAction; 5] = [
        Self::OpenUrl,
        Self::OpenFile,
        Self::RunCommand,
        Self::TwitchUserInfo,
        Self::SuggestCommand,
    ];

    /// `getCanonicalName()`.
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::OpenUrl => "open_url",
            Self::OpenFile => "open_file",
            Self::RunCommand => "run_command",
            Self::TwitchUserInfo => "twitch_user_info",
            Self::SuggestCommand => "suggest_command",
        }
    }

    /// `shouldAllowInChat()`: `open_file` and `twitch_user_info` are dropped
    /// when parsed from JSON.
    pub const fn allowed_in_chat(self) -> bool {
        !matches!(self, Self::OpenFile | Self::TwitchUserInfo)
    }

    /// `getValueByCanonicalName(name)` (case-sensitive).
    pub fn from_canonical_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.canonical_name() == name)
    }
}

/// `HoverEvent.Action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HoverAction {
    ShowText,
    ShowAchievement,
    ShowItem,
}

impl HoverAction {
    const ALL: [HoverAction; 3] = [Self::ShowText, Self::ShowAchievement, Self::ShowItem];

    /// `getCanonicalName()`.
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::ShowText => "show_text",
            Self::ShowAchievement => "show_achievement",
            Self::ShowItem => "show_item",
        }
    }

    /// `shouldAllowInChat()` (all hover actions are allowed).
    pub const fn allowed_in_chat(self) -> bool {
        true
    }

    /// `getValueByCanonicalName(name)` (case-sensitive).
    pub fn from_canonical_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.canonical_name() == name)
    }
}

/// `net.minecraft.event.ClickEvent`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClickEvent {
    pub action: ClickAction,
    pub value: String,
}

/// `net.minecraft.event.HoverEvent`.
#[derive(Debug, Clone, PartialEq)]
pub struct HoverEvent {
    pub action: HoverAction,
    pub value: Box<ChatComponent>,
}

/// `net.minecraft.util.ChatStyle`: explicitly set fields only (`None` means
/// "inherit from the parent").
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChatStyle {
    pub color: Option<ChatFormatting>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underlined: Option<bool>,
    pub strikethrough: Option<bool>,
    pub obfuscated: Option<bool>,
    pub click_event: Option<ClickEvent>,
    pub hover_event: Option<HoverEvent>,
}

impl ChatStyle {
    /// `isEmpty()`: no field explicitly set.
    pub fn is_empty(&self) -> bool {
        self.color.is_none()
            && self.bold.is_none()
            && self.italic.is_none()
            && self.underlined.is_none()
            && self.strikethrough.is_none()
            && self.obfuscated.is_none()
            && self.click_event.is_none()
            && self.hover_event.is_none()
    }

    pub fn with_color(mut self, color: ChatFormatting) -> Self {
        self.color = Some(color);
        self
    }
    pub fn with_bold(mut self, v: bool) -> Self {
        self.bold = Some(v);
        self
    }
    pub fn with_italic(mut self, v: bool) -> Self {
        self.italic = Some(v);
        self
    }
    pub fn with_underlined(mut self, v: bool) -> Self {
        self.underlined = Some(v);
        self
    }
    pub fn with_strikethrough(mut self, v: bool) -> Self {
        self.strikethrough = Some(v);
        self
    }
    pub fn with_obfuscated(mut self, v: bool) -> Self {
        self.obfuscated = Some(v);
        self
    }
    pub fn with_click_event(mut self, action: ClickAction, value: impl Into<String>) -> Self {
        self.click_event = Some(ClickEvent {
            action,
            value: value.into(),
        });
        self
    }
    pub fn with_hover_event(mut self, action: HoverAction, value: ChatComponent) -> Self {
        self.hover_event = Some(HoverEvent {
            action,
            value: Box::new(value),
        });
        self
    }
}

/// Fully resolved style values (`ChatStyle.createDeepCopy()`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResolvedStyle {
    pub color: Option<ChatFormatting>,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub strikethrough: bool,
    pub obfuscated: bool,
    pub click_event: Option<ClickEvent>,
    pub hover_event: Option<HoverEvent>,
}

impl ResolvedStyle {
    /// `getFormattingCode()` of a resolved style: colour, then bold, italic,
    /// underline, obfuscated, strikethrough.
    pub fn formatting_code(&self) -> String {
        let mut s = String::new();
        if let Some(c) = self.color {
            s.push_str(&c.to_string());
        }
        for (on, f) in [
            (self.bold, ChatFormatting::Bold),
            (self.italic, ChatFormatting::Italic),
            (self.underlined, ChatFormatting::Underline),
            (self.obfuscated, ChatFormatting::Obfuscated),
            (self.strikethrough, ChatFormatting::Strikethrough),
        ] {
            if on {
                s.push_str(&f.to_string());
            }
        }
        s
    }
}

/// A style plus its ancestors, resolving `None` fields up the chain and
/// finally to the root style (no colour, all flags false, no events).
#[derive(Debug, Clone, Copy)]
pub struct StyleChain<'a> {
    pub style: &'a ChatStyle,
    pub parent: Option<&'a StyleChain<'a>>,
}

impl StyleChain<'_> {
    fn lookup<T: Clone>(&self, get: impl Fn(&ChatStyle) -> Option<&T> + Copy) -> Option<T> {
        match get(self.style) {
            Some(v) => Some(v.clone()),
            None => self.parent.and_then(|p| p.lookup(get)),
        }
    }

    /// Resolves every field like the Java getters do.
    pub fn resolve(&self) -> ResolvedStyle {
        ResolvedStyle {
            color: self.lookup(|s| s.color.as_ref()),
            bold: self.lookup(|s| s.bold.as_ref()).unwrap_or(false),
            italic: self.lookup(|s| s.italic.as_ref()).unwrap_or(false),
            underlined: self.lookup(|s| s.underlined.as_ref()).unwrap_or(false),
            strikethrough: self.lookup(|s| s.strikethrough.as_ref()).unwrap_or(false),
            obfuscated: self.lookup(|s| s.obfuscated.as_ref()).unwrap_or(false),
            click_event: self.lookup(|s| s.click_event.as_ref()),
            hover_event: self.lookup(|s| s.hover_event.as_ref()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_resolution_and_codes() {
        let parent = ChatStyle::default()
            .with_color(ChatFormatting::Red)
            .with_bold(true);
        let child = ChatStyle::default().with_bold(false).with_italic(true);
        let p = StyleChain {
            style: &parent,
            parent: None,
        };
        let c = StyleChain {
            style: &child,
            parent: Some(&p),
        };
        let r = c.resolve();
        assert_eq!(r.color, Some(ChatFormatting::Red));
        assert!(!r.bold && r.italic);
        assert_eq!(r.formatting_code(), "§c§o");
        assert_eq!(p.resolve().formatting_code(), "§c§l");
        assert_eq!(ResolvedStyle::default().formatting_code(), "");
        assert!(ChatStyle::default().is_empty());
        assert!(!child.is_empty());
    }

    #[test]
    fn event_actions() {
        assert_eq!(
            ClickAction::from_canonical_name("run_command"),
            Some(ClickAction::RunCommand)
        );
        assert_eq!(ClickAction::from_canonical_name("RUN_COMMAND"), None);
        assert!(!ClickAction::OpenFile.allowed_in_chat());
        assert_eq!(
            HoverAction::from_canonical_name("show_item"),
            Some(HoverAction::ShowItem)
        );
    }
}
