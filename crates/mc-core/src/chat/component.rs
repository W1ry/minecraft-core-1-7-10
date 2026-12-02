//! `IChatComponent` tree (`ChatComponentText`, `ChatComponentTranslation`).

use super::style::{ResolvedStyle, StyleChain};
use super::{ChatError, ChatFormatting, ChatStyle, Translator};

/// The payload of a component.
#[derive(Debug, Clone, PartialEq)]
pub enum ComponentContent {
    /// `ChatComponentText`.
    Text(String),
    /// `ChatComponentTranslation`: a translation key plus `%s` arguments.
    Translation {
        key: String,
        args: Vec<TranslationArg>,
    },
}

/// One `ChatComponentTranslation` format argument (`Object[] formatArgs`).
///
/// Java accepts any object and uses `toString()`; callers format non-text
/// values into [`TranslationArg::Text`] themselves.
#[derive(Debug, Clone, PartialEq)]
pub enum TranslationArg {
    Text(String),
    Component(ChatComponent),
}

impl From<&str> for TranslationArg {
    fn from(s: &str) -> Self {
        Self::Text(s.to_owned())
    }
}

impl From<String> for TranslationArg {
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}

impl From<ChatComponent> for TranslationArg {
    fn from(c: ChatComponent) -> Self {
        Self::Component(c)
    }
}

/// An `IChatComponent`: content, own style and appended siblings.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatComponent {
    pub content: ComponentContent,
    pub style: ChatStyle,
    pub siblings: Vec<ChatComponent>,
}

/// A translation child produced by `initializeFromFormat`: either a literal
/// text piece or a borrowed component argument.
enum Piece<'a> {
    Owned(ChatComponent),
    Borrowed(&'a ChatComponent),
}

impl Piece<'_> {
    fn get(&self) -> &ChatComponent {
        match self {
            Piece::Owned(c) => c,
            Piece::Borrowed(c) => c,
        }
    }
}

impl ChatComponent {
    /// `new ChatComponentText(text)`.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: ComponentContent::Text(text.into()),
            style: ChatStyle::default(),
            siblings: Vec::new(),
        }
    }

    /// `new ChatComponentTranslation(key, args...)`.
    pub fn translation(key: impl Into<String>, args: Vec<TranslationArg>) -> Self {
        Self {
            content: ComponentContent::Translation {
                key: key.into(),
                args,
            },
            style: ChatStyle::default(),
            siblings: Vec::new(),
        }
    }

    /// `setChatStyle(style)`, builder form.
    pub fn with_style(mut self, style: ChatStyle) -> Self {
        self.style = style;
        self
    }

    /// Shorthand for setting only the colour.
    pub fn with_color(mut self, color: ChatFormatting) -> Self {
        self.style.color = Some(color);
        self
    }

    /// `appendSibling(component)`.
    pub fn append_sibling(&mut self, component: ChatComponent) -> &mut Self {
        self.siblings.push(component);
        self
    }

    /// `appendText(text)`.
    pub fn append_text(&mut self, text: impl Into<String>) -> &mut Self {
        self.append_sibling(ChatComponent::text(text))
    }

    /// `getUnformattedTextForChat()`: this node's own text (for a translation,
    /// the concatenated own text of its formatted pieces), without siblings.
    pub fn unformatted_text_for_chat(&self, tr: &dyn Translator) -> Result<String, ChatError> {
        match &self.content {
            ComponentContent::Text(t) => Ok(t.clone()),
            ComponentContent::Translation { .. } => {
                let mut out = String::new();
                for piece in self.translation_pieces(tr)? {
                    out.push_str(&piece.get().unformatted_text_for_chat(tr)?);
                }
                Ok(out)
            }
        }
    }

    /// `getUnformattedText()`: all text in the tree without formatting codes.
    pub fn unformatted_text(&self, tr: &dyn Translator) -> Result<String, ChatError> {
        let mut out = String::new();
        for (text, _) in self.flatten(tr)? {
            out.push_str(&text);
        }
        Ok(out)
    }

    /// `getFormattedText()`: every text node as `<codes><text>§r`.
    pub fn formatted_text(&self, tr: &dyn Translator) -> Result<String, ChatError> {
        let mut out = String::new();
        for (text, style) in self.flatten(tr)? {
            out.push_str(&style.formatting_code());
            out.push_str(&text);
            out.push_str("§r");
        }
        Ok(out)
    }

    /// The component iterator of `ChatComponentStyle.iterator()`: every text
    /// node in pre-order with its fully resolved style. Translation nodes are
    /// replaced by their formatted pieces, as in Java.
    pub fn flatten(&self, tr: &dyn Translator) -> Result<Vec<(String, ResolvedStyle)>, ChatError> {
        let mut out = Vec::new();
        self.flatten_into(None, tr, &mut out)?;
        Ok(out)
    }

    fn flatten_into(
        &self,
        parent: Option<&StyleChain<'_>>,
        tr: &dyn Translator,
        out: &mut Vec<(String, ResolvedStyle)>,
    ) -> Result<(), ChatError> {
        let chain = StyleChain {
            style: &self.style,
            parent,
        };
        match &self.content {
            ComponentContent::Text(t) => out.push((t.clone(), chain.resolve())),
            ComponentContent::Translation { .. } => {
                for piece in self.translation_pieces(tr)? {
                    piece.get().flatten_into(Some(&chain), tr, out)?;
                }
            }
        }
        for sibling in &self.siblings {
            sibling.flatten_into(Some(&chain), tr, out)?;
        }
        Ok(())
    }

    /// `ensureInitialized()`: formats the local translation, falling back to
    /// the fallback table, and re-raises the first error if both fail.
    fn translation_pieces(&self, tr: &dyn Translator) -> Result<Vec<Piece<'_>>, ChatError> {
        let ComponentContent::Translation { key, args } = &self.content else {
            return Ok(Vec::new());
        };
        match initialize_from_format(key, &tr.translate_to_local(key), args) {
            Ok(pieces) => Ok(pieces),
            Err(first) => {
                initialize_from_format(key, &tr.translate_to_fallback(key), args).map_err(|_| first)
            }
        }
    }
}

