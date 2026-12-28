mod artist;
mod collection;
mod home;
mod search;
mod settings;
mod track_table;

use crate::models::{MusicalKey, NavSection};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::MONO_FONT;
use crate::ui::theme::ThemePalette;
use crate::ui::visualizer::with_alpha;
use gpui::{div, prelude::*, px, Context, FontWeight, SharedString};

/// Fixed 40×20px monospace Camelot key pill for track lists:
/// shows Camelot (`1A`–`12B`) at rest, swaps in-place to Classic (`Am`, `F#m`, `C`) on hover
/// with zero layout shift, and highlights in `theme.accent_primary` when matching the playing track's key.
pub(super) fn camelot_key_badge(
    slot_id: SharedString,
    key: Option<MusicalKey>,
    playing_key: Option<MusicalKey>,
    is_hovered: bool,
    theme: ThemePalette,
    cx: &mut Context<SpotiflowApp>,
) -> impl IntoElement {
    let Some(mk) = key else {
        return div()
            .w(px(40.0))
            .h(px(20.0))
            .flex_shrink_0()
            .into_any_element();
    };

    let matches_playing = playing_key == Some(mk);
    let label = if is_hovered { mk.classic() } else { mk.camelot() };
    let (bg, border, text) = if is_hovered {
        (
            theme.surface_selected,
            if matches_playing {
                with_alpha(theme.accent_primary, 0.50)
            } else {
                theme.border_strong
            },
            theme.text_bright,
        )
    } else if matches_playing {
        (
            with_alpha(theme.accent_primary, 0.08),
            with_alpha(theme.accent_primary, 0.28),
            theme.accent_primary,
        )
    } else {
        (theme.surface_panel, theme.border_subtle, theme.text_secondary)
    };

    let slot_for_hover = slot_id.clone();
    div()
        .id(slot_id)
        .w(px(40.0))
        .h(px(20.0))
        .flex_shrink_0()
        .rounded(px(4.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .font_family(MONO_FONT)
        .text_size(px(10.5))
        .line_height(px(14.0))
        .font_weight(if is_hovered || matches_playing {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(text)
        .whitespace_nowrap()
        .on_hover(cx.listener(move |this, hovered, _window, cx| {
            if *hovered {
                if this.hovered_key_slot.as_ref() != Some(&slot_for_hover) {
                    this.hovered_key_slot = Some(slot_for_hover.clone());
                    cx.notify();
                }
            } else if this.hovered_key_slot.as_ref() == Some(&slot_for_hover) {
                this.hovered_key_slot = None;
                cx.notify();
            }
        }))
        .child(label)
        .into_any_element()
}

impl SpotiflowApp {
    pub fn render_content(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let body = match &self.active_section {
            NavSection::Home => self.render_home_screen(cx).into_any_element(),
            NavSection::Search => self.render_search_screen(cx).into_any_element(),
            NavSection::Lyrics => self.render_lyrics_view(cx).into_any_element(),
            NavSection::Waveform => self.render_waveform_view(cx).into_any_element(),
            NavSection::Settings => self.render_settings_screen(cx).into_any_element(),
            NavSection::PlaylistsOverview => {
                self.render_playlists_overview(cx).into_any_element()
            }
            NavSection::LikedSongs => self
                .render_collection_screen(
                    "COLLECTION · LIKED",
                    "Liked Songs",
                    "Your saved library tracks across all devices.",
                    "LIKED // 320",
                    None,
                    cx,
                )
                .into_any_element(),
            NavSection::Recent => self
                .render_collection_screen(
                    "HISTORY · RECENT",
                    "Recently Played",
                    "Latest tracks streamed across your Spotify sessions.",
                    "RECENT // 320",
                    None,
                    cx,
                )
                .into_any_element(),
            NavSection::TopTracks => self
                .render_collection_screen(
                    "PROFILE · TOP TRACKS",
                    "Top Tracks",
                    "Most replayed tracks in your personal rotation.",
                    "TOP // 320",
                    None,
                    cx,
                )
                .into_any_element(),
            NavSection::Queue => self
                .render_collection_screen(
                    "PLAYBACK · QUEUE",
                    "Playback Queue",
                    "Active track queue and similar radio recommendations.",
                    "QUEUE // 320",
                    None,
                    cx,
                )
                .into_any_element(),
            NavSection::Playlist { id, name } => {
                let pl_meta = self.playlists.iter().find(|p| &p.id == id);
                let mix_meta = self.home_mixes.iter().find(|m| &m.playlist_id == id);
                let owner = pl_meta
                    .map(|p| p.owner.clone())
                    .unwrap_or_else(|| "Spotify".to_string());
                let cover = pl_meta
                    .and_then(|p| p.cover_url.as_deref())
                    .or_else(|| mix_meta.and_then(|m| m.cover_url.as_deref()))
                    .and_then(|u| self.cover_paths.get(u).cloned());
                let title = name.clone();
                let desc = mix_meta
                    .map(|m| m.subtitle.clone())
                    .unwrap_or_else(|| {
                        format!("Curated playlist by {owner} · native 320kbps playback.")
                    });
                let tag = if id.starts_with("rec:") {
                    "SMART MIX · LOCAL ENGINE"
                } else if mix_meta.is_some() {
                    "RADIO MIX · SPCLIENT"
                } else {
                    "PLAYLIST · PUBLIC"
                };
                self.render_collection_screen(tag, &title, &desc, "SYNTH // 84", cover, cx)
                    .into_any_element()
            }
            NavSection::Artist { .. } => self.render_artist_screen(cx).into_any_element(),
            NavSection::Album {
                name,
                artist_name,
                release_year,
                cover_url,
                ..
            } => {
                let title = name.clone();
                let artist = artist_name.clone();
                let year = release_year.clone();
                let cover = cover_url
                    .as_deref()
                    .and_then(|u| self.cover_paths.get(u).cloned());
                let badge = format!("ALBUM // {year}");
                let desc = format!("← Backspace  ·  {artist} ↗");
                self.render_collection_screen("ALBUM", &title, &desc, &badge, cover, cx)
                    .into_any_element()
            }
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(theme.surface_canvas)
            .px(px(24.0))
            .pt(px(16.0))
            .pb(px(12.0))
            .overflow_hidden()
            .child(body)
    }
}
