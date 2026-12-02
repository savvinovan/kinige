//! The two settings tools of MCP (slice 5d, ADR-0022): which setting names an agent may name, which of them it may change,
//! and the shape of `get_settings`. No IO. The reply is built from its own structs, never from the window's `Settings`:
//! a field added there later does not reach an agent until it is added here on purpose.

use crate::agent::ArgError;
use crate::{AgentMode, ColorTheme, FontFamily, TextSize};
use serde::Serialize;
use serde_json::{Map, Value};

/// `key` in the log for a name that is not one of [`SettingKey`]: the agent's own text never goes into the log.
pub const KEY_OTHER: &str = "other";

/// A setting an agent may name. Appearance keys (`text_size`, `theme`, `font`) are writable; shortcuts, agent access
/// and the copy folder are user-only. A name is matched exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKey {
    TextSize,
    Theme,
    Font,
    ShortcutCapture,
    ShortcutClipboard,
    AgentEnabled,
    AgentMode,
    AgentChats,
    MirrorFolder,
}

/// Canonical parsed value for a writable appearance setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingValue {
    TextSize(TextSize),
    Theme(ColorTheme),
    Font(FontFamily),
}

impl SettingValue {
    pub fn as_setting(self) -> &'static str {
        match self {
            Self::TextSize(size) => size.as_setting(),
            Self::Theme(theme) => theme.as_setting(),
            Self::Font(font) => font.as_setting(),
        }
    }
}

impl SettingKey {
    pub const ALL: [SettingKey; 9] = [
        SettingKey::TextSize,
        SettingKey::Theme,
        SettingKey::Font,
        SettingKey::ShortcutCapture,
        SettingKey::ShortcutClipboard,
        SettingKey::AgentEnabled,
        SettingKey::AgentMode,
        SettingKey::AgentChats,
        SettingKey::MirrorFolder,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SettingKey::TextSize => "text_size",
            SettingKey::Theme => "theme",
            SettingKey::Font => "font",
            SettingKey::ShortcutCapture => "shortcuts.capture",
            SettingKey::ShortcutClipboard => "shortcuts.clipboard",
            SettingKey::AgentEnabled => "agent_access.enabled",
            SettingKey::AgentMode => "agent_access.mode",
            SettingKey::AgentChats => "agent_access.chats",
            SettingKey::MirrorFolder => "mirror.folder",
        }
    }

    pub fn from_name(name: &str) -> Option<SettingKey> {
        SettingKey::ALL.into_iter().find(|key| key.name() == name)
    }

    /// Appearance settings (`text_size`, `theme`, `font`); shortcuts, agent access and the copy folder are user-only.
    pub fn writable(self) -> bool {
        matches!(self, Self::TextSize | Self::Theme | Self::Font)
    }
}

/// The names an agent may change, for the `writable` field of `get_settings`.
pub fn writable_names() -> Vec<&'static str> {
    SettingKey::ALL
        .into_iter()
        .filter(|key| key.writable())
        .map(SettingKey::name)
        .collect()
}

/// `args_json` of a `set_setting` call: `key` (a known name or `other`) and, on success only, the canonical `value`.
/// `raw_key` is what the agent sent; it is never written itself.
pub fn set_setting_args_json(raw_key: Option<&str>, value: Option<SettingValue>) -> String {
    let key = raw_key
        .and_then(SettingKey::from_name)
        .map_or(KEY_OTHER, SettingKey::name);
    let mut out = serde_json::Map::new();
    out.insert("key".into(), key.into());
    if let Some(value) = value {
        out.insert("value".into(), value.as_setting().into());
    }
    serde_json::Value::Object(out).to_string()
}

/// The arguments of `set_setting`: the name, and for writable settings its value. A name the agent may not change is
/// accepted here with no value: the store refuses it with `setting_not_writable`, whatever the value is.
pub(crate) fn parse_set_setting(
    args: &Map<String, Value>,
) -> Result<(SettingKey, Option<SettingValue>), ArgError> {
    let Some(Value::String(name)) = args.get("key") else {
        return Err(ArgError("key is required and must be a string".into()));
    };
    let Some(key) = SettingKey::from_name(name) else {
        return Err(ArgError(
            "unknown setting; get_settings lists them, and `writable` those you may change".into(),
        ));
    };
    if !key.writable() {
        return Ok((key, None));
    }
    let text = match args.get("value") {
        Some(Value::String(text)) => text.as_str(),
        _ => "",
    };
    match key {
        SettingKey::TextSize => parse_text_size(text)
            .map(|size| (key, Some(SettingValue::TextSize(size))))
            .ok_or_else(|| ArgError("value must be \"normal\" or \"large\"".into())),
        SettingKey::Theme => ColorTheme::parse_strict(text)
            .map(|theme| (key, Some(SettingValue::Theme(theme))))
            .ok_or_else(|| ArgError("unknown theme name".into())),
        SettingKey::Font => FontFamily::parse_strict(text)
            .map(|font| (key, Some(SettingValue::Font(font))))
            .ok_or_else(|| ArgError("unknown font name".into())),
        _ => Ok((key, None)),
    }
}

/// A text size from `set_setting`: exactly `normal` or `large`.
pub fn parse_text_size(value: &str) -> Option<TextSize> {
    match value {
        "normal" => Some(TextSize::Normal),
        "large" => Some(TextSize::Large),
        _ => None,
    }
}

