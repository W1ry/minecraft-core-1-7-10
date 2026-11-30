//! `IChatComponent.Serializer` / `ChatStyle.Serializer` (Gson tree adapters).
//!
//! Serialization reproduces Gson's key order: style keys (`bold`, `italic`,
//! `underlined`, `strikethrough`, `obfuscated`, `color`, `clickEvent`,
//! `hoverEvent`), then `extra`, then `text` or `translate` + `with`. A plain
//! text component with no style and no siblings serializes as a bare JSON
//! string.
//!
//! Deserialization follows Gson's coercions (`getAsString` on numbers and
//! booleans, single-element arrays, `Boolean.parseBoolean` on strings) and
//! its failure cases. Parity note: Gson parses leniently (unquoted strings,
//! comments); this parser requires standard JSON, which is what every vanilla
//! client and server emits.

use serde_json::{Map, Value};

use super::component::{ChatComponent, ComponentContent, TranslationArg};
use super::style::{ChatStyle, ClickAction, ClickEvent, HoverAction, HoverEvent};
use super::{ChatError, ChatFormatting};
use crate::json::to_gson_string;

impl ChatComponent {
    /// `IChatComponent.Serializer.componentToJson(component)`.
    pub fn to_json(&self) -> String {
        to_gson_string(&self.to_json_value())
    }

    /// The Gson JSON tree for this component.
    pub fn to_json_value(&self) -> Value {
        if let ComponentContent::Text(t) = &self.content {
            if self.style.is_empty() && self.siblings.is_empty() {
                return Value::String(t.clone());
            }
        }
        let mut obj = Map::new();
        if !self.style.is_empty() {
            serialize_style(&self.style, &mut obj);
        }
        if !self.siblings.is_empty() {
            obj.insert(
                "extra".to_owned(),
                Value::Array(self.siblings.iter().map(Self::to_json_value).collect()),
            );
        }
        match &self.content {
            ComponentContent::Text(t) => {
                obj.insert("text".to_owned(), Value::String(t.clone()));
            }
            ComponentContent::Translation { key, args } => {
                obj.insert("translate".to_owned(), Value::String(key.clone()));
                if !args.is_empty() {
                    let with = args
                        .iter()
                        .map(|a| match a {
                            TranslationArg::Component(c) => c.to_json_value(),
                            TranslationArg::Text(t) => Value::String(t.clone()),
                        })
                        .collect();
                    obj.insert("with".to_owned(), Value::Array(with));
                }
            }
        }
        Value::Object(obj)
    }

    /// `IChatComponent.Serializer.jsonToComponent(json)`.
    ///
    /// Returns `Ok(None)` where Gson returns `null`: the JSON `null` literal,
    /// an empty document, or an empty array.
    pub fn from_json(json: &str) -> Result<Option<ChatComponent>, ChatError> {
        if json.trim().is_empty() {
            return Ok(None);
        }
        let value: Value =
            serde_json::from_str(json).map_err(|e| ChatError::Syntax(e.to_string()))?;
        Self::from_json_value(&value)
    }

    /// Deserializes a JSON tree (`context.deserialize(element, IChatComponent.class)`):
    /// JSON `null` yields `Ok(None)`.
    pub fn from_json_value(value: &Value) -> Result<Option<ChatComponent>, ChatError> {
        if value.is_null() {
            return Ok(None);
        }
        deserialize(value)
    }
}

fn invalid(msg: impl Into<String>) -> ChatError {
    ChatError::Component(msg.into())
}

fn cant_turn(value: &Value) -> ChatError {
    invalid(format!(
        "Don't know how to turn {} into a Component",
        to_gson_string(value)
    ))
}

