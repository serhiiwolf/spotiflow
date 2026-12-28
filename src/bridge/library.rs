use super::SharedCache;
use crate::models::{CoreEvent, Track};
use crate::spotify::api::{PlaylistPageOutcome, SpotifyWebApi};
use crate::spotify::player::fetch_playlist_via_librespot;
use async_channel::Sender as EventSender;
use librespot::core::session::Session;
use reqwest::Client;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::Semaphore;
use tracing::{info, warn};

const MAX_CACHED_COVER_FILES: usize = 280;
const MAX_INITIAL_TRACK_CAPACITY: usize = 10_000;

pub(super) fn spawn_playlists_refresh(
    api: SpotifyWebApi,
    cache: SharedCache,
    covers_dir: PathBuf,
    http: Client,
    sem: Arc<Semaphore>,
    in_flight: Arc<StdMutex<HashSet<String>>>,
    event_tx: EventSender<CoreEvent>,
    playlists_gen: Arc<AtomicU64>,
) {
    let my_gen = playlists_gen.fetch_add(1, Ordering::Relaxed) + 1;
    tokio::spawn(async move {
        match api.playlists().await {
            Ok(playlists) => {
                if playlists_gen.load(Ordering::Relaxed) != my_gen {
                    return;
                }
                if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let _ = c.save_playlists(&playlists);
                    }
                }
                let urls: Vec<String> = playlists
                    .iter()
                    .filter_map(|p| p.cover_url.clone())
                    .collect();
                spawn_cover_prefetch(
            urls,
            covers_dir,
            http.clone(),
            sem,
            in_flight,
            event_tx.clone(),
        );
                let _ = event_tx.send(CoreEvent::PlaylistsLoaded(playlists)).await;
            }
            Err(e) => {
                if playlists_gen.load(Ordering::Relaxed) != my_gen {
                    return;
                }
                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
            }
        }
    });
}

pub(super) fn spawn_cover_prefetch(
    urls: Vec<String>,
    covers_dir: PathBuf,
    http: Client,
    sem: Arc<Semaphore>,
    in_flight: Arc<StdMutex<HashSet<String>>>,
    event_tx: EventSender<CoreEvent>,
) {
    if urls.is_empty() {
        return;
    }

    tokio::spawn(async move {
        let mut immediate = Vec::new();
        let mut to_download = Vec::new();

        for url in urls {
            if url.is_empty() {
                continue;
            }
            let file_path = cover_path_for_url(&covers_dir, &url);
            if file_path.exists() {
                immediate.push((url, file_path));
                continue;
            }
            if let Ok(mut guard) = in_flight.lock() {
                if guard.insert(url.clone()) {
                    to_download.push((url, file_path));
                }
            }
        }

        if !immediate.is_empty() {
            let _ = event_tx.send(CoreEvent::CoversCached(immediate)).await;
        }

        if to_download.is_empty() {
            return;
        }

        let mut handles = Vec::with_capacity(to_download.len());
        for (url, path) in to_download {
            let http_c = http.clone();
            let sem_c = sem.clone();
            let inflight_c = in_flight.clone();
            let tx_c = event_tx.clone();
            handles.push(tokio::spawn(async move {
                struct InFlightGuard {
                    set: Arc<StdMutex<HashSet<String>>>,
                    key: String,
                }
                impl Drop for InFlightGuard {
                    fn drop(&mut self) {
                        if let Ok(mut guard) = self.set.lock() {
                            guard.remove(&self.key);
                        }
                    }
                }
                let _inflight_guard = InFlightGuard {
                    set: inflight_c,
                    key: url.clone(),
                };
                let _permit = sem_c.acquire().await.ok();
                if let Ok(resp) = http_c.get(&url).send().await {
                    if resp.status().is_success() {
                        if let Ok(bytes) = resp.bytes().await {
                            if crate::config::atomic_write(&path, &bytes).is_ok() {
                                let _ = tx_c
                                    .send(CoreEvent::CoversCached(vec![(url, path)]))
                                    .await;
                            }
                        }
                    }
                }
            }));
        }

        for h in handles {
            let _ = h.await;
        }

        prune_cover_disk_cache(&covers_dir);
    });
}

