use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub artists: String,
    pub album: String,
    pub duration_ms: u32,
    pub cover_url: Option<String>,
}

impl Track {
    pub fn formatted_duration(&self) -> String {
        format_ms(self.duration_ms)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub track_count: u32,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavSection {
    Home,
    LikedSongs,
    Search,
    Playlist { id: String, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Connected { username: String },
    Error(String),
}

#[derive(Debug, Clone)]
pub struct PlaybackSnapshot {
    pub current_track: Option<Track>,
    pub is_playing: bool,
    pub is_loading: bool,
    pub position_ms: u32,
    pub duration_ms: u32,
    /// Normalized volume 0.0..=1.0
    pub volume: f32,
    pub queue: Vec<Track>,
    pub queue_index: Option<usize>,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            current_track: None,
            is_playing: false,
            is_loading: false,
            position_ms: 0,
            duration_ms: 0,
            volume: 0.7,
            queue: Vec::new(),
            queue_index: None,
        }
    }
}

/// Commands sent from GPUI UI thread -> Tokio background runtime
#[derive(Debug, Clone)]
pub enum UiCommand {
    /// Authenticate native librespot audio session (OAuth PKCE / cached credentials)
    ConnectPlayer,
    /// Authenticate Spotify Web API (OAuth PKCE) for library/playlists/search
    ConnectWebApi,
    /// Play a specific track list starting at index
    PlayTracks { tracks: Vec<Track>, start_index: usize },
    /// Play a raw Spotify URI or track ID directly (works even without Web API)
    PlayUri(String),
    TogglePlayPause,
    NextTrack,
    PrevTrack,
    SeekMs(u32),
    SetVolume(f32),
    /// Load library data
    LoadLikedSongs,
    LoadPlaylists,
    LoadPlaylistTracks(String),
    Search(String),
    Shutdown,
}

/// Events sent from Tokio background runtime -> GPUI UI thread
#[derive(Debug, Clone)]
pub enum CoreEvent {
    PlayerConnectionChanged(ConnectionState),
    WebApiConnected { display_name: String },
    WebApiAuthRequired { has_client_id: bool },
    StatusMessage(String),
    ErrorMessage(String),
    PlaybackUpdated(PlaybackSnapshot),
    PositionTick { position_ms: u32, duration_ms: u32 },
    LikedSongsLoaded(Vec<Track>),
    PlaylistsLoaded(Vec<Playlist>),
    PlaylistTracksLoaded { playlist_id: String, tracks: Vec<Track> },
    SearchResultsLoaded { query: String, tracks: Vec<Track> },
}

pub fn format_ms(ms: u32) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins}:{secs:02}")
}
