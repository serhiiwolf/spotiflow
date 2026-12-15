use crate::ui::theme::ThemePalette;
use gpui::{div, img, prelude::*, px, svg, AnyElement, FontWeight, Rgba, SharedString};
use std::path::Path;
use std::sync::Arc;

#[cfg(target_os = "windows")]
pub const UI_FONT: &str = "Segoe UI";
#[cfg(not(target_os = "windows"))]
pub const UI_FONT: &str = "sans-serif";

#[cfg(target_os = "windows")]
pub const MONO_FONT: &str = "Cascadia Mono";
#[cfg(not(target_os = "windows"))]
pub const MONO_FONT: &str = "monospace";

/// Figma `KbdBadge` (`5:2`): Monospace keyboard shortcut badge for TUI-hybrid hints.
pub fn kbd_badge(label: &'static str, theme: &ThemePalette) -> impl IntoElement {
    div()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .bg(theme.surface_elevated)
        .border_1()
        .border_color(theme.border_default)
        .flex()
        .items_center()
        .justify_center()
        .font_family(MONO_FONT)
        .font_weight(FontWeight::BOLD)
        .text_size(px(11.0))
        .line_height(px(14.0))
        .text_color(theme.text_muted)
        .child(label)
}

/// TopBar variant of `KbdBadge` tuned for `surface_chrome` contrast (especially Red Bull Suzuka Navy Chrome).
pub fn chrome_kbd_badge(label: &'static str, theme: &ThemePalette) -> impl IntoElement {
    div()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .bg(theme.chrome_elevated)
        .border_1()
        .border_color(theme.chrome_border)
        .flex()
        .items_center()
        .justify_center()
        .font_family(MONO_FONT)
        .font_weight(FontWeight::BOLD)
        .text_size(px(11.0))
        .line_height(px(14.0))
        .text_color(theme.chrome_subtle)
        .child(label)
}

/// Figma `PlayButton` (`5:11`): Primary 40×40 circular playback control.
pub fn play_circle_icon(is_playing: bool, theme: &ThemePalette) -> impl IntoElement {
    let icon_path = if is_playing {
        "icons/pause.svg"
    } else {
        "icons/play.svg"
    };
    div()
        .size(px(40.0))
        .rounded_full()
        .bg(theme.accent_primary)
        .flex()
        .items_center()
        .justify_center()
        .child(
            svg()
                .path(icon_path)
                .size(px(18.0))
                .text_color(theme.text_on_accent),
        )
}

/// Cover art box that renders the cached Spotify cover image if available,
/// falling back cleanly to a theme-tinted swatch square (`swatch_for_index`).
pub fn cover_thumbnail(
    cached_path: Option<Arc<Path>>,
    size_px: f32,
    radius_px: f32,
    fallback_bg: Rgba,
) -> AnyElement {
    if let Some(path) = cached_path {
        div()
            .size(px(size_px))
            .flex_none()
            .rounded(px(radius_px))
            .bg(fallback_bg)
            .overflow_hidden()
            .child(img(path).size(px(size_px)).rounded(px(radius_px)))
            .into_any_element()
    } else {
        div()
            .size(px(size_px))
            .flex_none()
            .rounded(px(radius_px))
            .bg(fallback_bg)
            .into_any_element()
    }
}

/// Figma `PlaylistCoverArt` (`6:127`, 148×148): Renders real cached cover if present,
/// or the signature retro Synthwave Sun (`icons/sun.svg` + scanlines + `SPOTIFLOW // 320` label).
pub fn hero_cover_art(
    cached_path: Option<Arc<Path>>,
    badge_text: &str,
    theme: &ThemePalette,
) -> AnyElement {
    if let Some(path) = cached_path {
        return div()
            .size(px(148.0))
            .flex_none()
            .rounded(px(6.0))
            .border_1()
            .border_color(theme.border_default)
            .bg(theme.surface_elevated)
            .overflow_hidden()
            .child(img(path).size(px(148.0)).rounded(px(6.0)))
            .into_any_element();
    }

    let badge = SharedString::from(badge_text.to_string());
    div()
        .size(px(148.0))
        .flex_none()
        .rounded(px(6.0))
        .border_1()
        .border_color(theme.border_default)
        .bg(theme.surface_chrome)
        .overflow_hidden()
        .relative()
        .flex()
        .flex_col()
        .items_center()
        .justify_between()
        .pt(px(18.0))
        .pb(px(8.0))
        .child(img("icons/sun.svg").size(px(84.0)))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(div().w_full().h(px(2.0)).bg(theme.accent_primary))
                .child(
                    div()
                        .px(px(10.0))
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(11.0))
                        .line_height(px(14.0))
                        .text_color(theme.chrome_text)
                        .child(badge),
                ),
        )
        .into_any_element()
}
