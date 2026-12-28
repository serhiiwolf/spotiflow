use super::mixes::unix_now;
use super::SharedCache;
use crate::audio_viz::AudioVizTap;
use crate::cache::MetadataCache;
use crate::models::{
    CoreEvent, FeedbackEntry, FeedbackKind, PlayHistoryEntry, Track, TrackAudioProfile,
};
use crate::recommendations::{classify_play, RecEngineData};
use crate::spotify::api::SpotifyWebApi;
use crate::spotify::player::{
    fetch_autoplay_tracks_via_librespot, fetch_radio_tracks_via_librespot,
};
use async_channel::Sender as EventSender;
use librespot::core::session::Session;
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

/// Merges local SQLite `play_history` (most recent first) on top of Spotify Web API / cached
/// `recent` tracks, deduplicating by URI and relink-safe track identity.
pub(crate) fn merge_recent_tracks(
    history: &[PlayHistoryEntry],
    fallback_recent: &[Track],
    limit: usize,
) -> Vec<Track> {
    let mut out: Vec<Track> = Vec::with_capacity(limit);
    for entry in history {
        if out.len() >= limit {
            break;
        }
        if !out.iter().any(|existing| existing.matches_playback(&entry.track)) {
            out.push(entry.track.clone());
        }
    }
    for track in fallback_recent {
        if out.len() >= limit {
            break;
        }
        if !out.iter().any(|existing| existing.matches_playback(track)) {
            out.push(track.clone());
        }
    }
    out
}

pub(super) fn build_merged_recent_from_cache(
    cache: &MetadataCache,
    api_recent: Option<&[Track]>,
    limit: usize,
) -> Vec<Track> {
    let history = cache.load_play_history(limit * 2).unwrap_or_default();
    let fallback: Vec<Track> = match api_recent {
        Some(slice) => slice.to_vec(),
        None => cache.load_tracks("recent").unwrap_or_default(),
    };
    merge_recent_tracks(&history, &fallback, limit)
}

/// Tracks actual playing duration of the active track, excluding time spent paused.
pub(super) struct ActiveTrackTimer {
    pub(super) started_at: i64,
    accumulated: std::time::Duration,
    playing_since: Option<std::time::Instant>,
}

impl ActiveTrackTimer {
    pub(super) fn new(started_at: i64) -> Self {
        Self {
            started_at,
            accumulated: std::time::Duration::ZERO,
            playing_since: Some(std::time::Instant::now()),
        }
    }

    pub(super) fn set_playing(&mut self, is_playing: bool) {
        if is_playing {
            if self.playing_since.is_none() {
                self.playing_since = Some(std::time::Instant::now());
            }
        } else if let Some(since) = self.playing_since.take() {
            self.accumulated = self.accumulated.saturating_add(since.elapsed());
        }
    }