fn cover_path_for_url(dir: &Path, url: &str) -> PathBuf {
    let digest = Sha256::digest(url.as_bytes());
    let mut hex = String::with_capacity(24);
    for b in &digest[..12] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    dir.join(format!("{hex}.jpg"))
}

fn prune_cover_disk_cache(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = entries
        .filter_map(|e| {
            let entry = e.ok()?;
            let path = entry.path();
            let mtime = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((path, mtime))
        })
        .collect();

    if files.len() <= MAX_CACHED_COVER_FILES {
        return;
    }
    files.sort_by_key(|(_, t)| *t);
    let remove_count = files.len() - MAX_CACHED_COVER_FILES;
    for (path, _) in files.into_iter().take(remove_count) {
        let _ = std::fs::remove_file(path);
    }
}

pub(super) fn spawn_liked_pagination(
    api: SpotifyWebApi,
    cache: SharedCache,
    event_tx: EventSender<CoreEvent>,
    liked_gen: Arc<AtomicU64>,
) {
    let my_gen = liked_gen.fetch_add(1, Ordering::Relaxed) + 1;

    tokio::spawn(async move {
        let (first_batch, mut total, first_raw_count) = match api.liked_songs_page(50, 0).await {
            Ok(res) => res,
            Err(e) => {
                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                return;
            }
        };

        if liked_gen.load(Ordering::Relaxed) != my_gen {
            return;
        }

        let mut all_tracks = Vec::with_capacity(total.min(MAX_INITIAL_TRACK_CAPACITY));
        all_tracks.extend(first_batch.clone());

        let _ = event_tx
            .send(CoreEvent::LikedSongsLoaded {
                tracks: first_batch,
                total,
            })
            .await;

        let mut offset = first_raw_count;
        let mut complete = true;
        while offset < total && first_raw_count > 0 {
            if liked_gen.load(Ordering::Relaxed) != my_gen {
                return;
            }
            tokio::time::sleep(Duration::from_millis(35)).await;

            match api.liked_songs_page(50, offset).await {
                Ok((batch, new_total, raw_count)) => {
                    if raw_count == 0 {
                        complete = false;
                        break;
                    }
                    offset += raw_count;
                    total = new_total;
                    if !batch.is_empty() {
                        all_tracks.extend(batch.clone());
                    }
                    if liked_gen.load(Ordering::Relaxed) != my_gen {
                        return;
                    }
                    let _ = event_tx
                        .send(CoreEvent::LikedSongsAppended {
                            tracks: batch,
                            total: new_total,
                        })
                        .await;
                }
                Err(e) => {
                    warn!("Liked songs pagination stopped at offset {offset}: {e}");
                    complete = false;
                    break;
                }
            }
        }

        if complete && liked_gen.load(Ordering::Relaxed) == my_gen && !all_tracks.is_empty() {
            save_cached_tracks(&cache, "liked", &all_tracks);
        }
    });
}

