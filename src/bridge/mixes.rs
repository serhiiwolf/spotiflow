use super::history::load_rec_data_from_cache;
use super::library::spawn_cover_prefetch;
use super::SharedCache;
use crate::cache::MetadataCache;
use crate::models::{
    CoreEvent, FeedbackKind, HomeMix, HomeMixSource, MoodPreset, MusicalKey, Track,
};
use crate::recommendations::primary_artist_key as rec_artist_key;
use crate::spotify::api::SpotifyWebApi;
use crate::spotify::player::{
    fetch_autoplay_tracks_via_librespot, fetch_radio_playlist_tracks_via_librespot,
    fetch_related_artist_tracks_via_librespot, resolve_artist_radio_via_librespot,
    resolve_radio_mix_via_librespot,
};
use async_channel::Sender as EventSender;
use librespot::core::session::Session;
use rand::seq::SliceRandom;
use reqwest::Client;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::Semaphore;

enum SeedKind {
    Track(Track),
    Artist(crate::models::TopArtist),
}

struct SeedSpec {
    kind: SeedKind,
    seed_badge: String,
    tag_label: String,
    monogram: String,
    source: HomeMixSource,
}

fn primary_artist_key(track: &Track) -> String {
    track
        .artists
        .split(',')
        .next()
        .map(str::trim)
        .unwrap_or(&track.artists)
        .to_lowercase()
}

fn monogram_for_text(text: &str, idx_1_based: usize) -> String {
    let clean: String = text
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .collect::<String>()
        .split_whitespace()
        .next()
        .unwrap_or("MIX")
        .chars()
        .take(7)
        .collect::<String>()
        .to_uppercase();
    let tag = if clean.is_empty() { "MIX" } else { &clean };
    format!("{tag} · {idx_1_based:02}")
}

