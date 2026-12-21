use gpui::{rgb, rgba, Rgba};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeKind {
    GruvboxMaterialDark,
    GruvboxMaterialLight,
    RedBullSuzuka,
}

impl ThemeKind {
    pub const ALL: [ThemeKind; 3] = [
        ThemeKind::GruvboxMaterialDark,
        ThemeKind::GruvboxMaterialLight,
        ThemeKind::RedBullSuzuka,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            ThemeKind::GruvboxMaterialDark => "Gruvbox Material Dark",
            ThemeKind::GruvboxMaterialLight => "Gruvbox Material Light",
            ThemeKind::RedBullSuzuka => "Red Bull Suzuka",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            ThemeKind::GruvboxMaterialDark => "gruvbox-dark",
            ThemeKind::GruvboxMaterialLight => "gruvbox-light",
            ThemeKind::RedBullSuzuka => "redbull-suzuka",
        }
    }

    pub fn from_name(input: &str) -> Option<Self> {
        let norm = input.trim().to_ascii_lowercase().replace('_', "-");
        match norm.as_str() {
            "1" | "dark" | "gruvbox" | "gruvbox-dark" | "gruvbox-material-dark" => {
                Some(ThemeKind::GruvboxMaterialDark)
            }
            "2" | "light" | "gruvbox-light" | "gruvbox-material-light" => {
                Some(ThemeKind::GruvboxMaterialLight)
            }
            "3" | "suzuka" | "redbull" | "redbull-suzuka" | "red-bull-suzuka" => {
                Some(ThemeKind::RedBullSuzuka)
            }
            _ => None,
        }
    }

    pub fn preview_dots(self) -> [Rgba; 4] {
        let p = self.palette();
        match self {
            ThemeKind::GruvboxMaterialDark | ThemeKind::GruvboxMaterialLight => [
                p.surface_canvas,
                p.accent_primary,
                p.accent_secondary,
                p.accent_command,
            ],
            ThemeKind::RedBullSuzuka => [
                p.surface_canvas,
                p.accent_primary,
                p.surface_chrome,
                p.accent_secondary,
            ],
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            // 01 · Gruvbox Material Dark (Default · Warm charcoal studio — Unslop ramp)
            ThemeKind::GruvboxMaterialDark => ThemePalette {
                surface_chrome: rgb(0x1D2021),
                surface_canvas: rgb(0x232322),
                surface_panel: rgb(0x2B2928),
                surface_elevated: rgb(0x353230),
                surface_selected: rgb(0x3E3A37),
                surface_track_bg: rgb(0x4A4440),

                border_subtle: rgba(0xD4BE9814),
                border_default: rgba(0xD4BE9820),
                border_strong: rgba(0xD4BE9830),

                text_bright: rgb(0xEAE0CC),
                text_primary: rgb(0xDFD4BE),
                text_secondary: rgb(0xA89984),
                text_muted: rgb(0x8C7E70),
                text_subtle: rgb(0x7C6F64),
                text_on_accent: rgb(0x1D2021),

                chrome_text: rgb(0xEAE0CC),
                chrome_secondary: rgb(0xA89984),
                chrome_subtle: rgb(0x7C6F64),
                chrome_surface: rgb(0x2B2928),
                chrome_elevated: rgb(0x353230),
                chrome_border: rgba(0xD4BE9818),

                accent_primary: rgb(0xA9B665),
                accent_secondary: rgb(0xD8A657),
                accent_command: rgb(0xE78A4E),
                accent_liked: rgb(0xEA6962),
                accent_connected: rgb(0x89B482),
                accent_info: rgb(0x7DAEA3),
                accent_radio: rgb(0xD3869B),
            },

            // 02 · Gruvbox Material Light (Warm parchment daylight mode)
            ThemeKind::GruvboxMaterialLight => ThemePalette {
                surface_chrome: rgb(0xEBDBB2),
                surface_canvas: rgb(0xFBF1C7),
                surface_panel: rgb(0xF2E5BC),
                surface_elevated: rgb(0xE8DAB0),
                surface_selected: rgb(0xDFD0A3),
                surface_track_bg: rgb(0xD5C4A1),

                border_subtle: rgba(0x4F382914),
                border_default: rgba(0x4F382920),
                border_strong: rgba(0x4F382930),

                text_bright: rgb(0x4F3829),
                text_primary: rgb(0x654735),
                text_secondary: rgb(0x7C6F64),
                text_muted: rgb(0x8C7B6B),
                text_subtle: rgb(0x9E8D7B),
                text_on_accent: rgb(0xFBF1C7),

                chrome_text: rgb(0x4F3829),
                chrome_secondary: rgb(0x654735),
                chrome_subtle: rgb(0x7C6F64),
                chrome_surface: rgb(0xF7ECC8),
                chrome_elevated: rgb(0xE2D2A6),
                chrome_border: rgba(0x4F38291E),

                accent_primary: rgb(0x6C782E),
                accent_secondary: rgb(0xB47109),
                accent_command: rgb(0xC35E0A),
                accent_liked: rgb(0xC14A4A),
                accent_connected: rgb(0x4C7A5D),
                accent_info: rgb(0x45707A),
                accent_radio: rgb(0x945E80),
            },

            // 03 · Red Bull Suzuka (Japanese GP White · Honda Crimson & Navy)
            ThemeKind::RedBullSuzuka => ThemePalette {
                surface_chrome: rgb(0x141B2D),
                surface_canvas: rgb(0xF6F5F1),
                surface_panel: rgb(0xECEAE3),
                surface_elevated: rgb(0xE2DFD6),
                surface_selected: rgb(0xDAD6CB),
                surface_track_bg: rgb(0xC8C3B6),

                border_subtle: rgba(0x141B2D14),
                border_default: rgba(0x141B2D20),
                border_strong: rgba(0x141B2D30),

                text_bright: rgb(0x141B2D),
                text_primary: rgb(0x1F293D),
                text_secondary: rgb(0x4E576B),
                text_muted: rgb(0x7C8496),
                text_subtle: rgb(0x8E96A8),
                text_on_accent: rgb(0xF6F5F1),

                // TopBar & StatusBar sit on dark Navy Chrome (#141b2d)
                chrome_text: rgb(0xF6F5F1),
                chrome_secondary: rgb(0xC8D0E0),
                chrome_subtle: rgb(0x8892A8),
                chrome_surface: rgb(0x1D263E),
                chrome_elevated: rgb(0x26314F),
                chrome_border: rgba(0xF6F5F11A),

                accent_primary: rgb(0xD81E28),
                accent_secondary: rgb(0xE8A900),
                accent_command: rgb(0xD81E28),
                accent_liked: rgb(0xD81E28),
                accent_connected: rgb(0x38B29A),
                accent_info: rgb(0x1E429F),
                accent_radio: rgb(0xE8A900),
            },
        }
    }
}

