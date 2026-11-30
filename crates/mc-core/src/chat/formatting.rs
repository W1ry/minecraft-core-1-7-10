//! `EnumChatFormatting` and `ChatAllowedCharacters`.

use std::fmt;

pub use crate::util::strip_control_codes as text_without_formatting_codes;

/// `EnumChatFormatting`: the legacy `§` colour and style codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChatFormatting {
    Black,
    DarkBlue,
    DarkGreen,
    DarkAqua,
    DarkRed,
    DarkPurple,
    Gold,
    Gray,
    DarkGray,
    Blue,
    Green,
    Aqua,
    Red,
    LightPurple,
    Yellow,
    White,
    Obfuscated,
    Bold,
    Strikethrough,
    Underline,
    Italic,
    Reset,
}

impl ChatFormatting {
    /// All values in declaration (ordinal) order.
    pub const ALL: [ChatFormatting; 22] = [
        Self::Black,
        Self::DarkBlue,
        Self::DarkGreen,
        Self::DarkAqua,
        Self::DarkRed,
        Self::DarkPurple,
        Self::Gold,
        Self::Gray,
        Self::DarkGray,
        Self::Blue,
        Self::Green,
        Self::Aqua,
        Self::Red,
        Self::LightPurple,
        Self::Yellow,
        Self::White,
        Self::Obfuscated,
        Self::Bold,
        Self::Strikethrough,
        Self::Underline,
        Self::Italic,
        Self::Reset,
    ];

    /// `getFormattingCode()`: the character after `§`.
    pub const fn code(self) -> char {
        match self {
            Self::Black => '0',
            Self::DarkBlue => '1',
            Self::DarkGreen => '2',
            Self::DarkAqua => '3',
            Self::DarkRed => '4',
            Self::DarkPurple => '5',
            Self::Gold => '6',
            Self::Gray => '7',
            Self::DarkGray => '8',
            Self::Blue => '9',
            Self::Green => 'a',
            Self::Aqua => 'b',
            Self::Red => 'c',
            Self::LightPurple => 'd',
            Self::Yellow => 'e',
            Self::White => 'f',
            Self::Obfuscated => 'k',
            Self::Bold => 'l',
            Self::Strikethrough => 'm',
            Self::Underline => 'n',
            Self::Italic => 'o',
            Self::Reset => 'r',
        }
    }

    /// `isFancyStyling()`: `k`–`o`.
    pub const fn is_fancy_styling(self) -> bool {
        matches!(
            self,
            Self::Obfuscated | Self::Bold | Self::Strikethrough | Self::Underline | Self::Italic
        )
    }

    /// `isColor()`: neither a style nor `RESET`.
    pub const fn is_color(self) -> bool {
        !self.is_fancy_styling() && !matches!(self, Self::Reset)
    }

    /// `getFriendlyName()`: the lower-case enum name (also the JSON `color` value).
    pub const fn friendly_name(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::DarkBlue => "dark_blue",
            Self::DarkGreen => "dark_green",
            Self::DarkAqua => "dark_aqua",
            Self::DarkRed => "dark_red",
            Self::DarkPurple => "dark_purple",
            Self::Gold => "gold",
            Self::Gray => "gray",
            Self::DarkGray => "dark_gray",
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Aqua => "aqua",
            Self::Red => "red",
            Self::LightPurple => "light_purple",
            Self::Yellow => "yellow",
            Self::White => "white",
            Self::Obfuscated => "obfuscated",
            Self::Bold => "bold",
            Self::Strikethrough => "strikethrough",
            Self::Underline => "underline",
            Self::Italic => "italic",
            Self::Reset => "reset",
        }
    }

    /// `getValueByName(name)`: case-insensitive lookup by friendly name.
    pub fn from_name(name: &str) -> Option<Self> {
        let lower = name.to_lowercase();
        Self::from_friendly_name(&lower)
    }

    /// Exact (case-sensitive) lookup used by Gson's enum adapter when
    /// reading the JSON `color` field.
    pub fn from_friendly_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.friendly_name() == name)
    }

    /// `getValidValues(colors, fancy)`: friendly names filtered by kind.
    pub fn valid_values(colors: bool, fancy: bool) -> Vec<&'static str> {
        Self::ALL
            .into_iter()
            .filter(|f| (!f.is_color() || colors) && (!f.is_fancy_styling() || fancy))
            .map(Self::friendly_name)
            .collect()
    }
}

/// `toString()`: the control string, `§` followed by the code.
impl fmt::Display for ChatFormatting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "§{}", self.code())
    }
}

/// `ChatAllowedCharacters.allowedCharactersArray`. Despite the Java name these
/// are the characters *rejected* in file names (world/screenshot names).
pub const FILE_NAME_ILLEGAL_CHARACTERS: [char; 15] = [
    '/', '\n', '\r', '\t', '\0', '\u{c}', '`', '?', '*', '\\', '<', '>', '|', '"', ':',
];

/// `ChatAllowedCharacters.isAllowedCharacter`: not `§`, not a control
/// character below space, not DEL.
pub fn is_allowed_character(c: char) -> bool {
    c != '§' && c >= ' ' && c != '\u{7f}'
}

/// `ChatAllowedCharacters.filterAllowedCharacters`.
pub fn filter_allowed_characters(input: &str) -> String {
    input.chars().filter(|c| is_allowed_character(*c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_names() {
        assert_eq!(ChatFormatting::DarkAqua.to_string(), "§3");
        assert_eq!(
            ChatFormatting::from_name("LIGHT_purple"),
            Some(ChatFormatting::LightPurple)
        );
        assert_eq!(ChatFormatting::from_friendly_name("RED"), None);
        assert!(ChatFormatting::Red.is_color());
        assert!(!ChatFormatting::Reset.is_color());
        assert!(ChatFormatting::Bold.is_fancy_styling());
        assert_eq!(ChatFormatting::valid_values(false, false), vec!["reset"]);
        assert_eq!(ChatFormatting::valid_values(true, true).len(), 22);
    }

    #[test]
    fn allowed_characters() {
        assert!(is_allowed_character('a'));
        assert!(is_allowed_character('😀'));
        assert!(!is_allowed_character('§'));
        assert!(!is_allowed_character('\n'));
        assert!(!is_allowed_character('\u{7f}'));
        assert_eq!(filter_allowed_characters("a§b\tc\u{7f}"), "abc");
        assert_eq!(text_without_formatting_codes("§cRed"), "Red");
    }
}
