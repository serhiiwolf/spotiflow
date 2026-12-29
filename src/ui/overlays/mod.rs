mod command_palette;
mod devices;
mod manual;
mod menus;
mod playlists;

use crate::ui::app::{OverlayKind, SpotiflowApp};
use gpui::{AnyElement, Context, IntoElement, Pixels, Size};

pub const COMMAND_HINTS: [(&str, &str, &str); 29] = [
    (":pl new <name>", "Create a new private Spotify playlist", "pl new "),
    (":pl delete", "Delete the currently open owned playlist", "pl delete"),
    (":pl-add", "Add selected or playing track to a playlist (P)", "pl-add"),
    (":lyrics", "Toggle synced lyrics for the current track (L)", "lyrics"),
    (":waveform [on|off]", "Open Waveform view (W) or toggle auto-recording", "waveform "),
    (":queue-add", "Add selected track to playback queue (Q)", "queue-add"),
    (":queue-clear", "Clear upcoming tracks from playback queue", "queue-clear"),
    (":logout", "Sign out and clear saved Spotify tokens", "logout"),
    (":man", "Open full Keybindings & Command Manual (?)", "man"),
    (":discover", "Open Local Discover Weekly mix", "discover"),
    (":mood <focus|energy|chill|night|match>", "Play BPM & energy matched Mood mix", "mood "),
    (":autoplay [on|off|now]", "Toggle endless Smart Queue (a) or fill now", "autoplay "),
    (":dislike | :mute-artist", "Hide track (x) or artist from recommendations", "dislike"),
    (":taste", "Show local SQLite Taste Profile & avg BPM", "taste"),
    (":devices [name]", "Open Connect picker (d) or transfer to device", "devices"),
    (":viz [1-9|extra|normal]", "Open visualizer, switch mode, or set quality", "viz"),
    (":viz sync <ms|+20>", "Adjust speaker-sync delay (default 480 ms)", "viz sync "),
    (":theme <scheme|next>", "Switch color scheme or cycle (t / T)", "theme "),
    (":pl <query|refresh>", "Jump to playlist, open Playlists, or refresh", "pl "),
    (":home [all|top|artists|refresh]", "Jump to Home, filter mixes, or refresh seeds", "home "),
    (":seek <+10|-10|1:30>", "Seek playback relative or to timestamp", "seek "),
    (":v <0-100|+10|-10>", "Set or adjust playback volume", "v "),
    (":mute | :unmute", "Mute or unmute audio playback (m)", "mute"),
    (":like | :unlike", "Like or unlike active track (f)", "like"),
    (":flow | :seed", "Play Instant Flow (F) or Seed Radio (g)", "flow"),
    (":similar <count>", "Queue radio tracks matching current song (R)", "similar 5"),
    (":s <query|clear>", "Search Spotify or clear query (/ / Ctrl+L)", "s "),
    (":player start|stop|toggle", "Control built-in librespot engine (Ctrl+P)", "player "),
    (":auth | :sync | :fs", "Re-auth Spotify, sync playlists, fullscreen", "auth"),
];

pub fn filtered_command_hints(input: &str) -> Vec<(&'static str, &'static str, &'static str)> {
    let query = input.trim().to_lowercase();
    COMMAND_HINTS
        .iter()
        .copied()
        .filter(|(syntax, desc, _)| {
            query.is_empty()
                || syntax.to_lowercase().contains(&query)
                || desc.to_lowercase().contains(&query)
        })
        .take(12)
        .collect()
}

impl SpotiflowApp {
    pub fn render_overlay(
        &self,
        is_fullscreen: bool,
        window_size: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match self.overlay {
            OverlayKind::None => None,
            OverlayKind::BrandMenu => Some(self.render_brand_menu_overlay(cx).into_any_element()),
            OverlayKind::ThemeMenu => Some(self.render_theme_burger_overlay(cx).into_any_element()),
            OverlayKind::DevicesMenu => Some(self.render_devices_overlay(cx).into_any_element()),
            OverlayKind::Manual => Some(self.render_manual_overlay(cx).into_any_element()),
            OverlayKind::CommandPalette => {
                Some(self.render_command_palette_overlay(cx).into_any_element())
            }
            OverlayKind::AddToPlaylist => {
                Some(self.render_add_to_playlist_overlay(cx).into_any_element())
            }
            OverlayKind::CreatePlaylist => {
                Some(self.render_create_playlist_overlay(cx).into_any_element())
            }
            OverlayKind::TrackContextMenu => Some(
                self.render_track_context_menu_overlay(window_size, cx)
                    .into_any_element(),
            ),
            OverlayKind::Visualizer => Some(
                self.render_visualizer_overlay(is_fullscreen, cx)
                    .into_any_element(),
            ),
        }
    }
}