pub(super) fn monogram_for_track(track: &Track, idx_1_based: usize) -> String {
    let artist = track
        .artists
        .split(',')
        .next()
        .map(str::trim)
        .unwrap_or("MIX");
    monogram_for_text(artist, idx_1_based)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_home_mixes_refresh(
    api: SpotifyWebApi,
    session_opt: Option<Session>,
    cache: SharedCache,
    covers_dir: PathBuf,
    http: Client,
    sem: Arc<Semaphore>,
    in_flight: Arc<StdMutex<HashSet<String>>>,
    in_flight_bpm: Arc<StdMutex<HashSet<String>>>,
    event_tx: EventSender<CoreEvent>,
    home_gen: Arc<AtomicU64>,
    randomize_seeds: bool,
) {
    let my_gen = home_gen.fetch_add(1, Ordering::Relaxed) + 1;

    tokio::spawn(async move {
        let mut seen_artists = HashSet::new();
        let mut seeds: Vec<SeedSpec> = Vec::with_capacity(14);

        // 1. Gather Top Track seeds across short_term, medium_term, and long_term ranges
        let (mut top_candidates, used_top_scope) = match api.top_tracks_with_range(35, "short_term").await {
            Ok(short) if !short.is_empty() => {
                let medium = api.top_tracks_with_range(35, "medium_term").await.unwrap_or_default();
                let mut merged = short;
                let mut seen_uris: HashSet<String> = merged.iter().map(|t| t.uri.clone()).collect();
                for t in medium {
                    if seen_uris.insert(t.uri.clone()) {
                        merged.push(t);
                    }
                }
                (merged, true)
            }
            _ => match api.top_tracks(40).await {
                Ok(list) if !list.is_empty() => (list, true),
                _ => match api.liked_songs_page(40, 0).await {
                    Ok((liked, _, _)) => (liked, false),
                    Err(_) => (Vec::new(), false),
                },
            },
        };
        let long_term_tracks = if used_top_scope {
            api.top_tracks_with_range(25, "long_term")
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if randomize_seeds {
            let mut rng = rand::thread_rng();
            top_candidates.shuffle(&mut rng);
        }

        for t in &top_candidates {
            if seeds.len() >= 5 {
                break;
            }
            let key = primary_artist_key(t);
            if !key.is_empty() && seen_artists.insert(key) {
                let rank = seeds.len() + 1;
                seeds.push(SeedSpec {
                    kind: SeedKind::Track(t.clone()),
                    seed_badge: if used_top_scope {
                        format!("● Top #{rank}")
                    } else {
                        format!("● Library #{rank}")
                    },
                    tag_label: format!("TOP MIX · {rank:02}"),
                    monogram: monogram_for_track(t, rank),
                    source: HomeMixSource::TopTrack,
                });
            }
        }

        // 2. Gather Top Artists across short_term, medium_term, and long_term for Artist Radio,
        //    genre harvesting, and Related Artists discovery graph traversal.
        let mut artist_candidates = api.top_artists(50).await.unwrap_or_default();
        let medium_artists = api
            .top_artists_with_range(50, "medium_term")
            .await
            .unwrap_or_default();
        let long_artists = api
            .top_artists_with_range(30, "long_term")
            .await
            .unwrap_or_default();
        let mut genre_pairs: Vec<(String, Vec<String>)> = Vec::new();
        let mut all_top_artist_ids: Vec<String> = Vec::new();
        let mut seen_artist_ids: HashSet<String> = HashSet::new();
        for a in artist_candidates
            .iter()
            .chain(medium_artists.iter())
            .chain(long_artists.iter())
        {
            if seen_artist_ids.insert(a.id.clone()) {
                all_top_artist_ids.push(a.id.clone());
            }
            if !a.genres.is_empty() {
                genre_pairs.push((a.name.trim().to_lowercase(), a.genres.clone()));
            }
        }
        if !genre_pairs.is_empty() {
            let synced_clusters = if let Ok(mut guard) = cache.lock() {
                if let Some(ref mut c) = *guard {
                    let _ = c.upsert_artist_genres(&genre_pairs, unix_now());
                    Some(load_rec_data_from_cache(c).resolved_artist_clusters(unix_now()))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(artist_genres) = synced_clusters {
                if !artist_genres.is_empty() {
                    let _ = event_tx
                        .send(CoreEvent::TrackMetadataSynced {
                            track_bpms: Vec::new(),
                            track_keys: Vec::new(),
                            artist_genres,
                        })
                        .await;
                }
            }
        }
        if randomize_seeds {
            let mut rng = rand::thread_rng();
            artist_candidates.shuffle(&mut rng);
        }
        let mut artist_count = 0usize;
        for a in &artist_candidates {
            if artist_count >= 4 {
                break;
            }
            let key = a.name.trim().to_lowercase();
            if !key.is_empty() && seen_artists.insert(key) {
                artist_count += 1;
                seeds.push(SeedSpec {
                    kind: SeedKind::Artist(a.clone()),
                    seed_badge: format!("★ Artist #{artist_count}"),
                    tag_label: "ARTIST RADIO".to_string(),
                    monogram: monogram_for_text(&a.name, artist_count),
                    source: HomeMixSource::TopArtist,
                });
            }
        }

        // 3. Gather up to 4 Recently Played seeds from distinct artists
        let mut recent_candidates = api.recently_played(40).await.unwrap_or_default();
        if randomize_seeds {
            let mut rng = rand::thread_rng();
            recent_candidates.shuffle(&mut rng);
        }
        let mut recent_count = 0usize;
        for t in recent_candidates.iter().chain(top_candidates.iter()) {
            if recent_count >= 4 {
                break;
            }
            let key = primary_artist_key(t);
            if !key.is_empty() && seen_artists.insert(key) {
                recent_count += 1;
                let global_idx = seeds.len() + 1;
                seeds.push(SeedSpec {
                    kind: SeedKind::Track(t.clone()),
                    seed_badge: format!("↺ Recent #{recent_count}"),
                    tag_label: "RECENT MIX".to_string(),
                    monogram: monogram_for_track(t, global_idx),
                    source: HomeMixSource::RecentTrack,
                });
            }
        }

        if seeds.is_empty() || home_gen.load(Ordering::Relaxed) != my_gen {
            return;
        }

        // Resolve all seeds with bounded concurrency (4 in parallel)
        let resolve_sem = Arc::new(Semaphore::new(4));
        let mut handles = Vec::with_capacity(seeds.len());

        for (order_idx, spec) in seeds.into_iter().enumerate() {
            let sess = session_opt.clone();
            let api_c = api.clone();
            let r_sem = resolve_sem.clone();

            handles.push(tokio::spawn(async move {
                let _permit = r_sem.acquire().await.ok();
                match spec.kind {
                    SeedKind::Track(track) => {
                        if let Some(ref s) = sess {
                            if let Some(mix) = resolve_radio_mix_via_librespot(
                                s,
                                &track,
                                spec.seed_badge.clone(),
                                spec.tag_label.clone(),
                                spec.monogram.clone(),
                                spec.source,
                            )
                            .await
                            {
                                return (order_idx, Some(mix));
                            }
                        }
                        let primary_artist = track
                            .artists
                            .split(',')
                            .next()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&track.name);
                        let query = format!("{primary_artist} Mix");
                        if let Some(pl) = api_c.search_first_playlist(&query).await {
                            let mix = HomeMix {
                                playlist_uri: format!("spotify:playlist:{}", pl.id),
                                playlist_id: pl.id,
                                title: pl.name,
                                subtitle: format!("Seed: {primary_artist} · {}", track.name),
                                seed_badge: spec.seed_badge,
                                tag_label: spec.tag_label,
                                monogram: spec.monogram,
                                track_count: pl.track_count.max(20),
                                cover_url: pl.cover_url.or(track.cover_url),
                                source: spec.source,
                            };
                            return (order_idx, Some(mix));
                        }
                    }
                    SeedKind::Artist(artist) => {
                        if let Some(ref s) = sess {
                            if let Some(mix) = resolve_artist_radio_via_librespot(
                                s,
                                &artist,
                                spec.seed_badge.clone(),
                                spec.tag_label.clone(),
                                spec.monogram.clone(),
                            )
                            .await
                            {
                                return (order_idx, Some(mix));
                            }
                        }
                        let query = format!("{} Radio", artist.name);
                        if let Some(pl) = api_c.search_first_playlist(&query).await {
                            let mix = HomeMix {
                                playlist_uri: format!("spotify:playlist:{}", pl.id),
                                playlist_id: pl.id,
                                title: pl.name,
                                subtitle: format!("Artist Radio · {}", artist.name),
                                seed_badge: spec.seed_badge,
                                tag_label: spec.tag_label,
                                monogram: spec.monogram,
                                track_count: pl.track_count.max(20),
                                cover_url: pl.cover_url.or(artist.image_url),
                                source: HomeMixSource::TopArtist,
                            };
                            return (order_idx, Some(mix));
                        }
                    }
                }
                (order_idx, None)
            }));
        }

        let mut resolved = Vec::with_capacity(handles.len());
        for h in handles {
            if let Ok(pair) = h.await {
                resolved.push(pair);
            }
        }
        resolved.sort_by_key(|(idx, _)| *idx);

        if home_gen.load(Ordering::Relaxed) != my_gen {
            return;
        }

        let mut seen_playlists = HashSet::new();
        let mut mixes = Vec::new();
        for (_, maybe_mix) in resolved {
            if let Some(mix) = maybe_mix {
                if seen_playlists.insert(mix.playlist_id.clone()) {
                    mixes.push(mix);
                }
            }
        }

        if mixes.is_empty() {
            return;
        }

        let updated_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        if home_gen.load(Ordering::Relaxed) != my_gen {
            return;
        }

        if let Ok(mut guard) = cache.lock() {
            if let Some(ref mut c) = *guard {
                let _ = c.save_home_mixes(&mixes, updated_at);
                if !top_candidates.is_empty() {
                    let top_to_save: Vec<Track> = top_candidates.iter().take(50).cloned().collect();
                    let _ = c.save_tracks("top", &top_to_save);
                }
            }
        }

        // Deep multi-source background hydration of `rec_candidates`:
        //   (1) Up to 6 resolved Home radio playlists (~35 tracks each)
        //   (2) Spotify Related Artists graph walk (8 seed artists -> up to 20 brand-new artists x 3 tracks)
        //   (3) Native `/context-resolve/v1/autoplay` from rotated recent + long-term + liked seeds
        if let Some(ref sess) = session_opt {
            let mut radio_mix_ids: Vec<(String, String)> = mixes
                .iter()
                .map(|m| (m.playlist_id.clone(), m.playlist_uri.clone()))
                .collect();
            let mut graph_artist_ids = all_top_artist_ids;
            let mut autoplay_seeds: Vec<Track> = Vec::new();
            let (known_artist_keys, recent_played_uris, random_liked_seed) =
                if let Ok(guard) = cache.lock() {
                    if let Some(ref c) = *guard {
                        let rec = load_rec_data_from_cache(c);
                        let mut known = HashSet::new();
                        for t in rec
                            .liked_tracks
                            .iter()
                            .chain(rec.top_tracks.iter())
                            .chain(rec.recent_tracks.iter())
                            .chain(rec.history.iter().map(|h| &h.track))
                        {
                            let k = primary_artist_key(t);
                            if !k.is_empty() {
                                known.insert(k);
                            }
                        }
                        let recent_uris: Vec<String> = rec
                            .history
                            .iter()
                            .take(40)
                            .map(|h| h.track.uri.clone())
                            .collect();
                        let mut liked_pool = rec.liked_tracks;
                        let liked_pick = if liked_pool.is_empty() {
                            None
                        } else {
                            let mut rng = rand::thread_rng();
                            liked_pool.shuffle(&mut rng);
                            liked_pool.into_iter().next()
                        };
                        (known, recent_uris, liked_pick)
                    } else {
                        (HashSet::new(), Vec::new(), None)
                    }
                } else {
                    (HashSet::new(), Vec::new(), None)
                };

            {
                let mut rng = rand::thread_rng();
                radio_mix_ids.shuffle(&mut rng);
                graph_artist_ids.shuffle(&mut rng);
                if let Some(t) = recent_candidates.choose(&mut rng).cloned() {
                    autoplay_seeds.push(t);
                }
                if let Some(t) = long_term_tracks
                    .choose(&mut rng)
                    .or_else(|| top_candidates.choose(&mut rng))
                    .cloned()
                {
                    autoplay_seeds.push(t);
                }
            }
            if let Some(t) = random_liked_seed {
                autoplay_seeds.push(t);
            }

            let radio_mix_ids: Vec<(String, String)> = radio_mix_ids.into_iter().take(6).collect();
            let graph_artist_ids: Vec<String> = graph_artist_ids.into_iter().take(8).collect();
            let sess_clone = sess.clone();
            let cache_clone = cache.clone();
            let http_clone = http.clone();
            let in_flight_bpm_clone = in_flight_bpm.clone();
            let event_tx_clone = event_tx.clone();
            let home_gen_c = home_gen.clone();
            let resolved_mixes_clone = mixes.clone();

            tokio::spawn(async move {
                let mut newly_hydrated: Vec<Track> = Vec::new();
                let mut seen_new_uris: HashSet<String> = HashSet::new();

                // (1) Deeper pull from already-resolved Home radio playlists (up to 6 x 35 tracks)
                for (pl_id, pl_uri) in radio_mix_ids {
                    if home_gen_c.load(Ordering::Relaxed) != my_gen {
                        return;
                    }
                    let tracks =
                        fetch_radio_playlist_tracks_via_librespot(&sess_clone, &pl_id, 35).await;
                    if home_gen_c.load(Ordering::Relaxed) != my_gen {
                        return;
                    }
                    if !tracks.is_empty() {
                        if let Ok(mut guard) = cache_clone.lock() {
                            if let Some(ref mut c) = *guard {
                                let _ = c.save_rec_candidates(
                                    &pl_uri,
                                    "spclient_radio",
                                    &tracks,
                                    unix_now(),
                                );
                            }
                        }
                        for t in tracks {
                            if seen_new_uris.insert(t.uri.clone()) {
                                newly_hydrated.push(t);
                            }
                        }
                    }
                }

                // (2) Related Artists graph traversal -> genuinely new artists in user's taste graph
                if !graph_artist_ids.is_empty() && home_gen_c.load(Ordering::Relaxed) == my_gen {
                    let related_tracks = fetch_related_artist_tracks_via_librespot(
                        &sess_clone,
                        &graph_artist_ids,
                        &known_artist_keys,
                        20,
                        3,
                    )
                    .await;
                    if home_gen_c.load(Ordering::Relaxed) != my_gen {
                        return;
                    }
                    if !related_tracks.is_empty() {
                        let mut by_seed: HashMap<String, Vec<Track>> = HashMap::new();
                        for (t, seed_uri) in related_tracks {
                            if seen_new_uris.insert(t.uri.clone()) {
                                newly_hydrated.push(t.clone());
                            }
                            by_seed.entry(seed_uri).or_default().push(t);
                        }
                        let now_s = unix_now();
                        if let Ok(mut guard) = cache_clone.lock() {
                            if let Some(ref mut c) = *guard {
                                for (seed_uri, tracks) in by_seed {
                                    let _ = c.save_rec_candidates(
                                        &seed_uri,
                                        "related_artist",
                                        &tracks,
                                        now_s,
                                    );
                                }
                            }
                        }
                    }
                }

                // (3) Native Spotify Autoplay continuation seeds (explicitly avoids recent_played_uris)
                for seed in autoplay_seeds {
                    if home_gen_c.load(Ordering::Relaxed) != my_gen {
                        return;
                    }
                    let tracks = fetch_autoplay_tracks_via_librespot(
                        &sess_clone,
                        &seed.uri,
                        &recent_played_uris,
                        25,
                    )
                    .await;
                    if home_gen_c.load(Ordering::Relaxed) != my_gen {
                        return;
                    }
                    if !tracks.is_empty() {
                        if let Ok(mut guard) = cache_clone.lock() {
                            if let Some(ref mut c) = *guard {
                                let _ = c.save_rec_candidates(
                                    &seed.uri,
                                    "autoplay_context",
                                    &tracks,
                                    unix_now(),
                                );
                            }
                        }
                        for t in tracks {
                            if seen_new_uris.insert(t.uri.clone()) {
                                newly_hydrated.push(t);
                            }
                        }
                    }
                }

                if newly_hydrated.is_empty() || home_gen_c.load(Ordering::Relaxed) != my_gen {
                    return;
                }

                // Enrich genres & BPM for freshly discovered candidates so Mood/Discover rank them accurately
                spawn_artist_genre_enrichment(
                    cache_clone.clone(),
                    http_clone.clone(),
                    event_tx_clone.clone(),
                    45,
                );
                spawn_bpm_enrichment(
                    newly_hydrated.into_iter().take(120).collect(),
                    cache_clone.clone(),
                    http_clone,
                    in_flight_bpm_clone,
                    event_tx_clone.clone(),
                    false,
                );

                // Refresh Home virtual mix subtitles (e.g. updated fresh discovery count)
                let refreshed_mixes = if let Ok(guard) = cache_clone.lock() {
                    guard.as_ref().map(|c| {
                        let mut m = load_rec_data_from_cache(c)
                            .build_virtual_mixes(updated_at, None, None);
                        m.extend(resolved_mixes_clone);
                        m
                    })
                } else {
                    None
                };
                if let Some(all_mixes) = refreshed_mixes {
                    let _ = event_tx_clone
                        .send(CoreEvent::HomeMixesLoaded {
                            mixes: all_mixes,
                            updated_at,
                        })
                        .await;
                }
            });
        }

        let mut all_mixes = if let Ok(guard) = cache.lock() {
            guard
                .as_ref()
                .map(|c| load_rec_data_from_cache(c).build_virtual_mixes(updated_at, None, None))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        all_mixes.extend(mixes);

        let urls: Vec<String> = all_mixes.iter().filter_map(|m| m.cover_url.clone()).collect();
        spawn_cover_prefetch(
            urls,
            covers_dir,
            http.clone(),
            sem,
            in_flight,
            event_tx.clone(),
        );

        let _ = event_tx
            .send(CoreEvent::HomeMixesLoaded {
                mixes: all_mixes,
                updated_at,
            })
            .await;

        // Enrich any newly discovered artists from refreshed Home mixes
        spawn_artist_genre_enrichment(cache.clone(), http.clone(), event_tx.clone(), 30);
    });
}

/// Fetches primary genre tags for uncached artists via public iTunes Search API (no API key needed),
/// persists them permanently into SQLite `artist_genres`, and streams `TrackMetadataSynced` to UI.
pub(super) fn spawn_artist_genre_enrichment(
    cache: SharedCache,
    http: Client,
    event_tx: EventSender<CoreEvent>,
    max_artists: usize,
) {
    tokio::spawn(async move {
        static IN_FLIGHT_GENRES: std::sync::OnceLock<Arc<StdMutex<HashSet<String>>>> =
            std::sync::OnceLock::new();
        let in_flight = IN_FLIGHT_GENRES
            .get_or_init(|| Arc::new(StdMutex::new(HashSet::new())))
            .clone();

        let missing: Vec<(String, String)> = {
            let Ok(guard) = cache.lock() else {
                return;
            };
            let Some(ref c) = *guard else {
                return;
            };
            let rec = load_rec_data_from_cache(c);
            let mut seen: HashSet<String> = rec.artist_genres.keys().cloned().collect();
            let Ok(mut inflight_guard) = in_flight.lock() else {
                return;
            };
            let mut queue: Vec<(String, String)> = Vec::new();

            for t in rec
                .top_tracks
                .iter()
                .chain(rec.liked_tracks.iter())
                .chain(rec.recent_tracks.iter())
                .chain(rec.candidates.iter().map(|(t, _, _)| t))
            {
                let display = t
                    .artists
                    .split(',')
                    .next()
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let key = display.to_lowercase();
                if key.len() >= 2 && seen.insert(key.clone()) && inflight_guard.insert(key.clone()) {
                    queue.push((key, display));
                    if queue.len() >= max_artists {
                        break;
                    }
                }
            }
            queue
        };

        if missing.is_empty() {
            return;
        }

        struct GenreInFlightGuard {
            set: Arc<StdMutex<HashSet<String>>>,
            keys: Vec<String>,
        }
        impl Drop for GenreInFlightGuard {
            fn drop(&mut self) {
                if let Ok(mut guard) = self.set.lock() {
                    for key in &self.keys {
                        guard.remove(key);
                    }
                }
            }
        }
        let _inflight_guard = GenreInFlightGuard {
            set: in_flight,
            keys: missing.iter().map(|(k, _)| k.clone()).collect(),
        };

        let mut pending_batch: Vec<(String, Vec<String>)> = Vec::new();
        for (idx, (artist_key, display_name)) in missing.into_iter().enumerate() {
            let encoded =
                url::form_urlencoded::byte_serialize(display_name.as_bytes()).collect::<String>();
            let url = format!(
                "https://itunes.apple.com/search?term={encoded}&entity=musicArtist&limit=3"
            );
            if let Ok(resp) = http
                .get(&url)
                .timeout(Duration::from_secs(4))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        if let Some(results) = val.get("results").and_then(|v| v.as_array()) {
                            let best = results
                                .iter()
                                .find(|r| {
                                    r.get("artistName")
                                        .and_then(|v| v.as_str())
                                        .map(|n| n.trim().to_lowercase() == artist_key)
                                        .unwrap_or(false)
                                })
                                .or_else(|| results.first());

                            if let Some(genre) = best
                                .and_then(|r| r.get("primaryGenreName"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.trim().to_lowercase())
                                .filter(|s| !s.is_empty())
                            {
                                pending_batch.push((artist_key, vec![genre]));
                            }
                        }
                    }
                }
            }

            // Flush every 4 discovered artists so tags appear live in UI within seconds
            if pending_batch.len() >= 4 || (idx > 0 && idx % 10 == 0 && !pending_batch.is_empty()) {
                let batch = std::mem::take(&mut pending_batch);
                let synced = if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let _ = c.upsert_artist_genres(&batch, unix_now());
                        Some(load_rec_data_from_cache(c).resolved_artist_clusters(unix_now()))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(artist_genres) = synced {
                    let _ = event_tx
                        .send(CoreEvent::TrackMetadataSynced {
                            track_bpms: Vec::new(),
                            track_keys: Vec::new(),
                            artist_genres,
                        })
                        .await;
                }
            }

            tokio::time::sleep(Duration::from_millis(220)).await;
        }

        if !pending_batch.is_empty() {
            let synced = if let Ok(mut guard) = cache.lock() {
                if let Some(ref mut c) = *guard {
                    let _ = c.upsert_artist_genres(&pending_batch, unix_now());
                    Some(load_rec_data_from_cache(c).resolved_artist_clusters(unix_now()))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(artist_genres) = synced {
                let _ = event_tx
                    .send(CoreEvent::TrackMetadataSynced {
                        track_bpms: Vec::new(),
                        track_keys: Vec::new(),
                        artist_genres,
                    })
                    .await;
            }
        }
    });
}

pub(super) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Returns a stable daily snapshot for any `rec:*` virtual playlist so its tracklist does not
/// drift after every played song. Regenerates when `force_regenerate` is true, when the day
/// bucket rolls over, or when no snapshot exists yet. Newly disliked tracks and muted artists
/// are filtered out cleanly without scrambling the rest of the list.
#[allow(clippy::too_many_arguments)]
pub(super) fn get_or_generate_virtual_playlist(
    cache: &SharedCache,
    playlist_id: &str,
    now_s: i64,
    current_track: Option<&Track>,
    current_vibe: Option<(u16, f32)>,
    count: usize,
    force_regenerate: bool,
    rotation_salt: u64,
) -> Vec<Track> {
    let day_bucket = now_s / 86_400;
    let salt_prefix = format!("v2:{rotation_salt}:");
    let Ok(mut guard) = cache.lock() else {
        return Vec::new();
    };
    let Some(ref mut c) = *guard else {
        return Vec::new();
    };

    if !force_regenerate {
        if let Ok(Some((cached_tracks, seed_tag))) =
            c.load_rec_playlist_snapshot(playlist_id, day_bucket)
        {
            if seed_tag.starts_with(&salt_prefix) {
                let feedback = c.load_feedback().unwrap_or_default();
                let mut disliked: HashSet<String> = HashSet::new();
                let mut muted: HashSet<String> = HashSet::new();
                for fb in feedback {
                    match fb.kind {
                        FeedbackKind::Dislike => {
                            disliked.insert(fb.target_uri);
                        }
                        FeedbackKind::MuteArtist => {
                            muted.insert(fb.target_uri.to_lowercase());
                            muted.insert(fb.label.trim().to_lowercase());
                        }
                    }
                }
                let filtered: Vec<Track> = cached_tracks
                    .into_iter()
                    .filter(|t| {
                        !disliked.contains(&t.uri) && !muted.contains(&rec_artist_key(&t.artists))
                    })
                    .collect();
                if !filtered.is_empty() {
                    return filtered;
                }
            }
        }
    }

    let generated = load_rec_data_from_cache(c).generate_virtual_playlist_with_salt(
        playlist_id,
        now_s,
        current_track,
        current_vibe,
        count,
        rotation_salt,
    );
    if !generated.is_empty() {
        let seed_uri = format!(
            "{salt_prefix}{}",
            current_track.map(|t| t.uri.as_str()).unwrap_or("")
        );
        let _ = c.save_rec_playlist_snapshot(playlist_id, day_bucket, &seed_uri, &generated, now_s);
    }
    generated
}

fn spotify_track_id_from_uri(uri: &str) -> Option<&str> {
    let id = uri.strip_prefix("spotify:track:")?;
    if id.len() >= 10 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        Some(id)
    } else {
        None
    }
}

/// Background BPM, energy & musical key enricher:
/// 1. ReccoBeats Public API (`GET /v1/audio-features?ids=...`) — batch lookup by Spotify Track ID
///    (returns tempo, energy, key `0..=11`, mode `0|1` in one call).
/// 2. Deezer Public API (`GET /search` -> `GET /track/{id}`) — fallback for tracks missing BPM in ReccoBeats.
/// Results are stored permanently in SQLite `track_audio_profile` with `sample_count = 10_000`
/// so noisy passive PCM estimation never overwrites verified BPM/key values.
pub(super) fn spawn_bpm_enrichment(
    tracks: Vec<Track>,
    cache: SharedCache,
    http: Client,
    in_flight: Arc<StdMutex<HashSet<String>>>,
    event_tx: EventSender<CoreEvent>,
    invalidate_mood_snapshots: bool,
) {
    tokio::spawn(async move {
        static RECCOBEATS_KEY_CHECKED: std::sync::OnceLock<StdMutex<HashSet<String>>> =
            std::sync::OnceLock::new();
        let checked_keys = RECCOBEATS_KEY_CHECKED.get_or_init(|| StdMutex::new(HashSet::new()));

        let (pending, existing_api_bpm): (Vec<(Track, String)>, HashSet<String>) = {
            let mut has_bpm: HashSet<String> = HashSet::new();
            let mut has_key: HashSet<String> = HashSet::new();
            if let Ok(guard) = cache.lock() {
                if let Some(profs) = guard.as_ref().and_then(|c| c.load_audio_profiles().ok()) {
                    for p in profs {
                        if p.sample_count >= MetadataCache::API_PROFILE_SAMPLE_COUNT
                            && p.bpm >= 40.0
                        {
                            has_bpm.insert(p.track_uri.clone());
                        }
                        if p.musical_key.is_some() {
                            has_key.insert(p.track_uri);
                        }
                    }
                }
            }

            let checked_snapshot: HashSet<String> = checked_keys
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();

            let Ok(mut inflight_guard) = in_flight.lock() else {
                return;
            };
            let mut out = Vec::new();
            for t in tracks {
                let Some(sp_id) = spotify_track_id_from_uri(&t.uri).map(str::to_string) else {
                    continue;
                };
                let needs_bpm = !has_bpm.contains(&t.uri);
                let needs_key = !has_key.contains(&t.uri) && !checked_snapshot.contains(&t.uri);
                if !needs_bpm && !needs_key {
                    continue;
                }
                if inflight_guard.insert(t.uri.clone()) {
                    out.push((t, sp_id));
                }
            }
            (out, has_bpm)
        };

        if pending.is_empty() {
            return;
        }

        struct InFlightBatchGuard {
            set: Arc<StdMutex<HashSet<String>>>,
            uris: Vec<String>,
        }
        impl Drop for InFlightBatchGuard {
            fn drop(&mut self) {
                if let Ok(mut guard) = self.set.lock() {
                    for uri in &self.uris {
                        guard.remove(uri);
                    }
                }
            }
        }
        let _inflight_guard = InFlightBatchGuard {
            set: in_flight,
            uris: pending.iter().map(|(t, _)| t.uri.clone()).collect(),
        };

        let mut resolved_bpm_uris: HashSet<String> = HashSet::new();

        // 1. Batch lookup via ReccoBeats API (up to 40 Spotify track IDs per call)
        for chunk in pending.chunks(40) {
            let ids_param: String = chunk
                .iter()
                .map(|(_, id)| id.as_str())
                .collect::<Vec<_>>()
                .join(",");
            let url = format!("https://api.reccobeats.com/v1/audio-features?ids={ids_param}");
            let mut batch_bpms: Vec<(String, u16)> = Vec::new();
            let mut batch_keys: Vec<(String, MusicalKey)> = Vec::new();
            let mut batch_profiles: Vec<(String, f32, Option<f32>, Option<MusicalKey>)> =
                Vec::new();

            if let Ok(resp) = http
                .get(&url)
                .timeout(Duration::from_secs(8))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(mut guard) = checked_keys.lock() {
                        for (t, _) in chunk {
                            guard.insert(t.uri.clone());
                        }
                    }
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        if let Some(items) = val.get("content").and_then(|v| v.as_array()) {
                            for item in items {
                                let Some(href) = item.get("href").and_then(|v| v.as_str()) else {
                                    continue;
                                };
                                let sp_id = href
                                    .rsplit('/')
                                    .next()
                                    .unwrap_or("")
                                    .split('?')
                                    .next()
                                    .unwrap_or("");
                                if sp_id.is_empty() {
                                    continue;
                                }
                                let tempo = item
                                    .get("tempo")
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0) as f32;
                                let valid_tempo = (40.0..=240.0).contains(&tempo);
                                let musical_key = match (
                                    item.get("key").and_then(|v| v.as_i64()),
                                    item.get("mode").and_then(|v| v.as_i64()),
                                ) {
                                    (Some(k), Some(m)) => MusicalKey::from_reccobeats(k, m),
                                    _ => None,
                                };
                                if !valid_tempo && musical_key.is_none() {
                                    continue;
                                }
                                let energy = item
                                    .get("energy")
                                    .and_then(|v| v.as_f64())
                                    .map(|e| (e as f32).clamp(0.05, 1.0));
                                let uri = format!("spotify:track:{sp_id}");
                                if valid_tempo {
                                    resolved_bpm_uris.insert(uri.clone());
                                    batch_bpms.push((uri.clone(), tempo.round() as u16));
                                }
                                if let Some(mk) = musical_key {
                                    batch_keys.push((uri.clone(), mk));
                                }
                                batch_profiles.push((
                                    uri,
                                    if valid_tempo { tempo } else { 0.0 },
                                    energy,
                                    musical_key,
                                ));
                            }
                        }
                    }
                }
            }

            if !batch_profiles.is_empty() {
                let now_s = unix_now();
                if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        for (uri, tempo, energy, mk) in &batch_profiles {
                            let _ = c.upsert_api_audio_profile(uri, *tempo, *energy, *mk, now_s);
                        }
                    }
                }
                if !batch_bpms.is_empty() || !batch_keys.is_empty() {
                    let _ = event_tx
                        .send(CoreEvent::TrackMetadataSynced {
                            track_bpms: batch_bpms,
                            track_keys: batch_keys,
                            artist_genres: Vec::new(),
                        })
                        .await;
                }
            }
        }

        // 2. Fallback via Deezer Public API ONLY for tracks still missing BPM (Deezer has no keys)
        let missing_for_deezer: Vec<&Track> = pending
            .iter()
            .filter(|(t, _)| {
                !existing_api_bpm.contains(&t.uri) && !resolved_bpm_uris.contains(&t.uri)
            })
            .map(|(t, _)| t)
            .take(12)
            .collect();

        let mut dz_bpms: Vec<(String, u16)> = Vec::new();
        for track in missing_for_deezer {
            let artist = track
                .artists
                .split(',')
                .next()
                .map(str::trim)
                .unwrap_or("");
            if artist.is_empty() || track.name.trim().is_empty() {
                continue;
            }
            let query = format!("{artist} {}", track.name.trim());
            let encoded =
                url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
            let search_url = format!("https://api.deezer.com/search?q={encoded}&limit=3");

            let dz_id: Option<u64> = if let Ok(resp) = http
                .get(&search_url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
            {
                if resp.status().is_success() {
                    resp.json::<serde_json::Value>()
                        .await
                        .ok()
                        .and_then(|v| {
                            v.get("data")
                                .and_then(|d| d.as_array())
                                .and_then(|arr| arr.first())
                                .and_then(|first| first.get("id"))
                                .and_then(|id| id.as_u64())
                        })
                } else {
                    None
                }
            } else {
                None
            };

            if let Some(id) = dz_id {
                let track_url = format!("https://api.deezer.com/track/{id}");
                if let Ok(resp) = http
                    .get(&track_url)
                    .timeout(Duration::from_secs(5))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(val) = resp.json::<serde_json::Value>().await {
                            let bpm = val
                                .get("bpm")
                                .and_then(|v| v.as_f64())
                                .unwrap_or(0.0) as f32;
                            if (40.0..=240.0).contains(&bpm) {
                                let now_s = unix_now();
                                if let Ok(mut guard) = cache.lock() {
                                    if let Some(ref mut c) = *guard {
                                        let _ = c.upsert_api_audio_profile(
                                            &track.uri, bpm, None, None, now_s,
                                        );
                                    }
                                }
                                resolved_bpm_uris.insert(track.uri.clone());
                                dz_bpms.push((track.uri.clone(), bpm.round() as u16));
                                if dz_bpms.len() >= 4 {
                                    let flush = std::mem::take(&mut dz_bpms);
                                    let _ = event_tx
                                        .send(CoreEvent::TrackMetadataSynced {
                                            track_bpms: flush,
                                            track_keys: Vec::new(),
                                            artist_genres: Vec::new(),
                                        })
                                        .await;
                                }
                            }
                        }
                    }
                }
            }

            tokio::time::sleep(Duration::from_millis(140)).await;
        }

        if !dz_bpms.is_empty() {
            let _ = event_tx
                .send(CoreEvent::TrackMetadataSynced {
                    track_bpms: dz_bpms,
                    track_keys: Vec::new(),
                    artist_genres: Vec::new(),
                })
                .await;
        }

        // If startup enrichment populated fresh API BPMs, clear stale mood snapshots so
        // Chill / Energy / Focus / Night pick tracks strictly within their true BPM ranges.
        if invalidate_mood_snapshots && !resolved_bpm_uris.is_empty() {
            if let Ok(mut guard) = cache.lock() {
                if let Some(ref mut c) = *guard {
                    for mood in MoodPreset::ALL {
                        let _ = c.clear_rec_playlist_snapshots(Some(&mood.playlist_id()));
                    }
                }
            }
        }
    });
}