/// `IChatComponent.Serializer.deserialize` called directly (not through the
/// context), so JSON `null` is an error here.
fn deserialize(value: &Value) -> Result<Option<ChatComponent>, ChatError> {
    match value {
        Value::String(_) | Value::Number(_) | Value::Bool(_) => {
            Ok(Some(ChatComponent::text(gson_as_string(value)?)))
        }
        Value::Array(items) => {
            let mut result: Option<ChatComponent> = None;
            for item in items {
                let component = deserialize(item)?;
                match (&mut result, component) {
                    (None, c) => result = c,
                    (Some(r), Some(c)) => {
                        r.append_sibling(c);
                    }
                    (Some(_), None) => {
                        return Err(invalid(
                            "appendSibling(null): empty array inside component array",
                        ));
                    }
                }
            }
            Ok(result)
        }
        Value::Object(obj) => {
            let mut component = if let Some(text) = obj.get("text") {
                ChatComponent::text(gson_as_string(text)?)
            } else if let Some(key) = obj.get("translate") {
                let key = gson_as_string(key)?;
                let args = match obj.get("with") {
                    None => Vec::new(),
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|item| {
                            Ok(match deserialize(item)? {
                                // Java stores `null` and later prints it as "null".
                                None => TranslationArg::Text("null".to_owned()),
                                Some(ChatComponent {
                                    content: ComponentContent::Text(t),
                                    style,
                                    siblings,
                                }) if style.is_empty() && siblings.is_empty() => {
                                    TranslationArg::Text(t)
                                }
                                Some(c) => TranslationArg::Component(c),
                            })
                        })
                        .collect::<Result<_, ChatError>>()?,
                    Some(other) => {
                        return Err(invalid(format!(
                            "\"with\" is not an array: {}",
                            to_gson_string(other)
                        )));
                    }
                };
                ChatComponent::translation(key, args)
            } else {
                return Err(cant_turn(value));
            };
            if let Some(extra) = obj.get("extra") {
                let Value::Array(items) = extra else {
                    return Err(invalid(format!(
                        "\"extra\" is not an array: {}",
                        to_gson_string(extra)
                    )));
                };
                if items.is_empty() {
                    return Err(invalid("Unexpected empty array of components"));
                }
                for item in items {
                    let sibling = deserialize(item)?
                        .ok_or_else(|| invalid("appendSibling(null): empty array in \"extra\""))?;
                    component.append_sibling(sibling);
                }
            }
            component.style = deserialize_style(obj)?;
            Ok(Some(component))
        }
        Value::Null => Err(cant_turn(value)),
    }
}

/// `ChatStyle.Serializer.serialize`: explicitly set fields only.
fn serialize_style(style: &ChatStyle, obj: &mut Map<String, Value>) {
    for (name, v) in [
        ("bold", style.bold),
        ("italic", style.italic),
        ("underlined", style.underlined),
        ("strikethrough", style.strikethrough),
        ("obfuscated", style.obfuscated),
    ] {
        if let Some(v) = v {
            obj.insert(name.to_owned(), Value::Bool(v));
        }
    }
    if let Some(color) = style.color {
        obj.insert(
            "color".to_owned(),
            Value::String(color.friendly_name().to_owned()),
        );
    }
    if let Some(click) = &style.click_event {
        let mut e = Map::new();
        e.insert(
            "action".to_owned(),
            Value::String(click.action.canonical_name().to_owned()),
        );
        e.insert("value".to_owned(), Value::String(click.value.clone()));
        obj.insert("clickEvent".to_owned(), Value::Object(e));
    }
    if let Some(hover) = &style.hover_event {
        let mut e = Map::new();
        e.insert(
            "action".to_owned(),
            Value::String(hover.action.canonical_name().to_owned()),
        );
        e.insert("value".to_owned(), hover.value.to_json_value());
        obj.insert("hoverEvent".to_owned(), Value::Object(e));
    }
}