/// `ChatComponentTranslation.initializeFromFormat`, driven by the pattern
/// `%(?:(\d+)\$)?([A-Za-z%]|$)`.
///
/// Literal runs between matches go through `String.format(run)` in Java,
/// which fails for any `%` the pattern did not consume; such runs are
/// reported as format errors here. (The only Java-accepted case not
/// reproduced is a width-padded escape like `%5%`, which never appears in
/// vanilla language files.)
fn initialize_from_format<'a>(
    key: &str,
    format: &str,
    args: &'a [TranslationArg],
) -> Result<Vec<Piece<'a>>, ChatError> {
    let err = |message: String| ChatError::TranslationFormat {
        key: key.to_owned(),
        message,
    };
    let literal = |run: &str| -> Result<Piece<'a>, ChatError> {
        if run.contains('%') {
            Err(err(format!("Unsupported format in '{run}'")))
        } else {
            Ok(Piece::Owned(ChatComponent::text(run)))
        }
    };

    let bytes = format.as_bytes();
    let mut pieces = Vec::new();
    let mut implicit_index = 0_usize;
    let mut search = 0_usize;
    let mut literal_start = 0_usize;

    while let Some((start, end, explicit, conversion)) = find_specifier(bytes, search) {
        if start > literal_start {
            pieces.push(literal(&format[literal_start..start])?);
        }
        let whole = &format[start..end];
        if conversion == Some('%') && whole == "%%" {
            pieces.push(Piece::Owned(ChatComponent::text("%")));
        } else if conversion == Some('s') {
            let index = match explicit {
                Some(digits) => {
                    let n: i64 = digits
                        .parse::<i32>()
                        .map_err(|_| {
                            err(format!(
                                "NumberFormatException: For input string: \"{digits}\""
                            ))
                        })?
                        .into();
                    n - 1
                }
                None => {
                    let i = implicit_index as i64;
                    implicit_index += 1;
                    i
                }
            };
            let arg = usize::try_from(index)
                .ok()
                .and_then(|i| args.get(i))
                .ok_or_else(|| err(format!("Invalid index {index} requested")))?;
            pieces.push(match arg {
                TranslationArg::Component(c) => Piece::Borrowed(c),
                TranslationArg::Text(t) => Piece::Owned(ChatComponent::text(t.clone())),
            });
        } else {
            return Err(err(format!("Unsupported format: '{whole}'")));
        }
        search = end;
        literal_start = end;
    }
    if literal_start < format.len() {
        pieces.push(literal(&format[literal_start..])?);
    }
    Ok(pieces)
}

