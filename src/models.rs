use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
        if self.duration_ms == 0 {
            return "--:--".to_string();
        }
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopArtist {
    pub id: String,
    pub name: String,
    pub uri: String,
    pub image_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotifyDevice {
    pub id: String,
    pub name: String,
    pub device_type: String,
    pub is_active: bool,
    pub volume_percent: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HomeMixSource {
    TopTrack,
    TopArtist,
    RecentTrack,
    LikedSeed,
}

impl HomeMixSource {
    pub fn as_str(self) -> &'static str {
        match self {
            HomeMixSource::TopTrack => "top",
            HomeMixSource::TopArtist => "artist",
            HomeMixSource::RecentTrack => "recent",
            HomeMixSource::LikedSeed => "liked",
        }
    }

    pub fn from_str(raw: &str) -> Self {
        match raw {
            "artist" => HomeMixSource::TopArtist,
            "recent" => HomeMixSource::RecentTrack,
            "liked" => HomeMixSource::LikedSeed,
            _ => HomeMixSource::TopTrack,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeMixFilter {
    All,
    TopSeeds,
    ArtistSeeds,
    RecentSeeds,
    LikedSeeds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeMix {
    pub playlist_id: String,
    pub playlist_uri: String,
    pub title: String,
    pub subtitle: String,
    pub seed_badge: String,
    pub tag_label: String,
    pub monogram: String,
    pub track_count: u32,
    pub cover_url: Option<String>,
    pub source: HomeMixSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavSection {
    Home,
    LikedSongs,
    PlaylistsOverview,
    Search,
    Recent,
    TopTracks,
    Queue,
    Settings,
    Playlist { id: String, name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    Context,
    Track,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            RepeatMode::Off => RepeatMode::Context,
            RepeatMode::Context => RepeatMode::Track,
            RepeatMode::Track => RepeatMode::Off,
        }
    }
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
    pub shuffle: bool,
    pub repeat_mode: RepeatMode,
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
            volume: 0.78,
            shuffle: false,
            repeat_mode: RepeatMode::Off,
            queue: Vec::new(),
            queue_index: None,
        }
    }
}

/// Commands sent from GPUI UI thread -> Tokio background runtime
#[derive(Debug, Clone)]
pub enum UiCommand {
    ConnectPlayer,
    StopPlayer,
    ConnectWebApi,
    PlayTracks {
        tracks: Vec<Track>,
        start_index: usize,
        context_uri: Option<String>,
        shuffle: bool,
    },
    PlayUri(String),
    TogglePlayPause,
    NextTrack,
    PrevTrack,
    SeekMs(u32),
    SetVolume(f32),
    SetShuffle(bool),
    SetRepeat(RepeatMode),
    QueueSimilar {
        seed: Track,
        count: usize,
    },
    ToggleLikeTrack {
        uri: String,
        save: bool,
    },
    LoadLikedSongs,
    LoadRecentTracks,
    LoadTopTracks,
    LoadPlaylists,
    LoadPlaylistTracks(String),
    LoadHomeMixes {
        force_refresh: bool,
    },
    SeedRadioFromTrack(Track),
    LoadDevices,
    TransferPlayback {
        device_id: String,
        device_name: String,
    },
    Search(String),
    PrefetchCovers(Vec<String>),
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
    LikedSongsLoaded { tracks: Vec<Track>, total: usize },
    LikedSongsAppended { tracks: Vec<Track>, total: usize },
    RecentTracksLoaded(Vec<Track>),
    TopTracksLoaded(Vec<Track>),
    PlaylistsLoaded(Vec<Playlist>),
    HomeMixesLoaded {
        mixes: Vec<HomeMix>,
        updated_at: i64,
    },
    SeedRadioReady(HomeMix),
    DevicesLoaded(Vec<SpotifyDevice>),
    PlaylistTracksLoaded {
        playlist_id: String,
        tracks: Vec<Track>,
        total: usize,
    },
    PlaylistTracksAppended {
        playlist_id: String,
        tracks: Vec<Track>,
        total: usize,
    },
    SearchResultsLoaded { query: String, tracks: Vec<Track> },
    SimilarTracksReady { seed_name: String, tracks: Vec<Track> },
    TrackLikeUpdated { uri: String, liked: bool },
    CoversCached(Vec<(String, PathBuf)>),
}

pub fn format_ms(ms: u32) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

pub fn format_total_duration(tracks: &[Track]) -> String {
    let total_secs: u64 = tracks.iter().map(|t| t.duration_ms as u64 / 1000).sum();
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    if hours > 0 {
        format!("{hours}h {mins:02}m")
    } else {
        format!("{mins}m")
    }
}