/// `ChatStyle.Serializer.deserialize` over the component's own object.
fn deserialize_style(obj: &Map<String, Value>) -> Result<ChatStyle, ChatError> {
    let mut style = ChatStyle::default();
    let flag = |name: &str| obj.get(name).map(gson_as_boolean).transpose();
    style.bold = flag("bold")?;
    style.italic = flag("italic")?;
    style.underlined = flag("underlined")?;
    style.strikethrough = flag("strikethrough")?;
    style.obfuscated = flag("obfuscated")?;
    if let Some(color) = obj.get("color") {
        style.color = match color {
            Value::Null => None,
            Value::String(s) => ChatFormatting::from_friendly_name(s),
            Value::Number(n) => ChatFormatting::from_friendly_name(&n.to_string()),
            other => {
                return Err(invalid(format!(
                    "Expected a string for color but was {}",
                    to_gson_string(other)
                )));
            }
        };
    }
    if let Some(click) = obj.get("clickEvent") {
        let event = as_object(click, "clickEvent")?;
        let action = primitive_member(event, "action")?
            .map(gson_as_string)
            .transpose()?
            .and_then(|a| ClickAction::from_canonical_name(&a));
        let value = primitive_member(event, "value")?
            .map(gson_as_string)
            .transpose()?;
        if let (Some(action), Some(value)) = (action, value) {
            if action.allowed_in_chat() {
                style.click_event = Some(ClickEvent { action, value });
            }
        }
    }
    if let Some(hover) = obj.get("hoverEvent") {
        let event = as_object(hover, "hoverEvent")?;
        let action = primitive_member(event, "action")?
            .map(gson_as_string)
            .transpose()?
            .and_then(|a| HoverAction::from_canonical_name(&a));
        let value = match event.get("value") {
            None => None,
            Some(v) => ChatComponent::from_json_value(v)?,
        };
        if let (Some(action), Some(value)) = (action, value) {
            if action.allowed_in_chat() {
                style.hover_event = Some(HoverEvent {
                    action,
                    value: Box::new(value),
                });
            }
        }
    }
    Ok(style)
}

/// `JsonObject.getAsJsonObject(name)` result as a cast: anything but an
/// object (including `null`) is a `ClassCastException`.
fn as_object<'a>(v: &'a Value, name: &str) -> Result<&'a Map<String, Value>, ChatError> {
    v.as_object().ok_or_else(|| {
        invalid(format!(
            "\"{name}\" is not an object: {}",
            to_gson_string(v)
        ))
    })
}

/// `JsonObject.getAsJsonPrimitive(name)`: absent gives `None`; a present
/// non-primitive (including `null`) is a `ClassCastException`.
fn primitive_member<'a>(
    obj: &'a Map<String, Value>,
    name: &str,
) -> Result<Option<&'a Value>, ChatError> {
    match obj.get(name) {
        None => Ok(None),
        Some(v @ (Value::String(_) | Value::Number(_) | Value::Bool(_))) => Ok(Some(v)),
        Some(other) => Err(invalid(format!(
            "\"{name}\" is not a primitive: {}",
            to_gson_string(other)
        ))),
    }
}

/// `JsonElement.getAsString()`.
fn gson_as_string(v: &Value) -> Result<String, ChatError> {
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        Value::Array(items) if items.len() == 1 => gson_as_string(&items[0]),
        other => Err(invalid(format!("getAsString on {}", to_gson_string(other)))),
    }
}

