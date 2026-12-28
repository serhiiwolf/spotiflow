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

    /// Returns `true` if `self` and `other` represent the same track, accounting for
    /// Spotify track relinking where `librespot` may play an equivalent URI with the
    /// same title, primary artist, and duration.
    pub fn matches_playback(&self, other: &Track) -> bool {
        if self.uri == other.uri {
            return true;
        }
        if self.name.is_empty() || !self.name.eq_ignore_ascii_case(&other.name) {
            return false;
        }
        let a1 = self
            .artists
            .split(',')
            .next()
            .map(str::trim)
            .unwrap_or("");
        let a2 = other
            .artists
            .split(',')
            .next()
            .map(str::trim)
            .unwrap_or("");
        if a1.is_empty() || !a1.eq_ignore_ascii_case(a2) {
            return false;
        }
        self.duration_ms == 0
            || other.duration_ms == 0
            || self.duration_ms.abs_diff(other.duration_ms) <= 3_000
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
    #[serde(default)]
    pub genres: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistSummary {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub image_url: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    pub followers: Option<u64>,
}

impl ArtistSummary {
    pub fn to_top_artist(&self) -> TopArtist {
        TopArtist {
            id: self.id.clone(),
            name: self.name.clone(),
            uri: self.uri.clone(),
            image_url: self.image_url.clone(),
            genres: self.genres.clone(),
        }
    }

    pub fn initials(&self) -> String {
        let mut parts = self
            .name
            .split_whitespace()
            .filter_map(|w| w.chars().next());
        match (parts.next(), parts.next()) {
            (Some(a), Some(b)) => format!("{}{}", a.to_uppercase(), b.to_uppercase()),
            (Some(a), None) => {
                let mut chars = self.name.chars();
                let first = a.to_uppercase().to_string();
                let _ = chars.next();
                match chars.next() {
                    Some(b) => format!("{first}{}", b.to_uppercase()),
                    None => first,
                }
            }
            _ => "AR".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistAlbum {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub release_year: String,
    pub album_type: String,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistProfile {
    pub artist: ArtistSummary,
    pub top_tracks: Vec<Track>,
    pub albums: Vec<ArtistAlbum>,
    pub related_artists: Vec<ArtistSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtistAlbumFilter {
    All,
    Albums,
    Singles,
}

/// Macro-genre bucket used for mood segregation, Daily Mix clustering,
/// and compact UI genre badges in track tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GenreCluster {
    Heavy,
    Punk,
    PostPunk,
    Rock,
    Indie,
    Electronic,
    Synthwave,
    Dnb,
    Phonk,
    HipHop,
    RnbSoul,
    Pop,
    Chill,
    Jazz,
    Folk,
    Classical,
    Latin,
    Unknown,
}

impl GenreCluster {
    /// Compact uppercase badge label (max 9 chars so pill + BPM always fit in track rows).
    pub fn label(self) -> &'static str {
        match self {
            GenreCluster::Heavy => "METAL",
            GenreCluster::Punk => "PUNK",
            GenreCluster::PostPunk => "POST-PUNK",
            GenreCluster::Rock => "ROCK",
            GenreCluster::Indie => "INDIE",
            GenreCluster::Electronic => "ELECTRO",
            GenreCluster::Synthwave => "SYNTHWAVE",
            GenreCluster::Dnb => "DNB",
            GenreCluster::Phonk => "PHONK",
            GenreCluster::HipHop => "HIP-HOP",
            GenreCluster::RnbSoul => "R&B",
            GenreCluster::Pop => "POP",
            GenreCluster::Chill => "AMBIENT",
            GenreCluster::Jazz => "JAZZ",
            GenreCluster::Folk => "FOLK",
            GenreCluster::Classical => "CLASSICAL",
            GenreCluster::Latin => "LATIN",
            GenreCluster::Unknown => "",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            GenreCluster::Heavy => "Metal & Heavy",
            GenreCluster::Punk => "Punk & Emo",
            GenreCluster::PostPunk => "Post-Punk & Wave",
            GenreCluster::Rock => "Rock",
            GenreCluster::Indie => "Indie & Alt",
            GenreCluster::Electronic => "Electronic & Club",
            GenreCluster::Synthwave => "Synthwave & Retrowave",
            GenreCluster::Dnb => "Drum & Bass",
            GenreCluster::Phonk => "Phonk & Drift",
            GenreCluster::HipHop => "Hip-Hop & Rap",
            GenreCluster::RnbSoul => "R&B & Soul",
            GenreCluster::Pop => "Pop & Dance",
            GenreCluster::Chill => "Ambient & Lo-Fi",
            GenreCluster::Jazz => "Jazz & Blues",
            GenreCluster::Folk => "Folk & Acoustic",
            GenreCluster::Classical => "Classical & OST",
            GenreCluster::Latin => "Latin & Reggae",
            GenreCluster::Unknown => "Mixed",
        }
    }

    pub fn is_heavy(self) -> bool {
        matches!(self, GenreCluster::Heavy | GenreCluster::Punk)
    }

    /// Maps a list of raw Spotify/iTunes genre tags (e.g. `["nu metal", "alternative metal"]`)
    /// into a single genre bucket.
    pub fn classify(genres: &[String]) -> Self {
        if genres.is_empty() {
            return GenreCluster::Unknown;
        }
        let mut heavy = 0i32;
        let mut punk = 0i32;
        let mut post_punk = 0i32;
        let mut rock = 0i32;
        let mut indie = 0i32;
        let mut electronic = 0i32;
        let mut synthwave = 0i32;
        let mut dnb = 0i32;
        let mut phonk = 0i32;
        let mut hiphop = 0i32;
        let mut rnb = 0i32;
        let mut pop = 0i32;
        let mut chill = 0i32;
        let mut jazz = 0i32;
        let mut folk = 0i32;
        let mut classical = 0i32;
        let mut latin = 0i32;

        for raw in genres {
            let g = raw.to_lowercase();

            // Post-punk / darkwave / coldwave / goth (checked before punk & metal)
            if g.contains("post-punk")
                || g.contains("post punk")
                || g.contains("darkwave")
                || g.contains("coldwave")
                || g.contains("goth")
                || g.contains("new wave")
            {
                post_punk += 4;
            }
            // Metal & Heavy
            if g.contains("metal")
                || g.contains("djent")
                || g.contains("deathcore")
                || g.contains("metalcore")
                || g.contains("sludge")
                || g.contains("doom")
                || g.contains("grind")
                || g.contains("thrash")
                || g.contains("screamo")
                || g.contains("hard rock")
            {
                heavy += 3;
            }
            // Punk / Hardcore / Emo / Grunge
            if (g.contains("punk") && !g.contains("post-punk") && !g.contains("post punk") && !g.contains("cyberpunk"))
                || g.contains("hardcore")
                || g.contains("emo")
                || g.contains("grunge")
            {
                punk += 3;
            }
            // Phonk
            if g.contains("phonk") || g.contains("memphis rap") {
                phonk += 4;
            }
            // Drum & Bass / Jungle / Breakcore / UK Garage
            if g.contains("drum and bass")
                || g.contains("drum & bass")
                || g.contains("dnb")
                || g.contains("d&b")
                || g.contains("jungle")
                || g.contains("breakcore")
                || g.contains("liquid funk")
                || g.contains("neurofunk")
                || g.contains("uk garage")
            {
                dnb += 4;
            }
            // Synthwave / Retrowave / Vaporwave / Darksynth
            if g.contains("synthwave")
                || g.contains("retrowave")
                || g.contains("outrun")
                || g.contains("vaporwave")
                || g.contains("darksynth")
                || g.contains("chillsynth")
                || g.contains("synthpop")
                || g.contains("synth-pop")
                || g.contains("cyberpunk")
            {
                synthwave += 4;
            }
            // Electronic / Techno / House / Club
            if g.contains("electronic")
                || g.contains("techno")
                || g.contains("house")
                || g.contains("edm")
                || g.contains("trance")
                || g.contains("electro")
                || g.contains("idm")
                || g.contains("dubstep")
                || g.contains("rave")
                || g.contains("industrial")
                || g.contains("hyperpop")
                || g.contains("synth")
                || g.contains("cyber")
            {
                electronic += 2;
            }
            // Classical / Soundtrack / Orchestral / Piano
            if g.contains("classical")
                || g.contains("orchestra")
                || g.contains("soundtrack")
                || g.contains("score")
                || g.contains("cinematic")
                || g.contains("neoclassical")
                || g.contains("baroque")
                || g.contains("opera")
                || g.contains("piano")
                || g.contains("anime")
                || g.contains("video game")
            {
                classical += 3;
            }
            // Jazz & Blues
            if g.contains("jazz")
                || g.contains("blues")
                || g.contains("bossa")
                || g.contains("swing")
                || g.contains("bebop")
            {
                jazz += 3;
            }
            // Folk / Acoustic / Country / Singer-Songwriter
            if g.contains("folk")
                || g.contains("acoustic")
                || g.contains("country")
                || g.contains("americana")
                || g.contains("bluegrass")
                || g.contains("singer-songwriter")
                || g.contains("singer/songwriter")
            {
                folk += 3;
            }
            // Ambient / Lo-Fi / Chill / Downtempo
            if g.contains("chill")
                || g.contains("ambient")
                || g.contains("lofi")
                || g.contains("lo-fi")
                || g.contains("downtempo")
                || g.contains("trip hop")
                || g.contains("trip-hop")
                || g.contains("sleep")
                || g.contains("instrumental")
                || g.contains("new age")
                || g.contains("drone")
            {
                chill += 3;
            }
            // Latin / Reggae / Afrobeat
            if g.contains("latin")
                || g.contains("reggaeton")
                || g.contains("reggae")
                || g.contains("salsa")
                || g.contains("bachata")
                || g.contains("dancehall")
                || g.contains("afrobeat")
                || g.contains("samba")
                || g.contains("cumbia")
                || g.contains("urbano")
                || g.contains("flamenco")
                || g.contains("dub")
            {
                latin += 3;
            }
            // R&B / Soul / Funk
            if g.contains("r&b")
                || g.contains("rnb")
                || g.contains("soul")
                || g.contains("funk")
                || g.contains("motown")
            {
                rnb += 3;
            }
            // Hip-Hop / Rap / Trap / Drill
            if g.contains("hip hop")
                || g.contains("hip-hop")
                || g.contains("rap")
                || g.contains("trap")
                || g.contains("drill")
                || g.contains("grime")
                || g.contains("boom bap")
            {
                hiphop += 2;
            }
            // Indie / Alternative / Shoegaze
            if g.contains("indie")
                || g.contains("shoegaze")
                || g.contains("dream pop")
                || g.contains("bedroom")
                || g.contains("psychedelic")
                || g.contains("garage")
                || g.contains("art pop")
                || g.contains("chamber pop")
                || g.contains("alternative")
                || g.contains("surf")
            {
                indie += 2;
            }
            // Rock
            if g.contains("rock") || g.contains("britpop") {
                rock += 1;
            }
            // Pop / Disco / Dance
            if g.contains("pop") || g.contains("disco") || g.contains("dance") {
                pop += 1;
            }
        }

        let candidates = [
            (GenreCluster::Heavy, heavy),
            (GenreCluster::Punk, punk),
            (GenreCluster::PostPunk, post_punk),
            (GenreCluster::Phonk, phonk),
            (GenreCluster::Dnb, dnb),
            (GenreCluster::Synthwave, synthwave),
            (GenreCluster::Classical, classical),
            (GenreCluster::Jazz, jazz),
            (GenreCluster::Folk, folk),
            (GenreCluster::Chill, chill),
            (GenreCluster::Latin, latin),
            (GenreCluster::RnbSoul, rnb),
            (GenreCluster::Electronic, electronic),
            (GenreCluster::Indie, indie),
            (GenreCluster::HipHop, hiphop),
            (GenreCluster::Rock, rock),
            (GenreCluster::Pop, pop),
        ];
        candidates
            .into_iter()
            .max_by_key(|(_, score)| *score)
            .and_then(|(c, s)| if s > 0 { Some(c) } else { None })
            .unwrap_or(GenreCluster::Unknown)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotifyDevice {
    pub id: String,
    pub name: String,
    pub device_type: String,
    pub is_active: bool,
    pub volume_percent: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioOutputDevice {
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HomeMixSource {
    ForYou,
    Mood,
    TopTrack,
    TopArtist,
    RecentTrack,
    LikedSeed,
}

impl HomeMixSource {
    pub fn as_str(self) -> &'static str {
        match self {
            HomeMixSource::ForYou => "for_you",
            HomeMixSource::Mood => "mood",
            HomeMixSource::TopTrack => "top",
            HomeMixSource::TopArtist => "artist",
            HomeMixSource::RecentTrack => "recent",
            HomeMixSource::LikedSeed => "liked",
        }
    }

    pub fn from_str(raw: &str) -> Self {
        match raw {
            "for_you" => HomeMixSource::ForYou,
            "mood" => HomeMixSource::Mood,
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
    ForYou,
    Moods,
    TopSeeds,
    ArtistSeeds,
    RecentSeeds,
    LikedSeeds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoodPreset {
    Focus,
    Energy,
    Chill,
    Night,
    MatchCurrent,
}

impl MoodPreset {
    pub const ALL: [MoodPreset; 5] = [
        MoodPreset::Focus,
        MoodPreset::Energy,
        MoodPreset::Chill,
        MoodPreset::Night,
        MoodPreset::MatchCurrent,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            MoodPreset::Focus => "focus",
            MoodPreset::Energy => "energy",
            MoodPreset::Chill => "chill",
            MoodPreset::Night => "night",
            MoodPreset::MatchCurrent => "match",
        }
    }

    pub fn playlist_id(self) -> String {
        format!("rec:mood:{}", self.slug())
    }

    pub fn label(self) -> &'static str {
        match self {
            MoodPreset::Focus => "Focus Flow",
            MoodPreset::Energy => "High Energy",
            MoodPreset::Chill => "Chill Drift",
            MoodPreset::Night => "Night Drive",
            MoodPreset::MatchCurrent => "Match Current Vibe",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            MoodPreset::Focus => "65–115 BPM · steady energy for deep work",
            MoodPreset::Energy => "118–175 BPM · punchy bass & driving tempo",
            MoodPreset::Chill => "60–105 BPM · laid-back warmth & soft highs",
            MoodPreset::Night => "75–125 BPM · nocturnal groove & low glare",
            MoodPreset::MatchCurrent => "Dynamic BPM & energy match from playing track",
        }
    }

    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_lowercase().as_str() {
            "focus" | "work" | "study" => Some(MoodPreset::Focus),
            "energy" | "hype" | "workout" | "gym" => Some(MoodPreset::Energy),
            "chill" | "relax" | "calm" => Some(MoodPreset::Chill),
            "night" | "late" | "drive" => Some(MoodPreset::Night),
            "match" | "current" | "vibe" | "same" => Some(MoodPreset::MatchCurrent),
            _ => None,
        }
    }
}

/// Pitch-class musical key (0=C .. 11=B) + mode (0=minor, 1=major) from ReccoBeats audio-features.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MusicalKey {
    pub key: u8,
    pub mode: u8,
}

impl MusicalKey {
    pub fn from_reccobeats(key: i64, mode: i64) -> Option<Self> {
        if (0..=11).contains(&key) && (0..=1).contains(&mode) {
            Some(Self {
                key: key as u8,
                mode: mode as u8,
            })
        } else {
            None
        }
    }

    /// Standard Camelot Wheel notation (`1A`–`12B`).
    pub fn camelot(self) -> &'static str {
        const MINOR: [&str; 12] = [
            "5A", "12A", "7A", "2A", "9A", "4A", "11A", "6A", "1A", "8A", "3A", "10A",
        ];
        const MAJOR: [&str; 12] = [
            "8B", "3B", "10B", "5B", "12B", "7B", "2B", "9B", "4B", "11B", "6B", "1B",
        ];
        let idx = (self.key as usize).min(11);
        if self.mode == 1 {
            MAJOR[idx]
        } else {
            MINOR[idx]
        }
    }

    /// Compact classical key notation (`Am`, `C`, `F#m`, `Eb`) — max 3 chars to fit fixed 40px pill.
    pub fn classic(self) -> &'static str {
        const MINOR: [&str; 12] = [
            "Cm", "C#m", "Dm", "Ebm", "Em", "Fm", "F#m", "Gm", "Abm", "Am", "Bbm", "Bm",
        ];
        const MAJOR: [&str; 12] = [
            "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
        ];
        let idx = (self.key as usize).min(11);
        if self.mode == 1 {
            MAJOR[idx]
        } else {
            MINOR[idx]
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackAudioProfile {
    pub track_uri: String,
    pub bpm: f32,
    pub energy: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub sample_count: u32,
    pub updated_at: i64,
    #[serde(default)]
    pub musical_key: Option<MusicalKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayHistoryEntry {
    pub track: Track,
    pub started_at: i64,
    pub listened_ms: u32,
    pub completed: bool,
    pub skipped_early: bool,
    pub source_context: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FeedbackKind {
    Dislike,
    MuteArtist,
}

impl FeedbackKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FeedbackKind::Dislike => "dislike",
            FeedbackKind::MuteArtist => "mute",
        }
    }

    pub fn from_str(raw: &str) -> Self {
        match raw {
            "mute" => FeedbackKind::MuteArtist,
            _ => FeedbackKind::Dislike,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackEntry {
    pub target_uri: String,
    pub target_type: String,
    pub kind: FeedbackKind,
    pub label: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TasteSummary {
    pub total_plays: usize,
    pub completed_plays: usize,
    pub skip_rate_pct: u32,
    pub profiled_tracks: usize,
    pub avg_bpm: u16,
    pub disliked_count: usize,
    pub muted_artists: usize,
    pub top_artists: Vec<(String, f32)>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_ms: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LyricsKind {
    Synced(Vec<LyricLine>),
    Plain(Vec<String>),
    Instrumental,
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackLyrics {
    pub track_uri: String,
    pub track_name: String,
    pub artist_name: String,
    pub kind: LyricsKind,
    pub from_cache: bool,
    pub fetched_at: i64,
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
    Lyrics,
    Waveform,
    Settings,
    Playlist { id: String, name: String },
    Artist { id: String, name: String },
    Album {
        id: String,
        name: String,
        artist_name: String,
        release_year: String,
        cover_url: Option<String>,
    },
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
    Play,
    Pause,
    NextTrack,
    PrevTrack,
    SeekMs(u32),
    SetVolume(f32),
    SetShuffle(bool),
    SetRepeat(RepeatMode),
    SetAutoplay(bool),
    TriggerAutoplay,
    DislikeTrack(Track),
    MuteArtist {
        artist_name: String,
    },
    UndoLastFeedback,
    RemoveFeedback {
        target_uri: String,
    },
    PlayMoodMix(MoodPreset),
    LoadTasteSummary,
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
    LoadAudioOutputs,
    SetAudioOutput(Option<String>),
    Search(String),
    SearchMore {
        query: String,
        offset: usize,
    },
    LoadArtistProfile {
        artist: ArtistSummary,
    },
    PlayArtistRadio {
        artist: TopArtist,
    },
    AddToQueue(Vec<Track>),
    PlayNext(Track),
    RemoveFromQueue(usize),
    MoveQueueItem {
        from_offset: usize,
        to_offset: usize,
    },
    ClearQueue,
    CreatePlaylist {
        name: String,
        is_public: bool,
        initial_track: Option<Track>,
    },
    AddTrackToPlaylist {
        playlist_id: String,
        playlist_name: String,
        track: Track,
    },
    RemoveTrackFromPlaylist {
        playlist_id: String,
        track_uri: String,
        track_name: String,
    },
    DeletePlaylist {
        playlist_id: String,
        playlist_name: String,
    },
    LoadAlbumTracks {
        album_id: String,
        album_name: String,
        cover_url: Option<String>,
    },
    OpenArtistByName(String),
    Logout,
    SaveClientId(String),
    OpenConfigFolder,
    LoadLyrics {
        track: Track,
        force_refresh: bool,
    },
    SetWaveformRecording(bool),
    LoadWaveform {
        track_uri: String,
        duration_ms: u32,
    },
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
    AudioOutputsLoaded {
        devices: Vec<AudioOutputDevice>,
        selected: Option<String>,
        active: Option<String>,
    },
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
    SearchResultsLoaded {
        query: String,
        tracks: Vec<Track>,
        artists: Vec<ArtistSummary>,
    },
    SearchResultsAppended {
        query: String,
        tracks: Vec<Track>,
        has_more: bool,
    },
    ArtistProfileLoaded(ArtistProfile),
    AlbumTracksLoaded {
        album_id: String,
        tracks: Vec<Track>,
    },
    LoggedOut,
    ClientIdSaved,
    SimilarTracksReady { seed_name: String, tracks: Vec<Track> },
    AutoplayChanged(bool),
    AutoplayQueued { seed_name: String, tracks: Vec<Track> },
    FeedbackUpdated {
        disliked_uris: Vec<String>,
        muted_artists: Vec<String>,
        entries: Vec<FeedbackEntry>,
        can_undo: bool,
    },
    TasteSummaryLoaded(TasteSummary),
    CurrentAudioProfileUpdated { bpm: u16, energy: f32 },
    TrackMetadataSynced {
        track_bpms: Vec<(String, u16)>,
        track_keys: Vec<(String, MusicalKey)>,
        artist_genres: Vec<(String, GenreCluster)>,
    },
    TrackLikeUpdated { uri: String, liked: bool },
    PlaylistCreated(Playlist),
    PlaylistTrackRemoved {
        playlist_id: String,
        track_uri: String,
    },
    PlaylistDeleted {
        playlist_id: String,
    },
    LyricsLoaded(TrackLyrics),
    WaveformUpdated {
        track_uri: String,
        bins: [u8; 240],
    },
    CoversCached(Vec<(String, PathBuf)>),
}

pub fn format_ms(ms: u32) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

pub fn format_followers(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_followers_scales_compactly() {
        assert_eq!(format_followers(950), "950");
        assert_eq!(format_followers(12_400), "12.4K");
        assert_eq!(format_followers(3_420_000), "3.4M");
    }

    #[test]
    fn artist_summary_converts_to_top_artist_and_initials() {
        let summary = ArtistSummary {
            id: "63MQldklfxkjYDoUE4Tppz".to_string(),
            uri: "spotify:artist:63MQldklfxkjYDoUE4Tppz".to_string(),
            name: "The Midnight".to_string(),
            image_url: Some("https://i.scdn.co/image/abc".to_string()),
            genres: vec!["synthwave".to_string()],
            followers: Some(1_100_000),
        };
        assert_eq!(summary.initials(), "TM");
        let top = summary.to_top_artist();
        assert_eq!(top.id, summary.id);
        assert_eq!(top.uri, summary.uri);
        assert_eq!(top.name, summary.name);
        assert_eq!(top.image_url, summary.image_url);
        assert_eq!(top.genres, summary.genres);
    }

    #[test]
    fn expanded_genre_clusters_classify_and_fit_badge_budget() {
        let cases = [
            ("nu metal", GenreCluster::Heavy),
            ("pop punk", GenreCluster::Punk),
            ("post-punk", GenreCluster::PostPunk),
            ("classic rock", GenreCluster::Rock),
            ("shoegaze", GenreCluster::Indie),
            ("melodic techno", GenreCluster::Electronic),
            ("synthwave", GenreCluster::Synthwave),
            ("drum and bass", GenreCluster::Dnb),
            ("drift phonk", GenreCluster::Phonk),
            ("boom bap", GenreCluster::HipHop),
            ("neo soul", GenreCluster::RnbSoul),
            ("dance pop", GenreCluster::Pop),
            ("lo-fi beats", GenreCluster::Chill),
            ("smooth jazz", GenreCluster::Jazz),
            ("indie folk", GenreCluster::Folk),
            ("orchestral soundtrack", GenreCluster::Classical),
            ("reggaeton", GenreCluster::Latin),
        ];

        for (raw, expected) in cases {
            let classified = GenreCluster::classify(&[raw.to_string()]);
            assert_eq!(classified, expected, "raw tag: {raw}");
            assert!(
                classified.label().len() <= 9,
                "badge '{}' exceeds 9-char row budget",
                classified.label()
            );
            assert!(!classified.display_name().is_empty());
        }
        assert_eq!(GenreCluster::classify(&[]), GenreCluster::Unknown);
    }

    #[test]
    fn musical_key_maps_all_24_camelot_and_classic_labels_within_3_chars() {
        assert_eq!(MusicalKey::from_reccobeats(-1, 0), None);
        assert_eq!(MusicalKey::from_reccobeats(12, 1), None);
        assert_eq!(MusicalKey::from_reccobeats(0, 2), None);

        let a_minor = MusicalKey::from_reccobeats(9, 0).unwrap();
        assert_eq!(a_minor.camelot(), "8A");
        assert_eq!(a_minor.classic(), "Am");

        let c_major = MusicalKey::from_reccobeats(0, 1).unwrap();
        assert_eq!(c_major.camelot(), "8B");
        assert_eq!(c_major.classic(), "C");

        let f_sharp_minor = MusicalKey::from_reccobeats(6, 0).unwrap();
        assert_eq!(f_sharp_minor.camelot(), "11A");
        assert_eq!(f_sharp_minor.classic(), "F#m");

        let mut seen_camelot = std::collections::HashSet::new();
        for mode in 0..=1 {
            for key in 0..=11 {
                let mk = MusicalKey::from_reccobeats(key, mode).unwrap();
                assert!(seen_camelot.insert(mk.camelot()));
                assert!(mk.camelot().len() <= 3);
                assert!(mk.classic().len() <= 3);
            }
        }
        assert_eq!(seen_camelot.len(), 24);
    }
}