/// 22 semantic design tokens from Figma (`03 · Foundations & Tokens`)
/// plus chrome-specific contrast tokens so Navy Chrome TopBar in Red Bull Suzuka stays crisp.
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub surface_chrome: Rgba,
    pub surface_canvas: Rgba,
    pub surface_panel: Rgba,
    pub surface_elevated: Rgba,
    pub surface_selected: Rgba,
    pub surface_track_bg: Rgba,

    pub border_subtle: Rgba,
    pub border_default: Rgba,
    pub border_strong: Rgba,

    pub text_bright: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub text_subtle: Rgba,
    pub text_on_accent: Rgba,

    pub chrome_text: Rgba,
    pub chrome_secondary: Rgba,
    pub chrome_subtle: Rgba,
    pub chrome_surface: Rgba,
    pub chrome_elevated: Rgba,
    pub chrome_border: Rgba,

    pub accent_primary: Rgba,
    pub accent_secondary: Rgba,
    pub accent_command: Rgba,
    pub accent_liked: Rgba,
    pub accent_connected: Rgba,
    pub accent_info: Rgba,
    pub accent_radio: Rgba,
}

impl ThemePalette {
    /// Deterministic fallback swatch color matching Figma's 6 colorful cover squares.
    pub fn swatch_for_index(&self, index: usize) -> Rgba {
        let swatches = [
            self.accent_command,
            self.accent_info,
            self.accent_secondary,
            self.accent_radio,
            self.accent_liked,
            self.accent_connected,
            self.accent_primary,
        ];
        swatches[index % swatches.len()]
    }
}