/// `JsonElement.getAsBoolean()`: strings go through `Boolean.parseBoolean`.
fn gson_as_boolean(v: &Value) -> Result<bool, ChatError> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::String(s) => Ok(s.eq_ignore_ascii_case("true")),
        Value::Number(_) => Ok(false),
        Value::Array(items) if items.len() == 1 => gson_as_boolean(&items[0]),
        other => Err(invalid(format!(
            "getAsBoolean on {}",
            to_gson_string(other)
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::UntranslatedKeys;

    #[test]
    fn plain_text_is_a_bare_string() {
        assert_eq!(ChatComponent::text("hi <3").to_json(), "\"hi \\u003c3\"");
    }

    #[test]
    fn styled_component_key_order() {
        let mut c = ChatComponent::text("Hello").with_style(
            ChatStyle::default()
                .with_color(ChatFormatting::Gold)
                .with_bold(true)
                .with_click_event(ClickAction::RunCommand, "/spawn")
                .with_hover_event(HoverAction::ShowText, ChatComponent::text("tip")),
        );
        c.append_text("!");
        assert_eq!(
            c.to_json(),
            r#"{"bold":true,"color":"gold","clickEvent":{"action":"run_command","value":"/spawn"},"hoverEvent":{"action":"show_text","value":"tip"},"extra":["!"],"text":"Hello"}"#
        );
        let back = ChatComponent::from_json(&c.to_json())
            .expect("valid")
            .expect("non-null");
        assert_eq!(back, c);
    }

    #[test]
    fn translation_json_and_with_simplification() {
        let c = ChatComponent::translation(
            "chat.type.text",
            vec![
                ChatComponent::text("Steve")
                    .with_color(ChatFormatting::Aqua)
                    .into(),
                "hello".into(),
            ],
        );
        let json = c.to_json();
        assert_eq!(
            json,
            r#"{"translate":"chat.type.text","with":[{"color":"aqua","text":"Steve"},"hello"]}"#
        );
        // Plain {"text":..} arguments collapse back to strings.
        let parsed = ChatComponent::from_json(r#"{"translate":"k %s %s","with":[{"text":"a"},5]}"#)
            .expect("valid")
            .expect("non-null");
        match &parsed.content {
            ComponentContent::Translation { args, .. } => assert_eq!(
                args,
                &vec![
                    TranslationArg::Text("a".into()),
                    TranslationArg::Text("5".into())
                ]
            ),
            other => panic!("expected translation, got {other:?}"),
        }
        assert_eq!(
            parsed.unformatted_text(&UntranslatedKeys).expect("ok"),
            "k a 5"
        );
    }

    #[test]
    fn gson_coercions_and_failures() {
        let c = ChatComponent::from_json(r#"{"text":["x"],"bold":"TRUE","italic":1}"#)
            .expect("valid")
            .expect("non-null");
        assert_eq!(c.content, ComponentContent::Text("x".into()));
        assert_eq!((c.style.bold, c.style.italic), (Some(true), Some(false)));

        assert_eq!(ChatComponent::from_json("null").expect("ok"), None);
        assert_eq!(ChatComponent::from_json("[]").expect("ok"), None);
        assert_eq!(ChatComponent::from_json("").expect("ok"), None);
        assert_eq!(
            ChatComponent::from_json("true").expect("ok"),
            Some(ChatComponent::text("true"))
        );
        for bad in [
            r#"{"foo":1}"#,
            r#"{"text":null}"#,
            r#"{"text":"a","extra":[]}"#,
            r#"{"text":"a","extra":"b"}"#,
            r#"{"text":"a","clickEvent":"x"}"#,
            r#"{"text":"a","bold":{}}"#,
            r#"{"text":"a","color":true}"#,
            r#"["a",[]]"#,
            "{",
        ] {
            assert!(ChatComponent::from_json(bad).is_err(), "{bad} should fail");
        }
    }

    #[test]
    fn disallowed_click_actions_and_unknown_colors_are_dropped() {
        let c = ChatComponent::from_json(
            r#"{"text":"a","color":"RED","clickEvent":{"action":"open_file","value":"/etc"}}"#,
        )
        .expect("valid")
        .expect("non-null");
        assert!(c.style.is_empty());
    }

    #[test]
    fn array_root_appends_siblings() {
        let c = ChatComponent::from_json(r#"["a",{"text":"b","color":"red"}]"#)
            .expect("valid")
            .expect("non-null");
        assert_eq!(c.siblings.len(), 1);
        assert_eq!(c.unformatted_text(&UntranslatedKeys).expect("ok"), "ab");
    }
}