    pub(super) fn elapsed_ms(&self) -> u32 {
        let extra = self
            .playing_since
            .map(|since| since.elapsed())
            .unwrap_or(std::time::Duration::ZERO);
        self.accumulated
            .saturating_add(extra)
            .as_millis()
            .min(u32::MAX as u128) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_track_timer_excludes_paused_duration() {
        let mut timer = ActiveTrackTimer::new(1_700_000_000);
        std::thread::sleep(std::time::Duration::from_millis(20));
        timer.set_playing(false);
        let paused_at = timer.elapsed_ms();
        std::thread::sleep(std::time::Duration::from_millis(40));
        assert_eq!(timer.elapsed_ms(), paused_at);
        timer.set_playing(true);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(timer.elapsed_ms() > paused_at);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn finalize_played_track(
    prev_track: Track,
    timer: ActiveTrackTimer,
    pending_user_skip: bool,
    reached_end_of_track: bool,
    context_uri: &Option<String>,
    last_completed_seeds: &mut Vec<Track>,
    viz_tap: &Arc<AudioVizTap>,
    cache: &SharedCache,
    event_tx: &EventSender<CoreEvent>,
    now_s: i64,
) {
    let started_at = timer.started_at;
    let listened_ms = timer.elapsed_ms();
    if listened_ms < 2_500 && !reached_end_of_track {
        viz_tap.reset_passive_profile();
        return;
    }

    let (mut completed, mut skipped_early) =
        classify_play(listened_ms, prev_track.duration_ms, pending_user_skip);
    if reached_end_of_track {
        completed = true;
        skipped_early = false;
    }

    let entry = PlayHistoryEntry {
        track: prev_track.clone(),
        started_at,
        listened_ms: listened_ms.max(if reached_end_of_track {
            prev_track.duration_ms
        } else {
            0
        }),
        completed,
        skipped_early,
        source_context: context_uri
            .clone()
            .unwrap_or_else(|| "queue".to_string()),
    };

    if completed && !skipped_early {
        last_completed_seeds.push(prev_track.clone());
        if last_completed_seeds.len() > 5 {
            last_completed_seeds.remove(0);
        }
    }

    let passive_prof = viz_tap.take_passive_profile();
    let mut saved_bpm: Option<(String, u16)> = None;
    let mut updated_recent: Option<Vec<Track>> = None;

    if let Ok(mut guard) = cache.lock() {
        if let Some(ref mut c) = *guard {
            let _ = c.record_play(&entry);
            let merged = build_merged_recent_from_cache(c, None, 50);
            let _ = c.save_tracks("recent", &merged);
            updated_recent = Some(merged);

            if let Some((bpm, energy, bass, mid, treble, sample_count)) = passive_prof {
                if listened_ms >= 15_000 {
                    let _ = c.upsert_audio_profile(&TrackAudioProfile {
                        track_uri: prev_track.uri.clone(),
                        bpm,
                        energy,
                        bass,
                        mid,
                        treble,
                        sample_count: sample_count.min(MetadataCache::API_PROFILE_SAMPLE_COUNT - 1),
                        updated_at: now_s,
                        musical_key: None,
                    });
                    if bpm >= 50.0 {
                        saved_bpm = Some((prev_track.uri.clone(), bpm.round() as u16));
                    }
                }
            }
        }
    }

    if let Some(recent) = updated_recent {
        let _ = event_tx.send(CoreEvent::RecentTracksLoaded(recent)).await;
    }
    if let Some((uri, bpm_u16)) = saved_bpm {
        let _ = event_tx
            .send(CoreEvent::TrackMetadataSynced {
                track_bpms: vec![(uri, bpm_u16)],
                track_keys: Vec::new(),
                artist_genres: Vec::new(),
            })
            .await;
    }
}

pub(super) fn load_rec_data_from_cache(c: &MetadataCache) -> RecEngineData {
    let audio_profiles = c
        .load_audio_profiles()
        .unwrap_or_default()
        .into_iter()
        .map(|p| (p.track_uri.clone(), p))
        .collect();
    RecEngineData {
        history: c.load_play_history(2_000).unwrap_or_default(),
        feedback: c.load_feedback().unwrap_or_default(),
        audio_profiles,
        artist_genres: c.load_artist_genres().unwrap_or_default(),
        liked_tracks: c.load_tracks("liked").unwrap_or_default(),
        top_tracks: c.load_tracks("top").unwrap_or_default(),
        recent_tracks: c.load_tracks("recent").unwrap_or_default(),
        candidates: c.load_rec_candidates(3_500).unwrap_or_default(),
    }
}

pub(super) fn feedback_event_from_entries(entries: &[FeedbackEntry]) -> CoreEvent {
    let mut disliked_uris = Vec::new();
    let mut muted_artists = Vec::new();
    for e in entries {
        match e.kind {
            FeedbackKind::Dislike => disliked_uris.push(e.target_uri.clone()),
            FeedbackKind::MuteArtist => muted_artists.push(e.label.clone()),
        }
    }
    CoreEvent::FeedbackUpdated {
        disliked_uris,
        muted_artists,
        entries: entries.to_vec(),
        can_undo: !entries.is_empty(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_autoplay_fetch(
    seed: Track,
    exclude_uris: HashSet<String>,
    recent_track_uris: Vec<String>,
    session_opt: Option<Session>,
    web_api_opt: Option<SpotifyWebApi>,
    cache: SharedCache,
    live_vibe: Option<(u16, f32)>,
    autoplay_tx: UnboundedSender<(String, Vec<Track>)>,
) {
    tokio::spawn(async move {
        let mut raw_candidates = Vec::new();
        let mut seen_raw: HashSet<String> = HashSet::new();

        if let Some(ref sess) = session_opt {
            // 1. Primary: Spotify's native `/context-resolve/v1/autoplay` (actively avoids recent_track_uris)
            let native = fetch_autoplay_tracks_via_librespot(
                sess,
                &seed.uri,
                &recent_track_uris,
                30,
            )
            .await;
            if !native.is_empty() {
                if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let _ = c.save_rec_candidates(
                            &seed.uri,
                            "autoplay_context",
                            &native,
                            unix_now(),
                        );
                    }
                }
                for t in native {
                    if seen_raw.insert(t.uri.clone()) {
                        raw_candidates.push(t);
                    }
                }
            }

            // 2. Supplement with deeper radio playlist if native autoplay returned few tracks
            if raw_candidates.len() < 14 {
                let radio = fetch_radio_tracks_via_librespot(sess, &seed, 35).await;
                if !radio.is_empty() {
                    if let Ok(mut guard) = cache.lock() {
                        if let Some(ref mut c) = *guard {
                            let _ = c.save_rec_candidates(
                                &seed.uri,
                                "autoplay_radio",
                                &radio,
                                unix_now(),
                            );
                        }
                    }
                    for t in radio {
                        if seen_raw.insert(t.uri.clone()) {
                            raw_candidates.push(t);
                        }
                    }
                }
            }
        }
        if raw_candidates.is_empty() {
            if let Some(ref api) = web_api_opt {
                if let Ok(sim) = api.similar_tracks(&seed, 16).await {
                    raw_candidates = sim;
                }
            }
        }

        let ranked = if let Ok(guard) = cache.lock() {
            if let Some(ref c) = *guard {
                let data = load_rec_data_from_cache(c);
                let vibe_tuple = live_vibe.and_then(|(bpm, energy)| {
                    (bpm > 0 || energy > 0.01)
                        .then_some((bpm as f32, energy, energy * 0.9, energy * 0.8, energy * 0.6))
                });
                data.rank_autoplay_candidates(&raw_candidates, &exclude_uris, unix_now(), vibe_tuple, 8)
            } else {
                raw_candidates.into_iter().take(8).collect()
            }
        } else {
            raw_candidates.into_iter().take(8).collect()
        };

        let _ = autoplay_tx.send((seed.name, ranked));
    });
}
