//! Appearance preferences (KINIG-187): selectable open-source color themes and embedded SIL OFL font sets.
//! Device-local (`app_setting`), never synced between devices.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Selectable color theme (12 dark + 4 light, matching `design/tokens/palettes/*.json`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "ColorTheme.ts")]
pub enum ColorTheme {
    #[default]
    Graphite,
    Nord,
    CatppuccinMocha,
    CatppuccinMacchiato,
    Dracula,
    Darcula,
    SolarizedDark,
    Monokai,
    GruvboxDark,
    TokyoNight,
    RosePine,
    OneDark,
    CatppuccinLatte,
    SolarizedLight,
    GruvboxLight,
    RosePineDawn,
}

impl ColorTheme {
    pub const ALL: [ColorTheme; 16] = [
        Self::Graphite,
        Self::Nord,
        Self::CatppuccinMocha,
        Self::CatppuccinMacchiato,
        Self::Dracula,
        Self::Darcula,
        Self::SolarizedDark,
        Self::Monokai,
        Self::GruvboxDark,
        Self::TokyoNight,
        Self::RosePine,
        Self::OneDark,
        Self::CatppuccinLatte,
        Self::SolarizedLight,
        Self::GruvboxLight,
        Self::RosePineDawn,
    ];

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Graphite => "graphite",
            Self::Nord => "nord",
            Self::CatppuccinMocha => "catppuccin-mocha",
            Self::CatppuccinMacchiato => "catppuccin-macchiato",
            Self::Dracula => "dracula",
            Self::Darcula => "darcula",
            Self::SolarizedDark => "solarized-dark",
            Self::Monokai => "monokai",
            Self::GruvboxDark => "gruvbox-dark",
            Self::TokyoNight => "tokyo-night",
            Self::RosePine => "rose-pine",
            Self::OneDark => "one-dark",
            Self::CatppuccinLatte => "catppuccin-latte",
            Self::SolarizedLight => "solarized-light",
            Self::GruvboxLight => "gruvbox-light",
            Self::RosePineDawn => "rose-pine-dawn",
        }
    }

    pub fn parse_strict(value: &str) -> Option<ColorTheme> {
        Self::ALL.into_iter().find(|t| t.as_setting() == value)
    }

    /// Reads from `app_setting`; unknown stored values fall back to `Graphite`.
    pub fn from_setting(value: &str) -> ColorTheme {
        Self::parse_strict(value).unwrap_or(Self::Graphite)
    }
}

/// Selectable embedded font set (5 SIL OFL sets, matching `design/tokens/fontsets/*.json`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "FontFamily.ts")]
pub enum FontFamily {
    #[default]
    Inter,
    IbmPlex,
    Literata,
    SourceSerif,
    JetbrainsMono,
}

impl FontFamily {
    pub const ALL: [FontFamily; 5] = [
        Self::Inter,
        Self::IbmPlex,
        Self::Literata,
        Self::SourceSerif,
        Self::JetbrainsMono,
    ];

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Inter => "inter",
            Self::IbmPlex => "ibm-plex",
            Self::Literata => "literata",
            Self::SourceSerif => "source-serif",
            Self::JetbrainsMono => "jetbrains-mono",
        }
    }

    pub fn parse_strict(value: &str) -> Option<FontFamily> {
        Self::ALL.into_iter().find(|f| f.as_setting() == value)
    }

    /// Reads from `app_setting`; unknown stored values fall back to `Inter`.
    pub fn from_setting(value: &str) -> FontFamily {
        Self::parse_strict(value).unwrap_or(Self::Inter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_round_trip_through_setting_and_json() {
        for theme in ColorTheme::ALL {
            assert_eq!(ColorTheme::parse_strict(theme.as_setting()), Some(theme));
            assert_eq!(ColorTheme::from_setting(theme.as_setting()), theme);
            let json = serde_json::to_string(&theme).unwrap();
            assert_eq!(json, format!("\"{}\"", theme.as_setting()));
        }
        assert_eq!(ColorTheme::from_setting("unknown"), ColorTheme::Graphite);
        assert_eq!(ColorTheme::parse_strict("unknown"), None);
    }

    #[test]
    fn fonts_round_trip_through_setting_and_json() {
        for font in FontFamily::ALL {
            assert_eq!(FontFamily::parse_strict(font.as_setting()), Some(font));
            assert_eq!(FontFamily::from_setting(font.as_setting()), font);
            let json = serde_json::to_string(&font).unwrap();
            assert_eq!(json, format!("\"{}\"", font.as_setting()));
        }
        assert_eq!(FontFamily::from_setting("comic-sans"), FontFamily::Inter);
        assert_eq!(FontFamily::parse_strict("comic-sans"), None);
    }
}