/// Finds the next match of `%(?:(\d+)\$)?([A-Za-z%]|$)` at or after `from`.
/// Returns `(start, end, explicit_index_digits, conversion_char)`, where the
/// conversion is `None` for the end-of-input alternative.
fn find_specifier(bytes: &[u8], from: usize) -> Option<(usize, usize, Option<&str>, Option<char>)> {
    let is_conv = |b: u8| b.is_ascii_alphabetic() || b == b'%';
    // `$` also matches just before a final line terminator.
    let at_end = |i: usize| {
        i == bytes.len()
            || (i + 1 == bytes.len() && matches!(bytes[i], b'\n' | b'\r'))
            || (i + 2 == bytes.len() && bytes[i] == b'\r' && bytes[i + 1] == b'\n')
    };
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            // Greedy attempt with the optional `(\d+)\$` group.
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < bytes.len() && bytes[j] == b'$' {
                let digits = std::str::from_utf8(&bytes[i + 1..j]).ok();
                let k = j + 1;
                if k < bytes.len() && is_conv(bytes[k]) {
                    return Some((i, k + 1, digits, Some(bytes[k] as char)));
                }
                if at_end(k) {
                    return Some((i, k, digits, None));
                }
            }
            // Without the optional group.
            let k = i + 1;
            if k < bytes.len() && is_conv(bytes[k]) {
                return Some((i, k + 1, None, Some(bytes[k] as char)));
            }
            if at_end(k) {
                return Some((i, k, None, None));
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::UntranslatedKeys;

    fn tr() -> UntranslatedKeys {
        UntranslatedKeys
    }

    #[test]
    fn translation_formats_positional_and_implicit_args() {
        let c = ChatComponent::translation(
            "%s joined, %2$s left, %1$s again, 100%%",
            vec!["Alex".into(), "Steve".into()],
        );
        assert_eq!(
            c.unformatted_text(&tr()).expect("valid"),
            "Alex joined, Steve left, Alex again, 100%"
        );
    }

    #[test]
    fn translation_errors() {
        let bad = [
            ("%d", 0),
            ("%s %s", 1),
            ("%0$s", 1),
            ("100% sure", 0),
            ("trailing %", 0),
            ("%99999999999$s", 1),
        ];
        for (fmt, n) in bad {
            let args = (0..n)
                .map(|i| TranslationArg::Text(i.to_string()))
                .collect();
            let c = ChatComponent::translation(fmt, args);
            assert!(c.unformatted_text(&tr()).is_err(), "{fmt:?} should fail");
        }
    }

    #[test]
    fn formatted_text_resolves_inherited_styles() {
        let mut root = ChatComponent::text("A").with_color(ChatFormatting::Red);
        let mut child = ChatComponent::text("B").with_style(ChatStyle::default().with_bold(true));
        child.append_text("C");
        root.append_sibling(child);
        root.append_text("D");
        assert_eq!(
            root.formatted_text(&tr()).expect("valid"),
            "§cA§r§c§lB§r§c§lC§r§cD§r"
        );
        assert_eq!(root.unformatted_text(&tr()).expect("valid"), "ABCD");
        assert_eq!(root.unformatted_text_for_chat(&tr()).expect("valid"), "A");
    }

    #[test]
    fn translation_children_inherit_translation_style() {
        let arg = ChatComponent::text("Steve").with_style(ChatStyle::default().with_italic(true));
        let c = ChatComponent::translation("<%s> hi", vec![arg.into()])
            .with_color(ChatFormatting::Yellow);
        assert_eq!(
            c.formatted_text(&tr()).expect("valid"),
            "§e<§r§e§oSteve§r§e> hi§r"
        );
    }
}
