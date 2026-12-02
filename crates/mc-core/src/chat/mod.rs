//! Rich text (`IChatComponent`, `ChatStyle`, `EnumChatFormatting`,
//! `ChatAllowedCharacters`) and its Gson JSON form.

mod component;
mod formatting;
mod json;
mod style;

pub use component::{ChatComponent, ComponentContent, TranslationArg};
pub use formatting::{
    ChatFormatting, FILE_NAME_ILLEGAL_CHARACTERS, filter_allowed_characters, is_allowed_character,
    text_without_formatting_codes,
};
pub use style::{
    ChatStyle, ClickAction, ClickEvent, HoverAction, HoverEvent, ResolvedStyle, StyleChain,
};

/// Errors from chat JSON parsing and translation formatting.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChatError {
    /// Malformed JSON text.
    #[error("malformed chat JSON: {0}")]
    Syntax(String),
    /// Well-formed JSON that is not a valid component (Gson `JsonParseException`,
    /// `ClassCastException`, `IllegalStateException`, …).
    #[error("invalid chat component: {0}")]
    Component(String),
    /// `ChatComponentTranslationFormatException`.
    #[error("Error parsing: {key}: {message}")]
    TranslationFormat { key: String, message: String },
}

/// Source of translated format strings (`StatCollector`).
///
/// Vanilla returns the key itself when a translation is missing, which is
/// what [`UntranslatedKeys`] does; a language-file backed implementation can
/// be plugged in without changing the component code.
pub trait Translator {
    /// `StatCollector.translateToLocal(key)`.
    fn translate_to_local(&self, key: &str) -> String;

    /// `StatCollector.translateToFallback(key)` (the `en_US` table).
    fn translate_to_fallback(&self, key: &str) -> String {
        self.translate_to_local(key)
    }
}

/// A [`Translator`] with an empty language table: every key translates to
/// itself, exactly like `StringTranslate.translateKey` for a missing key.
#[derive(Debug, Clone, Copy, Default)]
pub struct UntranslatedKeys;

impl Translator for UntranslatedKeys {
    fn translate_to_local(&self, key: &str) -> String {
        key.to_owned()
    }
}