/// One shortcut: what it is now and what the default is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortcutValue {
    pub value: String,
    pub default: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortcutsReply {
    pub capture: ShortcutValue,
    pub clipboard: ShortcutValue,
}

/// Where the Markdown copy goes, without the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkdownCopy {
    DefaultFolder,
    ChosenFolder,
    Off,
}

/// Agent access as the agent may know it: the mode and the chats it can see (ids only; titles come from `list_chats`).
/// That access is on is implied by the call itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentAccessReply {
    pub mode: AgentMode,
    pub visible_chat_ids: Vec<String>,
}

/// The reply of `get_settings` and of `set_setting`. The key set is pinned by a test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingsReply {
    pub text_size: TextSize,
    pub theme: ColorTheme,
    pub font: FontFamily,
    pub shortcuts: ShortcutsReply,
    pub markdown_copy: MarkdownCopy,
    pub agent_access: AgentAccessReply,
    pub writable: Vec<&'static str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_appearance_settings_are_writable_and_the_names_are_exact() {
        assert_eq!(writable_names(), ["text_size", "theme", "font"]);
        for key in SettingKey::ALL {
            assert_eq!(SettingKey::from_name(key.name()), Some(key));
        }
        for wrong in [
            "Text_Size",
            " text_size",
            "text_size ",
            "text_size\n",
            "textSize",
            "TEXT_SIZE",
            "shortcut_capture",
            "shortcut_clipboard",
            "mcp_enabled",
            "mcp_mode",
            "mcp_chats",
            "mirror_dir",
            "settings_file_hash",
            "forest_view",
            "",
        ] {
            assert_eq!(SettingKey::from_name(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn the_log_args_hold_a_known_name_and_a_value_only_when_given() {
        assert_eq!(
            set_setting_args_json(
                Some("text_size"),
                Some(SettingValue::TextSize(TextSize::Large))
            ),
            r#"{"key":"text_size","value":"large"}"#
        );
        assert_eq!(
            set_setting_args_json(Some("theme"), Some(SettingValue::Theme(ColorTheme::Nord))),
            r#"{"key":"theme","value":"nord"}"#
        );
        assert_eq!(
            set_setting_args_json(Some("font"), Some(SettingValue::Font(FontFamily::Literata))),
            r#"{"key":"font","value":"literata"}"#
        );
        assert_eq!(
            set_setting_args_json(Some("shortcuts.capture"), None),
            r#"{"key":"shortcuts.capture"}"#
        );
        for raw in [Some("MARKER-secret"), Some("mcp_chats"), None] {
            assert_eq!(
                set_setting_args_json(raw, None),
                r#"{"key":"other"}"#,
                "{raw:?}"
            );
        }
    }

    #[test]
    fn set_setting_arguments_are_parsed_strictly_and_a_user_only_name_carries_no_value() {
        use crate::agent::{AgentTool, ToolArgs, parse_args};
        let parse = |value: Value| {
            let map = value.as_object().cloned();
            parse_args(AgentTool::SetSetting, map.as_ref())
        };
        assert_eq!(
            parse(serde_json::json!({"key": "text_size", "value": "large"})),
            Ok(ToolArgs::SetSetting {
                key: SettingKey::TextSize,
                value: Some(SettingValue::TextSize(TextSize::Large))
            })
        );
        assert_eq!(
            parse(serde_json::json!({"key": "theme", "value": "catppuccin-mocha"})),
            Ok(ToolArgs::SetSetting {
                key: SettingKey::Theme,
                value: Some(SettingValue::Theme(ColorTheme::CatppuccinMocha))
            })
        );
        assert_eq!(
            parse(serde_json::json!({"key": "font", "value": "ibm-plex"})),
            Ok(ToolArgs::SetSetting {
                key: SettingKey::Font,
                value: Some(SettingValue::Font(FontFamily::IbmPlex))
            })
        );
        // A name the user alone may change parses without looking at the value; the store refuses it.
        assert_eq!(
            parse(serde_json::json!({"key": "mirror.folder", "value": ["anything"]})),
            Ok(ToolArgs::SetSetting {
                key: SettingKey::MirrorFolder,
                value: None
            })
        );
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"key": "text_size"}),
            serde_json::json!({"key": "text_size", "value": "Large"}),
            serde_json::json!({"key": "text_size", "value": 1}),
            serde_json::json!({"key": "Text_Size", "value": "large"}),
            serde_json::json!({"key": "mcp_enabled", "value": "1"}),
            serde_json::json!({"key": ["text_size"], "value": "large"}),
            serde_json::json!({"key": null, "value": "large"}),
        ] {
            assert!(parse(bad.clone()).is_err(), "{bad}");
        }
        assert!(parse_args(AgentTool::SetSetting, None).is_err());
        assert_eq!(
            parse_args(AgentTool::GetSettings, None),
            Ok(ToolArgs::GetSettings)
        );
    }

    #[test]
    fn a_text_size_is_exactly_normal_or_large() {
        assert_eq!(parse_text_size("normal"), Some(TextSize::Normal));
        assert_eq!(parse_text_size("large"), Some(TextSize::Large));
        for wrong in ["Large", " large", "huge", "", "1.25"] {
            assert_eq!(parse_text_size(wrong), None);
        }
    }
}