fn default_theme_kind() -> ThemeKind {
    ThemeKind::GruvboxMaterialDark
}

use crate::models::RepeatMode;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedUiPrefs {
    #[serde(default = "default_theme_kind")]
    pub theme: ThemeKind,
    #[serde(default)]
    pub audio_output_device: Option<String>,
    #[serde(default = "default_volume")]
    pub volume: f32,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default = "default_repeat_slug")]
    pub repeat_mode: String,
    #[serde(default = "default_autoplay")]
    pub autoplay_enabled: bool,
    #[serde(default)]
    pub viz_mode_index: usize,
    #[serde(default)]
    pub viz_extra_quality: bool,
    #[serde(default = "default_viz_sync_delay_ms")]
    pub viz_sync_delay_ms: u32,
    #[serde(default = "default_window_width")]
    pub window_width: f32,
    #[serde(default = "default_window_height")]
    pub window_height: f32,
    #[serde(default)]
    pub window_maximized: bool,
    #[serde(default)]
    pub minimize_to_tray: bool,
    #[serde(default = "default_waveform_recording")]
    pub waveform_recording: bool,
}

fn default_waveform_recording() -> bool {
    true
}

fn default_volume() -> f32 {
    0.78
}

fn default_repeat_slug() -> String {
    "off".to_string()
}

fn default_autoplay() -> bool {
    true
}

fn default_viz_sync_delay_ms() -> u32 {
    480
}

fn default_window_width() -> f32 {
    1260.0
}

fn default_window_height() -> f32 {
    780.0
}

impl Default for SavedUiPrefs {
    fn default() -> Self {
        Self {
            theme: default_theme_kind(),
            audio_output_device: None,
            volume: default_volume(),
            shuffle: false,
            repeat_mode: default_repeat_slug(),
            autoplay_enabled: default_autoplay(),
            viz_mode_index: 0,
            viz_extra_quality: false,
            viz_sync_delay_ms: default_viz_sync_delay_ms(),
            window_width: default_window_width(),
            window_height: default_window_height(),
            window_maximized: false,
            minimize_to_tray: false,
            waveform_recording: default_waveform_recording(),
        }
    }
}

impl SavedUiPrefs {
    pub fn repeat_mode_enum(&self) -> RepeatMode {
        match self.repeat_mode.as_str() {
            "context" => RepeatMode::Context,
            "track" => RepeatMode::Track,
            _ => RepeatMode::Off,
        }
    }

    pub fn repeat_slug(mode: RepeatMode) -> String {
        match mode {
            RepeatMode::Off => "off",
            RepeatMode::Context => "context",
            RepeatMode::Track => "track",
        }
        .to_string()
    }
}

pub fn load_ui_prefs(path: &Path) -> SavedUiPrefs {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<SavedUiPrefs>(&s).ok())
        .unwrap_or_default()
}

pub fn save_ui_prefs(path: &Path, prefs: &SavedUiPrefs) {
    if let Ok(json) = serde_json::to_string_pretty(prefs) {
        let _ = std::fs::write(path, json);
    }
}

pub fn save_theme_pref(path: &Path, theme: ThemeKind) {
    let mut prefs = load_ui_prefs(path);
    prefs.theme = theme;
    save_ui_prefs(path, &prefs);
}

pub fn load_saved_audio_output(path: &Path) -> Option<String> {
    load_ui_prefs(path)
        .audio_output_device
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn save_audio_output_pref(path: &Path, device: Option<String>) {
    let mut prefs = load_ui_prefs(path);
    prefs.audio_output_device = device
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    save_ui_prefs(path, &prefs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_ui_prefs_backwards_compatible_with_legacy_json() {
        let legacy = r#"{"theme":"RedBullSuzuka","audio_output_device":"Headphones"}"#;
        let parsed: SavedUiPrefs = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.theme, ThemeKind::RedBullSuzuka);
        assert_eq!(parsed.audio_output_device.as_deref(), Some("Headphones"));
        assert!((parsed.volume - 0.78).abs() < 0.001);
        assert_eq!(parsed.repeat_mode_enum(), RepeatMode::Off);
        assert!(parsed.autoplay_enabled);
        assert_eq!(parsed.viz_sync_delay_ms, 480);
    }
}
