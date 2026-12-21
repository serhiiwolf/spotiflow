mod artist;
mod collection;
mod home;
mod search;
mod settings;
mod track_table;

use crate::models::NavSection;
use crate::ui::app::SpotiflowApp;
use gpui::{div, prelude::*, px, Context};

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
