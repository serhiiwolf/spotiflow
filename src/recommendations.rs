use crate::models::{
    FeedbackEntry, FeedbackKind, GenreCluster, HomeMix, HomeMixSource, MoodPreset,
    PlayHistoryEntry, TasteSummary, Track, TrackAudioProfile,
};
use std::collections::{HashMap, HashSet};

const HALF_LIFE_SECS: f64 = 14.0 * 86_400.0;
const AUTOPLAY_COOLDOWN_SECS: i64 = 24 * 3600;
const AUTOPLAY_FALLBACK_COOLDOWN_SECS: i64 = 6 * 3600;
const RECENT_SESSION_ARTIST_WINDOW_SECS: i64 = 3 * 3600;

#[derive(Debug, Clone, Default)]
pub struct RecEngineData {
    pub history: Vec<PlayHistoryEntry>,
    pub feedback: Vec<FeedbackEntry>,
    pub audio_profiles: HashMap<String, TrackAudioProfile>,
    pub artist_genres: HashMap<String, Vec<String>>,
    pub liked_tracks: Vec<Track>,
    pub top_tracks: Vec<Track>,
    pub recent_tracks: Vec<Track>,
    pub candidates: Vec<(Track, String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct TasteProfile {
    pub artist_affinity: HashMap<String, f32>,
    pub artist_display_names: HashMap<String, String>,
    pub artist_avg_audio: HashMap<String, (f32, f32, f32, f32, f32)>,
    pub artist_clusters: HashMap<String, GenreCluster>,
    pub cluster_affinity: HashMap<GenreCluster, f32>,
    pub top_clusters: Vec<GenreCluster>,
    pub candidate_seed_affinity: HashMap<String, f32>,
    pub candidate_source: HashMap<String, String>,
    pub track_last_played: HashMap<String, i64>,
    pub track_play_counts: HashMap<String, u32>,
    pub track_skip_counts: HashMap<String, u32>,
    pub liked_uris: HashSet<String>,
    pub disliked_uris: HashSet<String>,
    pub muted_artists: HashSet<String>,
}

pub fn primary_artist_key(artists: &str) -> String {
    artists
        .split(',')
        .next()
        .unwrap_or(artists)
        .trim()
        .to_lowercase()
}

pub fn primary_artist_display(artists: &str) -> String {
    artists
        .split(',')
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown")
        .to_string()
}

pub fn classify_play(listened_ms: u32, duration_ms: u32, user_skipped: bool) -> (bool, bool) {
    let completed = if duration_ms > 0 {
        listened_ms as f32 >= duration_ms as f32 * 0.70 || listened_ms >= 90_000
    } else {
        listened_ms >= 60_000
    };
    let skipped_early = user_skipped
        && listened_ms < 20_000
        && (duration_ms == 0 || (listened_ms as f32) < (duration_ms as f32 * 0.30));
    (completed, skipped_early)
}

impl RecEngineData {
    pub fn build_taste_profile(&self, now_secs: i64) -> TasteProfile {
        let mut profile = TasteProfile::default();

        for fb in &self.feedback {
            match fb.kind {
                FeedbackKind::Dislike => {
                    profile.disliked_uris.insert(fb.target_uri.clone());
                }
                FeedbackKind::MuteArtist => {
                    profile.muted_artists.insert(fb.target_uri.to_lowercase());
                    profile.muted_artists.insert(fb.label.trim().to_lowercase());
                }
            }
        }

        // Seed artist affinity from Liked, Top, and Recent tracks
        for (idx, t) in self.top_tracks.iter().enumerate() {
            let key = primary_artist_key(&t.artists);
            if !key.is_empty() {
                let rank_weight = 2.8 - (idx.min(40) as f32 * 0.04);
                *profile.artist_affinity.entry(key.clone()).or_insert(0.0) += rank_weight;
                profile
                    .artist_display_names
                    .entry(key)
                    .or_insert_with(|| primary_artist_display(&t.artists));
            }
        }

        for t in &self.liked_tracks {
            profile.liked_uris.insert(t.uri.clone());
            let key = primary_artist_key(&t.artists);
            if !key.is_empty() {
                *profile.artist_affinity.entry(key.clone()).or_insert(0.0) += 1.6;
                profile
                    .artist_display_names
                    .entry(key)
                    .or_insert_with(|| primary_artist_display(&t.artists));
            }
        }

        for t in &self.recent_tracks {
            let key = primary_artist_key(&t.artists);
            if !key.is_empty() {
                *profile.artist_affinity.entry(key.clone()).or_insert(0.0) += 0.8;
                profile
                    .artist_display_names
                    .entry(key)
                    .or_insert_with(|| primary_artist_display(&t.artists));
            }
        }

        // Fold play_history with exponential time decay (half-life = 14 days)
        for entry in &self.history {
            let age = (now_secs - entry.started_at).max(0) as f64;
            let decay = 0.5_f64.powf(age / HALF_LIFE_SECS) as f32;

            profile
                .track_last_played
                .entry(entry.track.uri.clone())
                .and_modify(|prev| {
                    if entry.started_at > *prev {
                        *prev = entry.started_at;
                    }
                })
                .or_insert(entry.started_at);

            *profile
                .track_play_counts
                .entry(entry.track.uri.clone())
                .or_insert(0) += 1;
            if entry.skipped_early {
                *profile
                    .track_skip_counts
                    .entry(entry.track.uri.clone())
                    .or_insert(0) += 1;
            }

            let key = primary_artist_key(&entry.track.artists);
            if !key.is_empty() {
                let delta = if entry.skipped_early {
                    -1.45 * decay
                } else if entry.completed {
                    1.90 * decay
                } else {
                    0.55 * decay
                };
                *profile.artist_affinity.entry(key.clone()).or_insert(0.0) += delta;
                profile
                    .artist_display_names
                    .entry(key)
                    .or_insert_with(|| primary_artist_display(&entry.track.artists));
            }
        }

        // Compute per-artist average audio profiles for cold-start tracks (deduped by track URI)
        let mut sums: HashMap<String, (f32, f32, f32, f32, f32, u32)> = HashMap::new();
        let mut seen_audio_uris: HashSet<&str> = HashSet::new();
        for t in self
            .liked_tracks
            .iter()
            .chain(self.top_tracks.iter())
            .chain(self.recent_tracks.iter())
            .chain(self.history.iter().map(|h| &h.track))
        {
            if !seen_audio_uris.insert(t.uri.as_str()) {
                continue;
            }
            if let Some(ap) = self.audio_profiles.get(&t.uri) {
                if ap.bpm <= 0.0 || !ap.bpm.is_finite() {
                    continue;
                }
                let key = primary_artist_key(&t.artists);
                if !key.is_empty() {
                    let e = sums.entry(key).or_insert((0.0, 0.0, 0.0, 0.0, 0.0, 0));
                    e.0 += ap.bpm;
                    e.1 += ap.energy;
                    e.2 += ap.bass;
                    e.3 += ap.mid;
                    e.4 += ap.treble;
                    e.5 += 1;
                }
            }
        }
        for (k, (b, e, ba, m, tr, n)) in sums {
            if n > 0 {
                let inv = 1.0 / n as f32;
                profile
                    .artist_avg_audio
                    .insert(k, (b * inv, e * inv, ba * inv, m * inv, tr * inv));
            }
        }

        // 1. Direct artist -> macro-genre classification from cached Spotify artist genres
        for (artist_key, raw_genres) in &self.artist_genres {
            let cluster = GenreCluster::classify(raw_genres);
            if cluster != GenreCluster::Unknown {
                profile
                    .artist_clusters
                    .insert(artist_key.trim().to_lowercase(), cluster);
            }
        }

        // 2. Propagate genres across radio stations (`candidates` sharing the same `seed_uri`)
        //    so underground / local artists without Spotify genre tags inherit their neighborhood's genre.
        let mut uri_to_artist: HashMap<String, String> = HashMap::new();
        for t in self
            .top_tracks
            .iter()
            .chain(self.liked_tracks.iter())
            .chain(self.recent_tracks.iter())
            .chain(self.history.iter().map(|h| &h.track))
        {
            let key = primary_artist_key(&t.artists);
            if !key.is_empty() {
                uri_to_artist.entry(t.uri.clone()).or_insert(key);
            }
        }

        let mut seed_votes: HashMap<String, HashMap<GenreCluster, u32>> = HashMap::new();
        for (track, seed_uri, _) in &self.candidates {
            if seed_uri.is_empty() {
                continue;
            }
            if let Some(seed_artist) = uri_to_artist.get(seed_uri) {
                if let Some(&c) = profile.artist_clusters.get(seed_artist) {
                    if c != GenreCluster::Unknown {
                        *seed_votes
                            .entry(seed_uri.clone())
                            .or_default()
                            .entry(c)
                            .or_insert(0) += 3;
                    }
                }
            }
            let cand_artist = primary_artist_key(&track.artists);
            if let Some(&c) = profile.artist_clusters.get(&cand_artist) {
                if c != GenreCluster::Unknown {
                    *seed_votes
                        .entry(seed_uri.clone())
                        .or_default()
                        .entry(c)
                        .or_insert(0) += 1;
                }
            }
        }

        let seed_dominant: HashMap<String, GenreCluster> = seed_votes
            .into_iter()
            .filter_map(|(seed, votes)| {
                votes
                    .into_iter()
                    .max_by_key(|(_, cnt)| *cnt)
                    .map(|(c, _)| (seed, c))
            })
            .collect();

        for (track, seed_uri, _) in &self.candidates {
            let cand_artist = primary_artist_key(&track.artists);
            if !cand_artist.is_empty() && !profile.artist_clusters.contains_key(&cand_artist) {
                if let Some(&c) = seed_dominant.get(seed_uri) {
                    profile.artist_clusters.insert(cand_artist, c);
                }
            }
        }

        // 3. Rank user's dominant genre clusters by total positive artist affinity
        let mut cluster_weights: HashMap<GenreCluster, f32> = HashMap::new();
        for (artist_key, &aff) in &profile.artist_affinity {
            if aff <= 0.0 || profile.muted_artists.contains(artist_key) {
                continue;
            }
            if let Some(&c) = profile.artist_clusters.get(artist_key) {
                if c != GenreCluster::Unknown {
                    *cluster_weights.entry(c).or_insert(0.0) += aff;
                }
            }
        }
        let mut ranked_clusters: Vec<(GenreCluster, f32)> = cluster_weights.into_iter().collect();
        ranked_clusters.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let max_cluster_weight = ranked_clusters
            .first()
            .map(|(_, w)| *w)
            .filter(|w| *w > 0.0)
            .unwrap_or(1.0);
        for &(c, w) in &ranked_clusters {
            profile
                .cluster_affinity
                .insert(c, (w / max_cluster_weight).clamp(0.0, 1.0));
        }
        profile.top_clusters = ranked_clusters.into_iter().map(|(c, _)| c).collect();

        // 4. Attach seed-relevance and discovery source metadata to candidates so brand-new
        //    artists inherit taste relevance from the favorite track/artist/cluster that seeded them.
        for (track, seed_uri, source_kind) in &self.candidates {
            profile
                .candidate_source
                .entry(track.uri.clone())
                .or_insert_with(|| source_kind.clone());

            let seed_rel = if let Some(seed_artist) = uri_to_artist.get(seed_uri) {
                let aff = profile.artist_affinity.get(seed_artist).copied().unwrap_or(0.0);
                (aff / 6.0).clamp(0.0, 1.2)
            } else if let Some(&c) = seed_dominant.get(seed_uri) {
                profile.cluster_affinity.get(&c).copied().unwrap_or(0.4) * 0.9
            } else if source_kind == "related_artist" || source_kind == "autoplay_context" {
                0.75
            } else {
                0.35
            };
            profile
                .candidate_seed_affinity
                .entry(track.uri.clone())
                .and_modify(|prev| {
                    if seed_rel > *prev {
                        *prev = seed_rel;
                    }
                })
                .or_insert(seed_rel);
        }

        profile
    }

    pub fn resolved_artist_clusters(&self, now_secs: i64) -> Vec<(String, GenreCluster)> {
        let profile = self.build_taste_profile(now_secs);
        profile
            .artist_clusters
            .into_iter()
            .filter(|(_, c)| *c != GenreCluster::Unknown)
            .collect()
    }

    pub fn resolve_genre_cluster(&self, track: &Track, profile: &TasteProfile) -> GenreCluster {
        let key = primary_artist_key(&track.artists);
        if let Some(&c) = profile.artist_clusters.get(&key) {
            if c != GenreCluster::Unknown {
                return c;
            }
        }
        for part in track.artists.split(',') {
            let p = part.trim().to_lowercase();
            if let Some(&c) = profile.artist_clusters.get(&p) {
                if c != GenreCluster::Unknown {
                    return c;
                }
            }
        }
        // Lightweight fallback from track/album keywords when artist has no tags yet
        let text = format!("{} {}", track.name, track.album).to_lowercase();
        if text.contains("post-punk") || text.contains("darkwave") || text.contains("coldwave") {
            GenreCluster::PostPunk
        } else if text.contains("metal") {
            GenreCluster::Heavy
        } else if text.contains("punk") || text.contains("hardcore") || text.contains("grunge") {
            GenreCluster::Punk
        } else if text.contains("phonk") {
            GenreCluster::Phonk
        } else if text.contains("dnb") || text.contains("drum and bass") || text.contains("breakcore") {
            GenreCluster::Dnb
        } else if text.contains("synthwave") || text.contains("retrowave") || text.contains("vaporwave") {
            GenreCluster::Synthwave
        } else if text.contains("soundtrack") || text.contains("orchestra") || text.contains("piano") {
            GenreCluster::Classical
        } else if text.contains("jazz") || text.contains("blues") {
            GenreCluster::Jazz
        } else if text.contains("folk") || text.contains("acoustic") {
            GenreCluster::Folk
        } else if text.contains("ambient")
            || text.contains("lofi")
            || text.contains("lo-fi")
            || text.contains("chill")
        {
            GenreCluster::Chill
        } else if text.contains("techno")
            || text.contains("house")
            || text.contains("cyberpunk")
            || text.contains("remix")
        {
            GenreCluster::Electronic
        } else {
            GenreCluster::Unknown
        }
    }

    pub fn is_blocked(&self, track: &Track, profile: &TasteProfile) -> bool {
        if profile.disliked_uris.contains(&track.uri) {
            return true;
        }
        let artist_key = primary_artist_key(&track.artists);
        if !artist_key.is_empty() && profile.muted_artists.contains(&artist_key) {
            return true;
        }
        for part in track.artists.split(',') {
            let p = part.trim().to_lowercase();
            if !p.is_empty() && profile.muted_artists.contains(&p) {
                return true;
            }
        }
        false
    }

    pub fn summarize(&self, now_secs: i64) -> TasteSummary {
        let profile = self.build_taste_profile(now_secs);
        let total_plays = self.history.len();
        let completed_plays = self.history.iter().filter(|h| h.completed).count();
        let early_skips = self.history.iter().filter(|h| h.skipped_early).count();
        let skip_rate_pct = if total_plays > 0 {
            ((early_skips as f32 / total_plays as f32) * 100.0).round() as u32
        } else {
            0
        };

        let mut bpm_sum = 0.0_f32;
        let mut bpm_cnt = 0_u32;
        for ap in self.audio_profiles.values() {
            if ap.bpm >= 55.0 {
                bpm_sum += ap.bpm;
                bpm_cnt += 1;
            }
        }
        let avg_bpm = if bpm_cnt > 0 {
            (bpm_sum / bpm_cnt as f32).round() as u16
        } else {
            0
        };

        let mut artists: Vec<(String, f32)> = profile
            .artist_affinity
            .iter()
            .filter(|(k, v)| **v > 0.0 && !profile.muted_artists.contains(*k))
            .map(|(k, v)| {
                let display = profile
                    .artist_display_names
                    .get(k)
                    .cloned()
                    .unwrap_or_else(|| k.clone());
                (display, *v)
            })
            .collect();
        artists.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        artists.truncate(5);

        TasteSummary {
            total_plays,
            completed_plays,
            skip_rate_pct,
            profiled_tracks: self.audio_profiles.len(),
            avg_bpm,
            disliked_count: profile.disliked_uris.len(),
            muted_artists: profile.muted_artists.len(),
            top_artists: artists,
        }
    }

    /// Resolves `(bpm, energy, bass, mid, treble)` using measured PCM profile,
    /// falling back to artist average or deterministic lightweight metadata heuristics.
    pub fn resolve_audio_features(
        &self,
        track: &Track,
        profile: &TasteProfile,
    ) -> (f32, f32, f32, f32, f32) {
        if let Some(ap) = self.audio_profiles.get(&track.uri) {
            let bpm = if ap.bpm >= 55.0 { ap.bpm } else { 112.0 };
            return (bpm, ap.energy, ap.bass, ap.mid, ap.treble);
        }
        let key = primary_artist_key(&track.artists);
        if let Some(avg) = profile.artist_avg_audio.get(&key) {
            let bpm = if avg.0 >= 55.0 { avg.0 } else { 112.0 };
            return (bpm, avg.1, avg.2, avg.3, avg.4);
        }
        // Deterministic cold-start prior from genre cluster or title/album/duration hints
        let cluster = self.resolve_genre_cluster(track, profile);
        let (mut bpm, mut energy, mut bass, mut mid, mut treble) = match cluster {
            GenreCluster::Heavy => (138.0, 0.86, 0.78, 0.68, 0.72),
            GenreCluster::Punk => (152.0, 0.84, 0.70, 0.72, 0.70),
            GenreCluster::PostPunk => (124.0, 0.56, 0.58, 0.56, 0.52),
            GenreCluster::Rock => (120.0, 0.68, 0.60, 0.62, 0.58),
            GenreCluster::Indie => (104.0, 0.46, 0.44, 0.52, 0.44),
            GenreCluster::Electronic => (126.0, 0.74, 0.78, 0.52, 0.64),
            GenreCluster::Synthwave => (116.0, 0.62, 0.66, 0.54, 0.62),
            GenreCluster::Dnb => (172.0, 0.85, 0.84, 0.54, 0.72),
            GenreCluster::Phonk => (130.0, 0.78, 0.88, 0.50, 0.58),
            GenreCluster::HipHop => (96.0, 0.62, 0.82, 0.50, 0.46),
            GenreCluster::RnbSoul => (90.0, 0.44, 0.60, 0.56, 0.40),
            GenreCluster::Pop => (118.0, 0.64, 0.56, 0.56, 0.58),
            GenreCluster::Chill => (82.0, 0.26, 0.32, 0.44, 0.28),
            GenreCluster::Jazz => (96.0, 0.36, 0.42, 0.58, 0.42),
            GenreCluster::Folk => (94.0, 0.34, 0.34, 0.56, 0.38),
            GenreCluster::Classical => (86.0, 0.30, 0.30, 0.58, 0.46),
            GenreCluster::Latin => (104.0, 0.68, 0.74, 0.58, 0.52),
            GenreCluster::Unknown => (112.0, 0.52, 0.48, 0.50, 0.45),
        };
        let text = format!("{} {}", track.name, track.album).to_lowercase();
        if text.contains("acoustic")
            || text.contains("piano")
            || text.contains("ambient")
            || text.contains("lofi")
            || text.contains("lo-fi")
            || text.contains("chill")
            || text.contains("sleep")
            || text.contains("slowed")
            || text.contains("reverb")
        {
            bpm = 84.0;
            energy = 0.28;
            bass = 0.30;
            mid = 0.45;
            treble = 0.32;
        } else if text.contains("remix")
            || text.contains("club")
            || text.contains("phonk")
            || text.contains("techno")
            || text.contains("metal")
            || text.contains("rage")
            || text.contains("gym")
            || text.contains("hard")
        {
            bpm = 138.0;
            energy = 0.84;
            bass = 0.82;
            mid = 0.62;
            treble = 0.68;
        } else if text.contains("night")
            || text.contains("midnight")
            || text.contains("synth")
            || text.contains("wave")
            || text.contains("dark")
            || text.contains("drive")
        {
            bpm = 104.0;
            energy = 0.46;
            bass = 0.58;
            mid = 0.48;
            treble = 0.34;
        } else if cluster == GenreCluster::Unknown && track.duration_ms > 280_000 {
            bpm = 96.0;
            energy = 0.38;
        }
        (bpm, energy, bass, mid, treble)
    }

    pub fn mood_fit(
        features: (f32, f32, f32, f32, f32),
        mood: MoodPreset,
        current_vibe: Option<(f32, f32, f32, f32, f32)>,
    ) -> f32 {
        let (bpm, energy, bass, _mid, treble) = features;
        let (t_bpm, t_energy, t_bass, t_treble) = match mood {
            MoodPreset::Focus => (92.0, 0.36, 0.36, 0.38),
            MoodPreset::Energy => (136.0, 0.82, 0.78, 0.66),
            MoodPreset::Chill => (82.0, 0.26, 0.34, 0.28),
            MoodPreset::Night => (102.0, 0.44, 0.58, 0.32),
            MoodPreset::MatchCurrent => {
                if let Some((cb, ce, cba, _, ctr)) = current_vibe {
                    (if cb >= 55.0 { cb } else { 112.0 }, ce, cba, ctr)
                } else {
                    (112.0, 0.52, 0.50, 0.45)
                }
            }
        };

        let d_bpm = ((bpm - t_bpm) / 42.0).powi(2);
        let d_energy = ((energy - t_energy) / 0.34).powi(2);
        let d_bass = ((bass - t_bass) / 0.40).powi(2);
        let d_treble = ((treble - t_treble) / 0.42).powi(2);
        let dist_sq = d_bpm * 0.35 + d_energy * 0.40 + d_bass * 0.15 + d_treble * 0.10;
        let fit = (-dist_sq).exp();
        if fit.is_finite() {
            fit.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    fn unified_pool(&self) -> Vec<Track> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for t in self
            .candidates
            .iter()
            .map(|(t, _, _)| t)
            .chain(self.top_tracks.iter())
            .chain(self.liked_tracks.iter())
            .chain(self.recent_tracks.iter())
            .chain(self.history.iter().map(|h| &h.track))
        {
            if t.uri.starts_with("spotify:track:") && seen.insert(t.uri.clone()) {
                out.push(t.clone());
            }
        }
        out
    }

    /// Generates the virtual `For You` and `Mood` cards displayed on Home v2.
    pub fn build_virtual_mixes(
        &self,
        now_secs: i64,
        current_track: Option<&Track>,
        current_vibe: Option<(u16, f32)>,
    ) -> Vec<HomeMix> {
        let profile = self.build_taste_profile(now_secs);
        let mut top_artists: Vec<(String, f32)> = profile
            .artist_affinity
            .iter()
            .filter(|(k, v)| **v > 0.0 && !profile.muted_artists.contains(*k))
            .map(|(k, v)| {
                (
                    profile
                        .artist_display_names
                        .get(k)
                        .cloned()
                        .unwrap_or_else(|| k.clone()),
                    *v,
                )
            })
            .collect();
        top_artists.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let c1 = profile.top_clusters.first().copied();
        let c2 = profile.top_clusters.get(1).copied();

        let artists_for_cluster = |target: Option<GenreCluster>, parity: usize| -> String {
            if let Some(cluster) = target {
                let list: Vec<&str> = top_artists
                    .iter()
                    .filter(|(name, _)| {
                        profile.artist_clusters.get(&name.to_lowercase()).copied() == Some(cluster)
                    })
                    .take(3)
                    .map(|(n, _)| n.as_str())
                    .collect();
                if !list.is_empty() {
                    return list.join(", ");
                }
            }
            top_artists
                .iter()
                .skip(parity)
                .step_by(2)
                .take(3)
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };

        let daily1_artists = artists_for_cluster(c1, 0);
        let daily2_artists = artists_for_cluster(c2, 1);
        let daily1_badge = c1
            .map(|c| format!("✦ {}", c.display_name()))
            .unwrap_or_else(|| "✦ For You".to_string());
        let daily2_badge = c2
            .map(|c| format!("✦ {}", c.display_name()))
            .unwrap_or_else(|| "✦ For You".to_string());

        let cover_for = |idx: usize| -> Option<String> {
            self.top_tracks
                .get(idx)
                .and_then(|t| t.cover_url.clone())
                .or_else(|| self.liked_tracks.get(idx).and_then(|t| t.cover_url.clone()))
                .or_else(|| {
                    self.candidates
                        .get(idx)
                        .and_then(|(t, _, _)| t.cover_url.clone())
                })
        };

        let unplayed_discoveries = self
            .candidates
            .iter()
            .filter(|(t, _, _)| {
                !profile.liked_uris.contains(&t.uri)
                    && profile.track_play_counts.get(&t.uri).copied().unwrap_or(0) == 0
                    && !self.is_blocked(t, &profile)
            })
            .count();

        let mut mixes = vec![
            HomeMix {
                playlist_id: "rec:daily-1".to_string(),
                playlist_uri: "rec:daily-1".to_string(),
                title: "Daily Mix 01".to_string(),
                subtitle: if daily1_artists.is_empty() {
                    "Personalized blend from your taste graph & radio".to_string()
                } else {
                    format!("{daily1_artists} and fresh discoveries")
                },
                seed_badge: daily1_badge,
                tag_label: "DAILY MIX · 01".to_string(),
                monogram: "DM · 01".to_string(),
                track_count: 25,
                cover_url: cover_for(0),
                source: HomeMixSource::ForYou,
            },
            HomeMix {
                playlist_id: "rec:daily-2".to_string(),
                playlist_uri: "rec:daily-2".to_string(),
                title: "Daily Mix 02".to_string(),
                subtitle: if daily2_artists.is_empty() {
                    "Second personal cluster with fresh rotation".to_string()
                } else {
                    format!("{daily2_artists} and related artists")
                },
                seed_badge: daily2_badge,
                tag_label: "DAILY MIX · 02".to_string(),
                monogram: "DM · 02".to_string(),
                track_count: 25,
                cover_url: cover_for(1),
                source: HomeMixSource::ForYou,
            },
            HomeMix {
                playlist_id: "rec:discover".to_string(),
                playlist_uri: "rec:discover".to_string(),
                title: "Discover Weekly".to_string(),
                subtitle: format!(
                    "Unplayed picks from {} fresh discoveries · zero repeats",
                    if unplayed_discoveries > 0 {
                        unplayed_discoveries
                    } else {
                        self.candidates.len()
                    }
                ),
                seed_badge: "◈ Local AI".to_string(),
                tag_label: "DISCOVER · NEW".to_string(),
                monogram: "DW · 26".to_string(),
                track_count: 25,
                cover_url: self
                    .candidates
                    .first()
                    .and_then(|(t, _, _)| t.cover_url.clone())
                    .or_else(|| cover_for(2)),
                source: HomeMixSource::ForYou,
            },
            HomeMix {
                playlist_id: "rec:fresh".to_string(),
                playlist_uri: "rec:fresh".to_string(),
                title: "Fresh Picks".to_string(),
                subtitle: "Underplayed gems & radio discoveries from favorite artists".to_string(),
                seed_badge: "⚡ Fresh".to_string(),
                tag_label: "RELEASE · RADAR".to_string(),
                monogram: "FR · 25".to_string(),
                track_count: 25,
                cover_url: cover_for(3),
                source: HomeMixSource::ForYou,
            },
        ];

        // Mood & Tempo shelf cards
        for mood in MoodPreset::ALL {
            let (subtitle, seed_badge, tag_label, monogram, cover) = match mood {
                MoodPreset::Focus => (
                    mood.subtitle().to_string(),
                    "◐ 65–115 BPM".to_string(),
                    "MOOD · FOCUS".to_string(),
                    "FOC".to_string(),
                    cover_for(4),
                ),
                MoodPreset::Energy => (
                    mood.subtitle().to_string(),
                    "⚡ 118–175 BPM".to_string(),
                    "MOOD · ENERGY".to_string(),
                    "NRG".to_string(),
                    cover_for(5),
                ),
                MoodPreset::Chill => (
                    mood.subtitle().to_string(),
                    "☾ 60–105 BPM".to_string(),
                    "MOOD · CHILL".to_string(),
                    "CHL".to_string(),
                    cover_for(6),
                ),
                MoodPreset::Night => (
                    mood.subtitle().to_string(),
                    "★ 75–125 BPM".to_string(),
                    "MOOD · NIGHT".to_string(),
                    "NGT".to_string(),
                    cover_for(7),
                ),
                MoodPreset::MatchCurrent => {
                    let badge = match current_vibe {
                        Some((bpm, e)) if bpm > 0 => {
                            let lvl = if e > 0.65 {
                                "HIGH"
                            } else if e < 0.35 {
                                "LOW"
                            } else {
                                "MID"
                            };
                            format!("◉ {bpm} BPM · {lvl}")
                        }
                        _ => "◉ Live BPM".to_string(),
                    };
                    let sub = current_track
                        .map(|t| format!("Matching vibe of {} — {}", t.name, t.artists))
                        .unwrap_or_else(|| mood.subtitle().to_string());
                    (
                        sub,
                        badge,
                        "MOOD · MATCH".to_string(),
                        "VIBE".to_string(),
                        current_track
                            .and_then(|t| t.cover_url.clone())
                            .or_else(|| cover_for(0)),
                    )
                }
            };

            mixes.push(HomeMix {
                playlist_id: mood.playlist_id(),
                playlist_uri: mood.playlist_id(),
                title: mood.label().to_string(),
                subtitle,
                seed_badge,
                tag_label,
                monogram,
                track_count: 25,
                cover_url: cover,
                source: HomeMixSource::Mood,
            });
        }

        mixes
    }

    /// Generates an ordered, diversity-guarded tracklist for any `rec:*` virtual playlist.
    #[cfg(test)]
    pub fn generate_virtual_playlist(
        &self,
        playlist_id: &str,
        now_secs: i64,
        current_track: Option<&Track>,
        current_vibe: Option<(u16, f32)>,
        count: usize,
    ) -> Vec<Track> {
        self.generate_virtual_playlist_with_salt(
            playlist_id,
            now_secs,
            current_track,
            current_vibe,
            count,
            0,
        )
    }

    /// Generates a virtual playlist using an explicit `rotation_salt` (incremented on manual
    /// Home refresh) so refreshing produces a genuinely fresh rotation with guaranteed discovery
    /// quotas instead of recycling the same top-affinity familiar tracks.
    pub fn generate_virtual_playlist_with_salt(
        &self,
        playlist_id: &str,
        now_secs: i64,
        current_track: Option<&Track>,
        current_vibe: Option<(u16, f32)>,
        count: usize,
        rotation_salt: u64,
    ) -> Vec<Track> {
        let profile = self.build_taste_profile(now_secs);
        let pool = self.unified_pool();
        if pool.is_empty() || count == 0 {
            return Vec::new();
        }

        let live_vibe_tuple = current_track.map(|t| {
            let mut feat = self.resolve_audio_features(t, &profile);
            if let Some((bpm, energy)) = current_vibe {
                if bpm >= 55 {
                    feat.0 = bpm as f32;
                }
                if energy > 0.01 {
                    feat.1 = energy;
                }
            }
            feat
        });

        let current_cluster = current_track.map(|t| self.resolve_genre_cluster(t, &profile));
        let daily1_cluster = profile.top_clusters.first().copied();
        let daily2_cluster = profile.top_clusters.get(1).copied();

        let day_bucket = (now_secs / 86_400) as u64;
        let salt = day_bucket ^ rotation_salt.wrapping_mul(0x517cc1b727220a95);

        let mut discovery_scored: Vec<(Track, f32)> = Vec::new();
        let mut familiar_scored: Vec<(Track, f32)> = Vec::new();

        for track in pool {
            if self.is_blocked(&track, &profile) {
                continue;
            }
            let artist_key = primary_artist_key(&track.artists);
            let cluster = self.resolve_genre_cluster(&track, &profile);
            let artist_aff = profile.artist_affinity.get(&artist_key).copied().unwrap_or(0.0);
            let norm_aff = (artist_aff / 6.0).clamp(-1.0, 2.0);
            let cluster_fit = profile.cluster_affinity.get(&cluster).copied().unwrap_or(0.0);
            let seed_rel = profile
                .candidate_seed_affinity
                .get(&track.uri)
                .copied()
                .unwrap_or(0.0);
            let source_bonus = match profile.candidate_source.get(&track.uri).map(String::as_str) {
                Some("related_artist") => 0.60,
                Some("autoplay_context") => 0.50,
                Some("spclient_radio") | Some("spotify_radio_playlist") => 0.25,
                _ => 0.0,
            };

            let is_liked = profile.liked_uris.contains(&track.uri);
            let play_count = profile.track_play_counts.get(&track.uri).copied().unwrap_or(0);
            let skip_count = profile.track_skip_counts.get(&track.uri).copied().unwrap_or(0);
            let last_played = profile.track_last_played.get(&track.uri).copied().unwrap_or(0);
            let is_discovery = !is_liked && play_count == 0;
            let is_new_artist = artist_aff <= 0.5;

            let fatigue = recency_fatigue_penalty(last_played, play_count, now_secs);
            let skip_penalty = (skip_count as f32) * 1.05;
            let jitter = deterministic_jitter(&track.uri, salt) * 0.65;

            let score = if let Some(mood_slug) = playlist_id.strip_prefix("rec:mood:") {
                let mood = MoodPreset::from_slug(mood_slug).unwrap_or(MoodPreset::Focus);
                let feat = self.resolve_audio_features(&track, &profile);
                // Hard genre gate: keep heavy metal / hardcore out of Chill & Focus mixes
                if matches!(mood, MoodPreset::Chill | MoodPreset::Focus) && cluster.is_heavy() {
                    continue;
                }
                // Hard BPM gate for profiled tracks so out-of-range songs never leak into a mood
                let known_bpm = self
                    .audio_profiles
                    .get(&track.uri)
                    .map(|p| p.bpm)
                    .filter(|&b| b >= 45.0);
                let mut verified_bpm_bonus = 0.0_f32;
                if let Some(bpm) = known_bpm {
                    if let Some((lo, hi)) = mood_bpm_range(mood) {
                        if bpm < lo - 4.0 || bpm > hi + 4.0 {
                            continue;
                        }
                        if (lo..=hi).contains(&bpm) {
                            verified_bpm_bonus = 0.35;
                        }
                    } else if let Some((target_bpm, _, _, _, _)) = live_vibe_tuple {
                        if target_bpm >= 55.0 && (bpm - target_bpm).abs() > 28.0 {
                            continue;
                        }
                        if target_bpm >= 55.0 && (bpm - target_bpm).abs() <= 15.0 {
                            verified_bpm_bonus = 0.35;
                        }
                    }
                }
                let fit = Self::mood_fit(feat, mood, live_vibe_tuple);
                let genre_bonus = genre_mood_bonus(cluster, feat.1, mood, current_cluster);
                if is_discovery {
                    let artist_nov = if is_new_artist {
                        0.30
                    } else {
                        norm_aff.clamp(-1.0, 0.40)
                    };
                    fit * 3.6
                        + genre_bonus
                        + verified_bpm_bonus
                        + cluster_fit * 0.55
                        + seed_rel * 0.55
                        + source_bonus * 0.60
                        + artist_nov
                        - skip_penalty
                        + jitter
                } else {
                    fit * 3.6
                        + genre_bonus
                        + verified_bpm_bonus
                        + norm_aff * 0.35
                        - fatigue
                        - skip_penalty
                        + jitter
                }
            } else {
                match playlist_id {
                    "rec:discover" => {
                        if is_discovery {
                            let artist_novelty = if is_new_artist {
                                0.85
                            } else {
                                0.15 + norm_aff.clamp(-1.0, 0.35)
                            };
                            artist_novelty
                                + cluster_fit * 1.35
                                + seed_rel * 0.90
                                + source_bonus
                                - skip_penalty
                                + jitter
                        } else {
                            // Only used as fallback if discovery pool is smaller than `count`
                            norm_aff.clamp(-1.0, 0.6) - fatigue - skip_penalty + jitter - 2.0
                        }
                    }
                    "rec:fresh" => {
                        if is_discovery {
                            let artist_novelty = if is_new_artist {
                                0.65
                            } else {
                                0.35 + norm_aff.clamp(-1.0, 0.50)
                            };
                            artist_novelty
                                + cluster_fit * 1.10
                                + seed_rel * 0.85
                                + source_bonus * 1.35
                                - skip_penalty
                                + jitter
                        } else {
                            let low_play_bonus = if play_count <= 1 { 0.8 } else { -0.6 };
                            low_play_bonus + norm_aff * 0.65 - fatigue - skip_penalty + jitter
                        }
                    }
                    "rec:daily-2" => {
                        let cluster_bonus =
                            daily_cluster_bonus(cluster, &artist_key, daily2_cluster, daily1_cluster, 1);
                        if is_discovery {
                            let artist_term = if is_new_artist {
                                0.45
                            } else {
                                norm_aff.clamp(-1.0, 0.70)
                            };
                            cluster_bonus
                                + cluster_fit * 0.85
                                + seed_rel * 0.95
                                + source_bonus
                                + artist_term
                                - skip_penalty
                                + jitter
                        } else {
                            cluster_bonus
                                + norm_aff * 1.10
                                + if is_liked { 0.25 } else { 0.0 }
                                - fatigue
                                - skip_penalty
                                + jitter
                        }
                    }
                    _ => {
                        // rec:daily-1 default: dominant genre cluster #1 when available
                        let cluster_bonus =
                            daily_cluster_bonus(cluster, &artist_key, daily1_cluster, daily2_cluster, 0);
                        if is_discovery {
                            let artist_term = if is_new_artist {
                                0.45
                            } else {
                                norm_aff.clamp(-1.0, 0.70)
                            };
                            cluster_bonus
                                + cluster_fit * 0.85
                                + seed_rel * 0.95
                                + source_bonus
                                + artist_term
                                - skip_penalty
                                + jitter
                        } else {
                            cluster_bonus
                                + norm_aff * 1.10
                                + if is_liked { 0.25 } else { 0.0 }
                                - fatigue
                                - skip_penalty
                                + jitter
                        }
                    }
                }
            };

            if is_discovery {
                discovery_scored.push((track, score));
            } else {
                familiar_scored.push((track, score));
            }
        }

        let (target_discovery, max_per_artist) = if playlist_id.starts_with("rec:mood:") {
            ((count + 1) / 2, 2)
        } else {
            match playlist_id {
                "rec:discover" => (count, 1),
                "rec:fresh" => ((count * 4).div_ceil(5), 1),
                _ => ((count * 55 + 50) / 100, 2),
            }
        };

        interleave_with_quota(
            discovery_scored,
            familiar_scored,
            count,
            target_discovery,
            max_per_artist,
        )
    }

    /// Ranks candidates for endless Smart Queue (Autoplay), prioritizing fresh tracks returned
    /// by the live Spotify Autoplay / radio request over stale cached candidates and enforcing
    /// a 24-hour repeat cooldown + artist variety across batches.
    pub fn rank_autoplay_candidates(
        &self,
        raw_candidates: &[Track],
        exclude_uris: &HashSet<String>,
        now_secs: i64,
        current_vibe: Option<(f32, f32, f32, f32, f32)>,
        count: usize,
    ) -> Vec<Track> {
        let profile = self.build_taste_profile(now_secs);
        let live_uris: HashSet<&str> = raw_candidates.iter().map(|t| t.uri.as_str()).collect();
        let recent_session_artists: HashSet<String> = self
            .history
            .iter()
            .filter(|h| (now_secs - h.started_at).max(0) < RECENT_SESSION_ARTIST_WINDOW_SECS)
            .map(|h| primary_artist_key(&h.track.artists))
            .filter(|k| !k.is_empty())
            .collect();

        let score_with_cooldown = |cooldown_secs: i64| -> Vec<(Track, f32)> {
            let mut seen = HashSet::new();
            let mut scored = Vec::new();
            for track in raw_candidates
                .iter()
                .chain(self.candidates.iter().map(|(t, _, _)| t))
            {
                if !track.uri.starts_with("spotify:track:")
                    || exclude_uris.contains(&track.uri)
                    || !seen.insert(track.uri.clone())
                    || self.is_blocked(track, &profile)
                {
                    continue;
                }

                let last_played = profile.track_last_played.get(&track.uri).copied().unwrap_or(0);
                if last_played > 0 && (now_secs - last_played) < cooldown_secs {
                    continue;
                }

                let artist_key = primary_artist_key(&track.artists);
                let cluster = self.resolve_genre_cluster(track, &profile);
                let artist_aff = profile.artist_affinity.get(&artist_key).copied().unwrap_or(0.0);
                let norm_aff = (artist_aff / 6.0).clamp(-1.0, 0.65);
                let cluster_fit = profile.cluster_affinity.get(&cluster).copied().unwrap_or(0.0);
                let seed_rel = profile
                    .candidate_seed_affinity
                    .get(&track.uri)
                    .copied()
                    .unwrap_or(0.0);
                let is_liked = profile.liked_uris.contains(&track.uri);
                let play_count = profile.track_play_counts.get(&track.uri).copied().unwrap_or(0);
                let skip_count = profile.track_skip_counts.get(&track.uri).copied().unwrap_or(0);
                let vibe_fit = if current_vibe.is_some() {
                    let feat = self.resolve_audio_features(track, &profile);
                    Self::mood_fit(feat, MoodPreset::MatchCurrent, current_vibe)
                } else {
                    0.5
                };
                let live_bonus = if live_uris.contains(track.uri.as_str()) {
                    1.25
                } else {
                    0.0
                };
                let novelty = if !is_liked && play_count == 0 {
                    1.15
                } else if play_count == 0 {
                    0.50
                } else {
                    0.0
                };
                let artist_repeat_penalty = if recent_session_artists.contains(&artist_key) {
                    0.75
                } else {
                    0.0
                };
                let fatigue = recency_fatigue_penalty(last_played, play_count, now_secs) * 0.75;
                let jitter = deterministic_jitter(&track.uri, (now_secs / 600) as u64) * 0.55;

                let score = live_bonus
                    + novelty
                    + norm_aff * 0.65
                    + cluster_fit * 0.65
                    + seed_rel * 0.45
                    + vibe_fit * 1.50
                    - fatigue
                    - artist_repeat_penalty
                    - (skip_count as f32) * 1.20
                    + jitter;
                scored.push((track.clone(), score));
            }
            scored
        };

        let mut scored = score_with_cooldown(AUTOPLAY_COOLDOWN_SECS);
        if scored.len() < count {
            scored = score_with_cooldown(AUTOPLAY_FALLBACK_COOLDOWN_SECS);
        }

        apply_diversity_ranking(scored, count, 1)
    }
}

fn daily_cluster_bonus(
    cluster: GenreCluster,
    artist_key: &str,
    preferred: Option<GenreCluster>,
    other: Option<GenreCluster>,
    fallback_parity: u64,
) -> f32 {
    if let (Some(pref), Some(oth)) = (preferred, other) {
        if cluster == pref {
            2.4
        } else if cluster == oth {
            -2.2
        } else if cluster != GenreCluster::Unknown {
            -0.35
        } else if fnv1a_hash(artist_key) % 2 == fallback_parity {
            0.35
        } else {
            -0.35
        }
    } else if fnv1a_hash(artist_key) % 2 == fallback_parity {
        1.25
    } else {
        -0.45
    }
}

fn recency_fatigue_penalty(last_played: i64, play_count: u32, now_secs: i64) -> f32 {
    let recency = if last_played > 0 {
        let age = (now_secs - last_played).max(0);
        if age < 6 * 3600 {
            2.80
        } else if age < 24 * 3600 {
            1.80
        } else if age < 3 * 86_400 {
            1.10
        } else if age < 7 * 86_400 {
            0.55
        } else {
            0.0
        }
    } else {
        0.0
    };
    recency + (play_count as f32).ln_1p() * 0.45
}

fn sort_scored_desc(scored: &mut [(Track, f32)]) {
    scored.sort_by(|a, b| {
        let sa = if a.1.is_finite() { a.1 } else { f32::NEG_INFINITY };
        let sb = if b.1.is_finite() { b.1 } else { f32::NEG_INFINITY };
        sb.total_cmp(&sa)
    });
}

/// Selects up to `count` tracks combining `discovery` (truly unplayed, non-liked tracks) and
/// `familiar` tracks so at least `target_discovery` slots go to fresh discoveries (falling back
/// gracefully if either bucket runs short), interleaving them evenly while enforcing
/// `max_per_artist` and avoiding back-to-back tracks by the same primary artist.
fn interleave_with_quota(
    mut discovery: Vec<(Track, f32)>,
    mut familiar: Vec<(Track, f32)>,
    count: usize,
    target_discovery: usize,
    max_per_artist: usize,
) -> Vec<Track> {
    if count == 0 {
        return Vec::new();
    }
    sort_scored_desc(&mut discovery);
    sort_scored_desc(&mut familiar);

    let target_d = target_discovery.min(count);
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    let mut picked_d: Vec<Track> = Vec::with_capacity(target_d);
    let mut leftover_d: Vec<Track> = Vec::new();
    for (t, _) in discovery {
        let artist = primary_artist_key(&t.artists);
        let cur = artist_counts.get(&artist).copied().unwrap_or(0);
        if picked_d.len() < target_d && cur < max_per_artist {
            *artist_counts.entry(artist).or_insert(0) += 1;
            picked_d.push(t);
        } else {
            leftover_d.push(t);
        }
    }

    let target_f = count.saturating_sub(picked_d.len());
    let mut picked_f: Vec<Track> = Vec::with_capacity(target_f);
    let mut leftover_f: Vec<Track> = Vec::new();
    for (t, _) in familiar {
        let artist = primary_artist_key(&t.artists);
        let cur = artist_counts.get(&artist).copied().unwrap_or(0);
        if picked_f.len() < target_f && cur < max_per_artist {
            *artist_counts.entry(artist).or_insert(0) += 1;
            picked_f.push(t);
        } else {
            leftover_f.push(t);
        }
    }

    // Backfill remaining slots from discovery first, then familiar
    if picked_d.len() + picked_f.len() < count {
        for t in leftover_d {
            if picked_d.len() + picked_f.len() >= count {
                break;
            }
            let artist = primary_artist_key(&t.artists);
            let cur = artist_counts.get(&artist).copied().unwrap_or(0);
            if cur < max_per_artist {
                *artist_counts.entry(artist).or_insert(0) += 1;
                picked_d.push(t);
            }
        }
    }
    if picked_d.len() + picked_f.len() < count {
        for t in leftover_f {
            if picked_d.len() + picked_f.len() >= count {
                break;
            }
            let artist = primary_artist_key(&t.artists);
            let cur = artist_counts.get(&artist).copied().unwrap_or(0);
            if cur < max_per_artist {
                *artist_counts.entry(artist).or_insert(0) += 1;
                picked_f.push(t);
            }
        }
    }

    // Evenly interleave discovery & familiar while avoiding back-to-back same primary artist
    let mut out: Vec<Track> = Vec::with_capacity(picked_d.len() + picked_f.len());
    let mut d_iter = std::collections::VecDeque::from(picked_d);
    let mut f_iter = std::collections::VecDeque::from(picked_f);
    let mut last_artist = String::new();
    let total_d = d_iter.len();
    let total_f = f_iter.len();
    let mut used_d = 0usize;
    let mut used_f = 0usize;

    let pop_avoiding_artist =
        |q: &mut std::collections::VecDeque<Track>, avoid: &str| -> Option<Track> {
            if !avoid.is_empty() {
                if let Some(pos) = q
                    .iter()
                    .position(|t| primary_artist_key(&t.artists) != avoid)
                {
                    return q.remove(pos);
                }
            }
            q.pop_front()
        };

    while !d_iter.is_empty() || !f_iter.is_empty() {
        let prefer_discovery = if f_iter.is_empty() {
            true
        } else if d_iter.is_empty() {
            false
        } else {
            // Bresenham-style proportional interleaving
            used_d * total_f <= used_f * total_d
        };

        let next = if prefer_discovery {
            if let Some(t) = pop_avoiding_artist(&mut d_iter, &last_artist) {
                used_d += 1;
                Some(t)
            } else {
                used_f += 1;
                pop_avoiding_artist(&mut f_iter, &last_artist)
            }
        } else if let Some(t) = pop_avoiding_artist(&mut f_iter, &last_artist) {
            used_f += 1;
            Some(t)
        } else {
            used_d += 1;
            pop_avoiding_artist(&mut d_iter, &last_artist)
        };

        if let Some(track) = next {
            last_artist = primary_artist_key(&track.artists);
            out.push(track);
        }
    }

    out
}

/// Greedy MMR-lite diversity pass:
/// - Never places two tracks by the same primary artist back-to-back (when alternatives exist).
/// - Caps any single artist to `max_per_artist` tracks in the output list.
fn apply_diversity_ranking(
    mut scored: Vec<(Track, f32)>,
    count: usize,
    max_per_artist: usize,
) -> Vec<Track> {
    sort_scored_desc(&mut scored);

    let mut out: Vec<Track> = Vec::with_capacity(count);
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    let mut last_artist = String::new();
    let mut deferred: Vec<Track> = Vec::new();

    for (track, _) in scored {
        if out.len() >= count {
            break;
        }
        let artist = primary_artist_key(&track.artists);
        let cur_count = artist_counts.get(&artist).copied().unwrap_or(0);
        if cur_count >= max_per_artist {
            continue;
        }
        if !last_artist.is_empty() && artist == last_artist {
            deferred.push(track);
            continue;
        }
        *artist_counts.entry(artist.clone()).or_insert(0) += 1;
        last_artist = artist;
        out.push(track);
    }

    // Fill remaining slots from deferred if pool was small
    for track in deferred {
        if out.len() >= count {
            break;
        }
        let artist = primary_artist_key(&track.artists);
        let cur_count = artist_counts.get(&artist).copied().unwrap_or(0);
        if cur_count < max_per_artist {
            *artist_counts.entry(artist).or_insert(0) += 1;
            out.push(track);
        }
    }

    out
}

fn mood_bpm_range(mood: MoodPreset) -> Option<(f32, f32)> {
    match mood {
        MoodPreset::Focus => Some((65.0, 115.0)),
        MoodPreset::Energy => Some((118.0, 175.0)),
        MoodPreset::Chill => Some((60.0, 105.0)),
        MoodPreset::Night => Some((75.0, 125.0)),
        MoodPreset::MatchCurrent => None,
    }
}

fn genre_mood_bonus(
    cluster: GenreCluster,
    energy: f32,
    mood: MoodPreset,
    current_cluster: Option<GenreCluster>,
) -> f32 {
    match mood {
        MoodPreset::Chill => match cluster {
            GenreCluster::Chill | GenreCluster::Folk | GenreCluster::Jazz => 1.8,
            GenreCluster::Classical | GenreCluster::RnbSoul => 1.2,
            GenreCluster::Indie => 0.85,
            GenreCluster::Electronic | GenreCluster::Synthwave if energy > 0.68 => -2.4,
            GenreCluster::Heavy | GenreCluster::Punk => -8.0,
            GenreCluster::Dnb | GenreCluster::Phonk => -4.5,
            GenreCluster::Rock if energy > 0.65 => -1.5,
            _ => 0.0,
        },
        MoodPreset::Focus => match cluster {
            GenreCluster::Chill | GenreCluster::Classical | GenreCluster::Jazz => 1.5,
            GenreCluster::Synthwave | GenreCluster::Electronic if energy <= 0.65 => 1.0,
            GenreCluster::Indie | GenreCluster::Folk => 0.65,
            GenreCluster::Heavy | GenreCluster::Punk => -6.0,
            GenreCluster::Phonk => -3.5,
            _ => 0.0,
        },
        MoodPreset::Energy => match cluster {
            GenreCluster::Heavy | GenreCluster::Punk | GenreCluster::Dnb => 1.6,
            GenreCluster::Electronic | GenreCluster::Phonk => 1.25,
            GenreCluster::Synthwave | GenreCluster::Latin => 0.8,
            GenreCluster::HipHop => 0.6,
            GenreCluster::Rock => 0.5,
            GenreCluster::Chill | GenreCluster::Classical | GenreCluster::Folk => -3.5,
            _ => 0.0,
        },
        MoodPreset::Night => match cluster {
            GenreCluster::Synthwave | GenreCluster::PostPunk | GenreCluster::Electronic => 1.25,
            GenreCluster::Indie | GenreCluster::RnbSoul | GenreCluster::Jazz => 0.95,
            GenreCluster::Chill | GenreCluster::Classical => 0.7,
            GenreCluster::HipHop | GenreCluster::Phonk => 0.5,
            GenreCluster::Heavy | GenreCluster::Punk => -2.8,
            _ => 0.0,
        },
        MoodPreset::MatchCurrent => match current_cluster {
            Some(cur) if cur != GenreCluster::Unknown && cluster == cur => 1.8,
            Some(GenreCluster::Chill | GenreCluster::Classical | GenreCluster::Folk)
                if cluster.is_heavy() =>
            {
                -3.2
            }
            Some(cur) if cur.is_heavy() && matches!(cluster, GenreCluster::Chill | GenreCluster::Classical) => {
                -3.2
            }
            _ => 0.0,
        },
    }
}

fn fnv1a_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn deterministic_jitter(uri: &str, salt: u64) -> f32 {
    let h = fnv1a_hash(uri) ^ salt.wrapping_mul(0x9e3779b97f4a7c15);
    ((h & 0xffff) as f32) / 65535.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_track(id: &str, name: &str, artist: &str) -> Track {
        Track {
            id: id.into(),
            uri: format!("spotify:track:{id}"),
            name: name.into(),
            artists: artist.into(),
            album: "Album".into(),
            duration_ms: 210_000,
            cover_url: None,
        }
    }

    #[test]
    fn blocks_disliked_tracks_and_muted_artists() {
        let mut data = RecEngineData::default();
        let t1 = mk_track("1", "Song A", "Artist One");
        let t2 = mk_track("2", "Song B", "Muted Band");
        let t3 = mk_track("3", "Song C", "Good Artist");
        data.candidates = vec![
            (t1.clone(), "seed".into(), "radio".into()),
            (t2.clone(), "seed".into(), "radio".into()),
            (t3.clone(), "seed".into(), "radio".into()),
        ];
        data.feedback = vec![
            FeedbackEntry {
                target_uri: t1.uri.clone(),
                target_type: "track".into(),
                kind: FeedbackKind::Dislike,
                label: t1.name.clone(),
                created_at: 100,
            },
            FeedbackEntry {
                target_uri: "muted band".into(),
                target_type: "artist".into(),
                kind: FeedbackKind::MuteArtist,
                label: "Muted Band".into(),
                created_at: 101,
            },
        ];

        let res = data.generate_virtual_playlist("rec:discover", 10_000, None, None, 10);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].uri, t3.uri);
    }

    #[test]
    fn early_skips_penalize_and_completions_boost_artist_affinity() {
        let mut data = RecEngineData::default();
        let loved = mk_track("1", "Loved", "Alpha");
        let skipped = mk_track("2", "Skipped", "Beta");
        data.history = vec![
            PlayHistoryEntry {
                track: loved,
                started_at: 1_000_000,
                listened_ms: 190_000,
                completed: true,
                skipped_early: false,
                source_context: "liked".into(),
            },
            PlayHistoryEntry {
                track: skipped,
                started_at: 1_000_050,
                listened_ms: 5_000,
                completed: false,
                skipped_early: true,
                source_context: "radio".into(),
            },
        ];

        let profile = data.build_taste_profile(1_000_100);
        assert!(profile.artist_affinity["alpha"] > 1.5);
        assert!(profile.artist_affinity["beta"] < -1.0);
    }

    #[test]
    fn mood_fit_prefers_matching_bpm_and_energy() {
        let chill_feat = (82.0, 0.24, 0.30, 0.42, 0.25);
        let energy_feat = (142.0, 0.88, 0.84, 0.65, 0.70);

        let chill_on_chill = RecEngineData::mood_fit(chill_feat, MoodPreset::Chill, None);
        let energy_on_chill = RecEngineData::mood_fit(energy_feat, MoodPreset::Chill, None);
        assert!(chill_on_chill > energy_on_chill + 0.4);

        let energy_on_energy = RecEngineData::mood_fit(energy_feat, MoodPreset::Energy, None);
        let chill_on_energy = RecEngineData::mood_fit(chill_feat, MoodPreset::Energy, None);
        assert!(energy_on_energy > chill_on_energy + 0.4);
    }

    #[test]
    fn diversity_guard_prevents_back_to_back_same_artist() {
        let scored = vec![
            (mk_track("1", "A1", "SameArtist"), 10.0),
            (mk_track("2", "A2", "SameArtist"), 9.5),
            (mk_track("3", "A3", "SameArtist"), 9.0),
            (mk_track("4", "B1", "OtherArtist"), 8.0),
            (mk_track("5", "C1", "ThirdArtist"), 7.0),
        ];
        let ranked = apply_diversity_ranking(scored, 5, 2);
        assert_eq!(ranked.len(), 4); // max 2 for SameArtist + B1 + C1
        assert_ne!(
            primary_artist_key(&ranked[0].artists),
            primary_artist_key(&ranked[1].artists)
        );
    }

    #[test]
    fn discover_mix_prioritizes_unplayed_non_liked_candidates() {
        let mut data = RecEngineData::default();
        let liked = mk_track("1", "Old Favorite", "Artist A");
        let fresh = mk_track("2", "Brand New", "Artist B");
        data.liked_tracks = vec![liked.clone()];
        data.candidates = vec![(fresh.clone(), "seed".into(), "radio".into())];
        data.history = vec![PlayHistoryEntry {
            track: liked.clone(),
            started_at: 99_900,
            listened_ms: 200_000,
            completed: true,
            skipped_early: false,
            source_context: "liked".into(),
        }];

        let mix = data.generate_virtual_playlist("rec:discover", 100_000, None, None, 5);
        assert_eq!(mix[0].uri, fresh.uri);
    }

    #[test]
    fn chill_mood_excludes_heavy_metal_even_with_high_affinity() {
        let mut data = RecEngineData::default();
        let metal = mk_track("m1", "My Own Summer", "Deftones");
        let indie = mk_track("i1", "Lovers Rock", "TV Girl");
        data.top_tracks = vec![metal.clone(), indie.clone()];
        data.artist_genres
            .insert("deftones".into(), vec!["nu metal".into(), "alternative metal".into()]);
        data.artist_genres
            .insert("tv girl".into(), vec!["indie pop".into(), "bedroom pop".into()]);

        let chill = data.generate_virtual_playlist("rec:mood:chill", 100_000, None, None, 10);
        assert_eq!(chill.len(), 1);
        assert_eq!(chill[0].uri, indie.uri);
    }

    #[test]
    fn daily_mixes_segregate_by_genre_clusters() {
        let mut data = RecEngineData::default();
        let m1 = mk_track("m1", "Be Quiet", "Deftones");
        let m2 = mk_track("m2", "Duality", "Slipknot");
        let i1 = mk_track("i1", "Louise", "TV Girl");
        let i2 = mk_track("i2", "Witches", "Alice Phoebe Lou");
        data.top_tracks = vec![m1.clone(), m2.clone(), i1.clone(), i2.clone()];
        data.artist_genres
            .insert("deftones".into(), vec!["nu metal".into()]);
        data.artist_genres
            .insert("slipknot".into(), vec!["nu metal".into()]);
        data.artist_genres
            .insert("tv girl".into(), vec!["indie pop".into()]);
        data.artist_genres
            .insert("alice phoebe lou".into(), vec!["indie".into()]);

        let dm1 = data.generate_virtual_playlist("rec:daily-1", 100_000, None, None, 2);
        let dm2 = data.generate_virtual_playlist("rec:daily-2", 100_000, None, None, 2);
        let dm1_artists: HashSet<String> = dm1.iter().map(|t| primary_artist_key(&t.artists)).collect();
        let dm2_artists: HashSet<String> = dm2.iter().map(|t| primary_artist_key(&t.artists)).collect();
        assert!(dm1_artists.is_disjoint(&dm2_artists));
    }

    #[test]
    fn mood_mixes_enforce_bpm_range_for_profiled_tracks() {
        let mut data = RecEngineData::default();
        let slow = mk_track("s1", "La Vie En Rose", "Artist Slow");
        let fast = mk_track("f1", "Blyskit", "Artist Fast");
        let mid_slow = mk_track("m1", "starly - Slowed", "Artist Mid");
        let energy = mk_track("e1", "Driving Beat", "Artist Energy");
        data.liked_tracks = vec![slow.clone(), fast.clone(), mid_slow.clone(), energy.clone()];

        let mk_prof = |uri: &str, bpm: f32, energy: f32| TrackAudioProfile {
            track_uri: uri.to_string(),
            bpm,
            energy,
            bass: 0.5,
            mid: 0.5,
            treble: 0.5,
            sample_count: 10_000,
            updated_at: 100_000,
            musical_key: None,
        };
        data.audio_profiles
            .insert(slow.uri.clone(), mk_prof(&slow.uri, 76.0, 0.25));
        data.audio_profiles
            .insert(fast.uri.clone(), mk_prof(&fast.uri, 170.0, 0.72));
        data.audio_profiles
            .insert(mid_slow.uri.clone(), mk_prof(&mid_slow.uri, 92.0, 0.45));
        data.audio_profiles
            .insert(energy.uri.clone(), mk_prof(&energy.uri, 136.0, 0.85));

        let chill = data.generate_virtual_playlist("rec:mood:chill", 100_000, None, None, 10);
        let chill_uris: HashSet<&str> = chill.iter().map(|t| t.uri.as_str()).collect();
        assert!(chill_uris.contains(slow.uri.as_str()));
        assert!(!chill_uris.contains(fast.uri.as_str()));
        assert!(!chill_uris.contains(energy.uri.as_str()));

        let hi = data.generate_virtual_playlist("rec:mood:energy", 100_000, None, None, 10);
        let hi_uris: HashSet<&str> = hi.iter().map(|t| t.uri.as_str()).collect();
        assert!(hi_uris.contains(energy.uri.as_str()));
        assert!(!hi_uris.contains(mid_slow.uri.as_str()));
        assert!(!hi_uris.contains(slow.uri.as_str()));
    }

    #[test]
    fn daily_mix_enforces_discovery_quota_even_with_heavy_liked_affinity() {
        let mut data = RecEngineData::default();
        let now = 1_700_000_000;
        // 15 heavily played liked tracks by top artists
        for i in 0..15 {
            let t = mk_track(&format!("liked{i}"), &format!("Fav {i}"), &format!("TopBand {i}"));
            data.liked_tracks.push(t.clone());
            data.top_tracks.push(t.clone());
            data.artist_genres
                .insert(format!("topband {i}"), vec!["indie rock".into()]);
            for p in 0..5 {
                data.history.push(PlayHistoryEntry {
                    track: t.clone(),
                    started_at: now - 3600 * (p + 2),
                    listened_ms: 200_000,
                    completed: true,
                    skipped_early: false,
                    source_context: "liked".into(),
                });
            }
        }
        // 15 brand-new unplayed candidates from new artists in the same genre cluster
        for i in 0..15 {
            let t = mk_track(
                &format!("new{i}"),
                &format!("Fresh Song {i}"),
                &format!("NewBand {i}"),
            );
            data.candidates
                .push((t, "spotify:track:liked0".into(), "related_artist".into()));
            data.artist_genres
                .insert(format!("newband {i}"), vec!["indie pop".into()]);
        }

        let dm1 = data.generate_virtual_playlist("rec:daily-1", now, None, None, 20);
        assert_eq!(dm1.len(), 20);
        let new_count = dm1.iter().filter(|t| t.id.starts_with("new")).count();
        assert!(
            new_count >= 10,
            "Daily Mix should include at least 50% fresh discoveries, got {new_count}/20"
        );
    }

    #[test]
    fn discover_weekly_picks_new_artists_in_taste_cluster_without_liked_leaks() {
        let mut data = RecEngineData::default();
        let now = 1_700_000_000;
        let fav = mk_track("fav1", "Favorite Hit", "KnownBand");
        data.liked_tracks.push(fav.clone());
        data.top_tracks.push(fav.clone());
        data.artist_genres
            .insert("knownband".into(), vec!["synthwave".into()]);

        let known_unplayed = mk_track("ku1", "B-Side", "KnownBand");
        let new_matching = mk_track("nm1", "Neon Drive", "FreshSynth");
        let new_offgenre = mk_track("no1", "Country Road", "RandomFolk");
        data.candidates = vec![
            (known_unplayed.clone(), fav.uri.clone(), "spclient_radio".into()),
            (new_matching.clone(), fav.uri.clone(), "related_artist".into()),
            (new_offgenre.clone(), "other".into(), "spclient_radio".into()),
        ];
        data.artist_genres
            .insert("freshsynth".into(), vec!["synthwave".into()]);
        data.artist_genres
            .insert("randomfolk".into(), vec!["folk".into()]);

        let disc = data.generate_virtual_playlist("rec:discover", now, None, None, 3);
        assert_eq!(disc[0].uri, new_matching.uri);
        assert!(!disc.iter().any(|t| t.uri == fav.uri));
    }

    #[test]
    fn mood_mix_enforces_discovery_quota_even_when_candidates_lack_bpm() {
        let mut data = RecEngineData::default();
        let now = 1_700_000_000;
        for i in 0..12 {
            let t = mk_track(&format!("l{i}"), &format!("Liked Energy {i}"), &format!("LBand {i}"));
            data.liked_tracks.push(t.clone());
            data.artist_genres
                .insert(format!("lband {i}"), vec!["electronic".into()]);
            data.audio_profiles.insert(
                t.uri.clone(),
                TrackAudioProfile {
                    track_uri: t.uri.clone(),
                    bpm: 136.0,
                    energy: 0.85,
                    bass: 0.8,
                    mid: 0.5,
                    treble: 0.65,
                    sample_count: 10_000,
                    updated_at: now,
                    musical_key: None,
                },
            );
        }
        for i in 0..12 {
            let t = mk_track(&format!("c{i}"), &format!("New Energy {i}"), &format!("CBand {i}"));
            data.candidates
                .push((t, "spotify:track:l0".into(), "related_artist".into()));
            data.artist_genres
                .insert(format!("cband {i}"), vec!["electronic".into()]);
        }

        let energy = data.generate_virtual_playlist("rec:mood:energy", now, None, None, 12);
        let new_count = energy.iter().filter(|t| t.id.starts_with('c')).count();
        assert!(
            new_count >= 6,
            "Mood mix should include >=50% unplayed discoveries even without BPM profiles, got {new_count}/12"
        );
    }

    #[test]
    fn rotation_salt_varies_playlist_order_on_refresh() {
        let mut data = RecEngineData::default();
        let now = 1_700_000_000;
        for i in 0..30 {
            let t = mk_track(&format!("t{i}"), &format!("Song {i}"), &format!("Band {i}"));
            data.candidates
                .push((t, "seed".into(), "spclient_radio".into()));
            data.artist_genres
                .insert(format!("band {i}"), vec!["indie".into()]);
        }
        let run1: Vec<String> = data
            .generate_virtual_playlist_with_salt("rec:discover", now, None, None, 10, 0)
            .into_iter()
            .map(|t| t.uri)
            .collect();
        let run2: Vec<String> = data
            .generate_virtual_playlist_with_salt("rec:discover", now, None, None, 10, 1)
            .into_iter()
            .map(|t| t.uri)
            .collect();
        assert_ne!(run1, run2);
    }

    #[test]
    fn autoplay_prefers_live_candidates_and_respects_24h_cooldown() {
        let mut data = RecEngineData::default();
        let now = 1_700_000_000;
        let stale_fav = mk_track("sf1", "Old Fav", "MegaArtist");
        let played_8h_ago = mk_track("p8", "Played Earlier", "MegaArtist");
        let live_fresh = mk_track("lf1", "Fresh Continuation", "NewArtist");

        data.top_tracks.push(stale_fav.clone());
        data.liked_tracks.push(stale_fav.clone());
        data.candidates = vec![
            (stale_fav.clone(), "seed".into(), "autoplay_radio".into()),
            (played_8h_ago.clone(), "seed".into(), "autoplay_radio".into()),
        ];
        data.history.push(PlayHistoryEntry {
            track: played_8h_ago.clone(),
            started_at: now - 8 * 3600,
            listened_ms: 200_000,
            completed: true,
            skipped_early: false,
            source_context: "queue".into(),
        });

        let ranked = data.rank_autoplay_candidates(
            std::slice::from_ref(&live_fresh),
            &HashSet::new(),
            now,
            None,
            2,
        );
        assert_eq!(ranked[0].uri, live_fresh.uri);
        assert!(
            !ranked.iter().any(|t| t.uri == played_8h_ago.uri),
            "track played 8h ago must stay inside 24h autoplay cooldown"
        );
    }
}
