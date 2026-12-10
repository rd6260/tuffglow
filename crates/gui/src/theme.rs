//! Light and dark palettes. The interface itself stays neutral so the
//! keyboard color is the only strong color on screen.

use gpui::{Hsla, WindowAppearance, rgb, rgba};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::System => "Match system",
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            ThemeMode::System => "icons/monitor.svg",
            ThemeMode::Light => "icons/sun.svg",
            ThemeMode::Dark => "icons/moon.svg",
        }
    }

    pub fn is_dark(self, appearance: WindowAppearance) -> bool {
        match self {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    /// Window background.
    pub bg: Hsla,
    /// Cards.
    pub surface: Hsla,
    /// Recessed areas inside cards: segmented control tracks, inputs.
    pub inset: Hsla,
    /// The raised thumb of a segmented control.
    pub raised: Hsla,
    pub hover: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    /// Fill of an "on" switch and similar strong accents.
    pub strong: Hsla,
    pub on_strong: Hsla,
    pub shadow: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
}

impl Theme {
    pub fn light() -> Theme {
        Theme {
            dark: false,
            bg: rgb(0xf3f3f5).into(),
            surface: rgb(0xffffff).into(),
            inset: rgb(0xf0f0f3).into(),
            raised: rgb(0xffffff).into(),
            hover: rgba(0x18181b0a).into(),
            border: rgb(0xe6e6ea).into(),
            border_strong: rgb(0xd4d4da).into(),
            text: rgb(0x18181b).into(),
            text_muted: rgb(0x5b5b66).into(),
            text_faint: rgb(0x9b9ba6).into(),
            strong: rgb(0x18181b).into(),
            on_strong: rgb(0xffffff).into(),
            shadow: rgba(0x18181b14).into(),
            success: rgb(0x16a34a).into(),
            danger: rgb(0xdc2626).into(),
        }
    }

    pub fn dark() -> Theme {
        Theme {
            dark: true,
            bg: rgb(0x0c0c0e).into(),
            surface: rgb(0x151518).into(),
            inset: rgb(0x0f0f12).into(),
            raised: rgb(0x26262b).into(),
            hover: rgba(0xffffff0d).into(),
            border: rgb(0x222227).into(),
            border_strong: rgb(0x303036).into(),
            text: rgb(0xf4f4f5).into(),
            text_muted: rgb(0xa3a3ad).into(),
            text_faint: rgb(0x6b6b75).into(),
            strong: rgb(0xf4f4f5).into(),
            on_strong: rgb(0x0c0c0e).into(),
            shadow: rgba(0x00000066).into(),
            success: rgb(0x4ade80).into(),
            danger: rgb(0xf87171).into(),
        }
    }

    pub fn resolve(mode: ThemeMode, appearance: WindowAppearance) -> Theme {
        if mode.is_dark(appearance) {
            Theme::dark()
        } else {
            Theme::light()
        }
    }
}

/// GUI preferences, kept in `$XDG_CONFIG_HOME/tuffglow/gui.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Preferences {
    #[serde(default)]
    pub theme: ThemeMode,
}

impl Preferences {
    fn path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(base.join("tuffglow/gui.json"))
    }

    pub fn load() -> Preferences {
        Preferences::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Preferences::path() else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text + "\n");
        }
    }
}