pub(super) fn spawn_playlist_tracks_pagination(
    playlist_id: String,
    api_opt: Option<SpotifyWebApi>,
    session_opt: Option<Session>,
    cache: SharedCache,
    event_tx: EventSender<CoreEvent>,
    playlist_gen: Arc<AtomicU64>,
) {
    let my_gen = playlist_gen.fetch_add(1, Ordering::Relaxed) + 1;

    tokio::spawn(async move {
        let cache_key = format!("playlist:{playlist_id}");

        if let Some(ref api) = api_opt {
            match api.playlist_items_page(&playlist_id, 100, 0).await {
                Ok(PlaylistPageOutcome::Page {
                    tracks: first_batch,
                    mut total,
                    raw_count: first_raw_count,
                }) => {
                    if playlist_gen.load(Ordering::Relaxed) != my_gen {
                        return;
                    }
                    let mut all_tracks = Vec::with_capacity(total.min(MAX_INITIAL_TRACK_CAPACITY));
                    all_tracks.extend(first_batch.clone());

                    let _ = event_tx
                        .send(CoreEvent::PlaylistTracksLoaded {
                            playlist_id: playlist_id.clone(),
                            tracks: first_batch,
                            total,
                        })
                        .await;

                    let mut offset = first_raw_count;
                    let mut complete = true;
                    while offset < total && first_raw_count > 0 {
                        if playlist_gen.load(Ordering::Relaxed) != my_gen {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(35)).await;

                        match api.playlist_items_page(&playlist_id, 100, offset).await {
                            Ok(PlaylistPageOutcome::Page {
                                tracks: batch,
                                total: new_total,
                                raw_count,
                            }) => {
                                if raw_count == 0 {
                                    complete = false;
                                    break;
                                }
                                offset += raw_count;
                                total = new_total;
                                if !batch.is_empty() {
                                    all_tracks.extend(batch.clone());
                                }
                                if playlist_gen.load(Ordering::Relaxed) != my_gen {
                                    return;
                                }
                                let _ = event_tx
                                    .send(CoreEvent::PlaylistTracksAppended {
                                        playlist_id: playlist_id.clone(),
                                        tracks: batch,
                                        total: new_total,
                                    })
                                    .await;
                            }
                            _ => {
                                complete = false;
                                break;
                            }
                        }
                    }

                    if complete
                        && playlist_gen.load(Ordering::Relaxed) == my_gen
                        && !all_tracks.is_empty()
                    {
                        save_cached_tracks(&cache, &cache_key, &all_tracks);
                    }
                    return;
                }
                Ok(PlaylistPageOutcome::Restricted) => {
                    info!(
                        "Playlist {playlist_id} restricted in Web API Dev Mode (403/404); falling back to librespot / embed"
                    );
                }
                Err(e) => {
                    warn!("Web API playlist_items_page error for {playlist_id}: {e}");
                }
            }
        }

        if let Some(session) = session_opt {
            match fetch_playlist_via_librespot(
                session,
                &playlist_id,
                &event_tx,
                &playlist_gen,
                my_gen,
            )
            .await
            {
                Ok(tracks) if !tracks.is_empty() => {
                    if playlist_gen.load(Ordering::Relaxed) == my_gen {
                        save_cached_tracks(&cache, &cache_key, &tracks);
                        if playlist_id.starts_with("37i9d") {
                            if let Ok(mut guard) = cache.lock() {
                                if let Some(ref mut c) = *guard {
                                    let _ = c.save_rec_candidates(
                                        &format!("spotify:playlist:{playlist_id}"),
                                        "spotify_radio_playlist",
                                        &tracks,
                                        super::mixes::unix_now(),
                                    );
                                }
                            }
                        }
                    }
                    return;
                }
                Ok(_) => {}
                Err(e) => {
                    warn!("librespot playlist fallback failed for {playlist_id}: {e}");
                }
            }
        }

        if let Some(ref api) = api_opt {
            if let Ok(tracks) = api.fetch_embed_playlist_tracks(&playlist_id).await {
                if !tracks.is_empty() && playlist_gen.load(Ordering::Relaxed) == my_gen {
                    let total = tracks.len();
                    save_cached_tracks(&cache, &cache_key, &tracks);
                    let _ = event_tx
                        .send(CoreEvent::PlaylistTracksLoaded {
                            playlist_id,
                            tracks,
                            total,
                        })
                        .await;
                    return;
                }
            }
        }

        if playlist_gen.load(Ordering::Relaxed) == my_gen {
            let fallback = vec![Track {
                id: playlist_id.clone(),
                uri: format!("spotify:playlist:{playlist_id}"),
                name: "▶ Play Full Playlist (Spotify Connect)".to_string(),
                artists: "Connect built-in player to stream full tracklist".to_string(),
                album: "Spotify Playlist".to_string(),
                duration_ms: 0,
                cover_url: None,
            }];
            let _ = event_tx
                .send(CoreEvent::PlaylistTracksLoaded {
                    playlist_id,
                    tracks: fallback,
                    total: 1,
                })
                .await;
        }
    });
}

pub(super) fn save_cached_tracks(cache: &SharedCache, key: &str, tracks: &[Track]) {
    if let Ok(mut guard) = cache.lock() {
        if let Some(ref mut c) = *guard {
            let _ = c.save_tracks(key, tracks);
        }
    }
}
