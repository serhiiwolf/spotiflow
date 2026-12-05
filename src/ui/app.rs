use crate::bridge::CoreBridge;
use crate::models::{
    ConnectionState, CoreEvent, NavSection, PlaybackSnapshot, Playlist, Track, UiCommand,
};
use crate::ui::theme::Theme;
use gpui::{
    div, prelude::*, px, AsyncApp, Context, FocusHandle, KeyDownEvent, MouseButton, Render,
    UniformListScrollHandle, WeakEntity, Window,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveInput {
    None,
    Search,
    QuickUri,
}

pub struct SpotiflowApp {
    pub bridge: CoreBridge,
    pub focus_handle: FocusHandle,
    pub active_section: NavSection,
    pub player_connection: ConnectionState,
    pub web_api_user: Option<String>,
    pub has_client_id: bool,
    pub playback: PlaybackSnapshot,
    pub liked_songs: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub active_playlist_tracks: Vec<Track>,
    pub search_results: Vec<Track>,
    pub active_input: ActiveInput,
    pub search_query: String,
    pub quick_uri_input: String,
    pub status_banner: Option<(String, bool)>,
    pub track_list_scroll: UniformListScrollHandle,
    pub playlist_scroll: UniformListScrollHandle,
    pub device_name: String,
}

impl SpotiflowApp {
    pub fn new(
        bridge: CoreBridge,
        device_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window);

        let event_rx = bridge.events();
        // Event-driven subscription: wakes GPUI only when Core emits an event (0% idle CPU)
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            while let Ok(event) = event_rx.recv().await {
                let alive = this
                    .update(cx, |app, cx| {
                        app.handle_core_event(event, cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        Self {
            bridge,
            focus_handle,
            active_section: NavSection::Home,
            player_connection: ConnectionState::Disconnected,
            web_api_user: None,
            has_client_id: false,
            playback: PlaybackSnapshot::default(),
            liked_songs: Vec::new(),
            playlists: Vec::new(),
            active_playlist_tracks: Vec::new(),
            search_results: Vec::new(),
            active_input: ActiveInput::None,
            search_query: String::new(),
            quick_uri_input: String::new(),
            status_banner: None,
            track_list_scroll: UniformListScrollHandle::new(),
            playlist_scroll: UniformListScrollHandle::new(),
            device_name,
        }
    }

    fn handle_core_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::PlayerConnectionChanged(state) => {
                self.player_connection = state;
            }
            CoreEvent::WebApiConnected { display_name } => {
                self.web_api_user = Some(display_name);
                self.has_client_id = true;
            }
            CoreEvent::WebApiAuthRequired { has_client_id } => {
                self.has_client_id = has_client_id;
            }
            CoreEvent::StatusMessage(msg) => {
                self.status_banner = Some((msg, false));
            }
            CoreEvent::ErrorMessage(err) => {
                self.status_banner = Some((err, true));
            }
            CoreEvent::PlaybackUpdated(snapshot) => {
                self.playback = snapshot;
            }
            CoreEvent::PositionTick {
                position_ms,
                duration_ms,
            } => {
                self.playback.position_ms = position_ms;
                if duration_ms > 0 {
                    self.playback.duration_ms = duration_ms;
                }
            }
            CoreEvent::LikedSongsLoaded(tracks) => {
                self.liked_songs = tracks;
            }
            CoreEvent::PlaylistsLoaded(playlists) => {
                self.playlists = playlists;
            }
            CoreEvent::PlaylistTracksLoaded {
                playlist_id,
                tracks,
            } => {
                if let NavSection::Playlist { id, .. } = &self.active_section {
                    if id == &playlist_id {
                        self.active_playlist_tracks = tracks;
                    }
                }
            }
            CoreEvent::SearchResultsLoaded { query, tracks } => {
                if query.is_empty() || query == self.search_query.trim() {
                    self.search_results = tracks;
                }
            }
        }
        cx.notify();
    }

    pub fn visible_tracks(&self) -> &[Track] {
        match &self.active_section {
            NavSection::LikedSongs => &self.liked_songs,
            NavSection::Playlist { .. } => &self.active_playlist_tracks,
            NavSection::Search => &self.search_results,
            NavSection::Home => &[],
        }
    }

    pub fn select_section(&mut self, section: NavSection, cx: &mut Context<Self>) {
        self.active_input = match section {
            NavSection::Search => ActiveInput::Search,
            _ => ActiveInput::None,
        };
        match &section {
            NavSection::LikedSongs => {
                if self.liked_songs.is_empty() {
                    self.bridge.send(UiCommand::LoadLikedSongs);
                }
            }
            NavSection::Playlist { id, .. } => {
                self.active_playlist_tracks.clear();
                self.bridge.send(UiCommand::LoadPlaylistTracks(id.clone()));
            }
            _ => {}
        }
        self.active_section = section;
        cx.notify();
    }

    pub fn play_visible_track(&mut self, index: usize) {
        let tracks = self.visible_tracks().to_vec();
        if !tracks.is_empty() && index < tracks.len() {
            self.bridge.send(UiCommand::PlayTracks {
                tracks,
                start_index: index,
            });
        }
    }

    pub fn submit_search(&mut self) {
        let q = self.search_query.trim().to_string();
        if !q.is_empty() {
            self.bridge.send(UiCommand::Search(q));
        }
    }

    pub fn submit_quick_uri(&mut self) {
        let uri = self.quick_uri_input.trim().to_string();
        if !uri.is_empty() {
            self.bridge.send(UiCommand::PlayUri(uri));
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;

        // Global shortcuts that work anywhere
        if ctrl && key.eq_ignore_ascii_case("k") {
            self.active_section = NavSection::Search;
            self.active_input = ActiveInput::Search;
            cx.notify();
            return;
        }

        if self.active_input != ActiveInput::None {
            let target_buf = match self.active_input {
                ActiveInput::Search => &mut self.search_query,
                ActiveInput::QuickUri => &mut self.quick_uri_input,
                ActiveInput::None => unreachable!(),
            };

            if key == "escape" {
                self.active_input = ActiveInput::None;
                cx.notify();
                return;
            }
            if key == "backspace" {
                target_buf.pop();
                cx.notify();
                return;
            }
            if key == "enter" {
                match self.active_input {
                    ActiveInput::Search => self.submit_search(),
                    ActiveInput::QuickUri => self.submit_quick_uri(),
                    ActiveInput::None => {}
                }
                cx.notify();
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("v") {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let clean = text.replace(['\r', '\n'], "");
                    target_buf.push_str(&clean);
                    cx.notify();
                }
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("u") {
                target_buf.clear();
                cx.notify();
                return;
            }
            if !ctrl && !event.keystroke.modifiers.alt {
                if let Some(ch) = &event.keystroke.key_char {
                    if !ch.chars().any(|c| c.is_control()) {
                        target_buf.push_str(ch);
                        cx.notify();
                    }
                } else if key == "space" {
                    target_buf.push(' ');
                    cx.notify();
                }
            }
            return;
        }

        // Player shortcuts when no input field is focused
        match key {
            "space" => self.bridge.send(UiCommand::TogglePlayPause),
            "/" => {
                self.active_section = NavSection::Search;
                self.active_input = ActiveInput::Search;
                cx.notify();
            }
            "right" if ctrl => self.bridge.send(UiCommand::NextTrack),
            "left" if ctrl => self.bridge.send(UiCommand::PrevTrack),
            "up" if ctrl => {
                let next = (self.playback.volume + 0.05).min(1.0);
                self.playback.volume = next;
                self.bridge.send(UiCommand::SetVolume(next));
                cx.notify();
            }
            "down" if ctrl => {
                let next = (self.playback.volume - 0.05).max(0.0);
                self.playback.volume = next;
                self.bridge.send(UiCommand::SetVolume(next));
                cx.notify();
            }
            _ => {}
        }
    }
}

impl Render for SpotiflowApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus_handle = self.focus_handle.clone();

        div()
            .id("spotiflow-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                focus_handle.focus(window);
            })
            .flex()
            .flex_col()
            .size_full()
            .bg(Theme::bg_base())
            .text_color(Theme::text_primary())
            .child(
                // Top workspace: Sidebar + Main Content
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(self.render_sidebar(cx))
                    .child(self.render_content(cx)),
            )
            .child(self.render_player_bar(cx))
    }
}
