use crate::models::{
    ArtistAlbum, ArtistProfile, ArtistSummary, CoreEvent, HomeMix, HomeMixSource, TopArtist, Track,
};
use anyhow::{anyhow, Result};
use async_channel::Sender;
use librespot::{
    core::{
        session::Session,
        spotify_id::SpotifyId,
        SpotifyUri,
    },
    metadata::{
        album::AlbumType,
        Album as LibrespotAlbum, Artist as LibrespotArtist, Episode as LibrespotEpisode, Metadata,
        Playlist as LibrespotPlaylist, Track as LibrespotTrack,
    },
    protocol::autoplay_context_request::AutoplayContextRequest,
};
use rand::seq::SliceRandom;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::task::JoinSet;

pub async fn resolve_radio_mix_via_librespot(
    session: &Session,
    seed: &Track,
    seed_badge: String,
    tag_label: String,
    monogram: String,
    source: HomeMixSource,
) -> Option<HomeMix> {
    let sp_id = SpotifyId::from_base62(&seed.id).ok()?;
    let sp_uri = if seed.uri.starts_with("spotify:episode:") {
        SpotifyUri::Episode { id: sp_id }
    } else {
        SpotifyUri::Track { id: sp_id }
    };
    let raw_bytes = session.spclient().get_radio_for_track(&sp_uri).await.ok()?;
    let raw_json = std::str::from_utf8(&raw_bytes).ok()?;
    let playlist_id = extract_first_playlist_id(raw_json)?;
    let playlist_uri = format!("spotify:playlist:{playlist_id}");

    let primary_artist = seed
        .artists
        .split(',')
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Spotify");
    let fallback_title = format!("{} Radio", seed.name);
    let fallback_subtitle = format!("Seed: {primary_artist} · {}", seed.name);

    let Ok(pl_sp_id) = SpotifyId::from_base62(&playlist_id) else {
        return Some(HomeMix {
            playlist_id,
            playlist_uri,
            title: fallback_title,
            subtitle: fallback_subtitle,
            seed_badge,
            tag_label,
            monogram,
            track_count: 50,
            cover_url: seed.cover_url.clone(),
            source,
        });
    };

    let pl_uri = SpotifyUri::Playlist {
        user: None,
        id: pl_sp_id,
    };

    if let Ok(pl) = LibrespotPlaylist::get(session, &pl_uri).await {
        let title = if pl.attributes.name.trim().is_empty() {
            fallback_title
        } else {
            pl.attributes.name.trim().to_string()
        };

        let cleaned_desc = strip_html_entities(&pl.attributes.description);
        let subtitle = if cleaned_desc.is_empty() {
            fallback_subtitle
        } else {
            format!("Seed: {primary_artist} · {cleaned_desc}")
        };

        let track_count = (pl.contents.items.len() as u32)
            .max(pl.length.max(0) as u32)
            .max(1);

        let cover_url = extract_playlist_cover_url(&pl).or_else(|| seed.cover_url.clone());

        return Some(HomeMix {
            playlist_id,
            playlist_uri,
            title,
            subtitle,
            seed_badge,
            tag_label,
            monogram,
            track_count,
            cover_url,
            source,
        });
    }

    Some(HomeMix {
        playlist_id,
        playlist_uri,
        title: fallback_title,
        subtitle: fallback_subtitle,
        seed_badge,
        tag_label,
        monogram,
        track_count: 50,
        cover_url: seed.cover_url.clone(),
        source,
    })
}

/// Resolves an official personalized Spotify Artist Radio playlist via `librespot` spclient
/// (`/inspiredby-mix/v2/seed_to_playlist/spotify:artist:...`).
pub async fn resolve_artist_radio_via_librespot(
    session: &Session,
    artist: &TopArtist,
    seed_badge: String,
    tag_label: String,
    monogram: String,
) -> Option<HomeMix> {
    let sp_id = SpotifyId::from_base62(&artist.id).ok()?;
    let sp_uri = SpotifyUri::Artist { id: sp_id };
    let raw_bytes = session.spclient().get_radio_for_track(&sp_uri).await.ok()?;
    let raw_json = std::str::from_utf8(&raw_bytes).ok()?;
    let playlist_id = extract_first_playlist_id(raw_json)?;
    let playlist_uri = format!("spotify:playlist:{playlist_id}");

    let fallback_title = format!("{} Radio", artist.name);
    let fallback_subtitle = format!("Artist Radio · {}", artist.name);

    if let Ok(pl_sp_id) = SpotifyId::from_base62(&playlist_id) {
        let pl_uri = SpotifyUri::Playlist {
            user: None,
            id: pl_sp_id,
        };
        if let Ok(pl) = LibrespotPlaylist::get(session, &pl_uri).await {
            let title = if pl.attributes.name.trim().is_empty() {
                fallback_title
            } else {
                pl.attributes.name.trim().to_string()
            };
            let cleaned_desc = strip_html_entities(&pl.attributes.description);
            let subtitle = if cleaned_desc.is_empty() {
                fallback_subtitle
            } else {
                cleaned_desc
            };
            let cover_url = extract_playlist_cover_url(&pl).or_else(|| artist.image_url.clone());
            let track_count = pl.contents.items.len() as u32;
            return Some(HomeMix {
                playlist_id,
                playlist_uri,
                title,
                subtitle,
                seed_badge,
                tag_label,
                monogram,
                track_count,
                cover_url,
                source: HomeMixSource::TopArtist,
            });
        }
    }

    Some(HomeMix {
        playlist_id,
        playlist_uri,
        title: fallback_title,
        subtitle: fallback_subtitle,
        seed_badge,
        tag_label,
        monogram,
        track_count: 50,
        cover_url: artist.image_url.clone(),
        source: HomeMixSource::TopArtist,
    })
}

/// Picks the best non-empty country top-tracks bucket (preferring `"US"` if present and non-empty,
/// otherwise the largest non-empty bucket).
pub(crate) fn select_country_top_tracks<T: Clone>(buckets: &[(String, Vec<T>)]) -> Vec<T> {
    if let Some((_, list)) = buckets
        .iter()
        .find(|(c, list)| c.eq_ignore_ascii_case("US") && !list.is_empty())
    {
        return list.clone();
    }
    buckets
        .iter()
        .filter(|(_, list)| !list.is_empty())
        .max_by_key(|(_, list)| list.len())
        .map(|(_, list)| list.clone())
        .unwrap_or_default()
}

/// Deduplicates artist albums by case-insensitive title and orders newest release year first.
pub(crate) fn dedup_and_sort_artist_albums(albums: Vec<ArtistAlbum>) -> Vec<ArtistAlbum> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for al in albums {
        let key = format!(
            "{}::{}",
            al.name.trim().to_lowercase(),
            al.album_type.trim().to_uppercase()
        );
        if !al.name.trim().is_empty() && seen.insert(key) {
            out.push(al);
        }
    }
    out.sort_by(|a, b| {
        let ya = a.release_year.parse::<u32>().unwrap_or(0);
        let yb = b.release_year.parse::<u32>().unwrap_or(0);
        yb.cmp(&ya)
    });
    out
}

fn image_url_from_librespot(images: &librespot::metadata::image::Images) -> Option<String> {
    images
        .0
        .iter()
        .rev()
        .find_map(|img| {
            let hex = img.id.to_string();
            (!hex.is_empty()).then(|| format!("https://i.scdn.co/image/{hex}"))
        })
}

/// Resolves a full `ArtistProfile` (portrait, top tracks, discography, related artists)
/// directly via `librespot::metadata::Artist::get`, bypassing Spotify 2026 Dev Mode Web API limits.
pub async fn fetch_artist_profile_via_librespot(
    session: &Session,
    seed: &ArtistSummary,
) -> Option<ArtistProfile> {
    let sp_id = SpotifyId::from_base62(&seed.id).ok()?;
    let sp_uri = SpotifyUri::Artist { id: sp_id };
    let meta = LibrespotArtist::get(session, &sp_uri).await.ok()?;

    let portrait_url = image_url_from_librespot(&meta.portrait_group)
        .or_else(|| image_url_from_librespot(&meta.portraits))
        .or_else(|| seed.image_url.clone());

    let artist = ArtistSummary {
        id: seed.id.clone(),
        uri: seed.uri.clone(),
        name: if meta.name.trim().is_empty() {
            seed.name.clone()
        } else {
            meta.name.clone()
        },
        image_url: portrait_url,
        genres: seed.genres.clone(),
        followers: seed.followers,
    };

    // 1. Top tracks (resolve up to 10 in parallel, preserving rank order)
    let buckets: Vec<(String, Vec<SpotifyUri>)> = meta
        .top_tracks
        .0
        .iter()
        .map(|b| (b.country.clone(), b.tracks.0.clone()))
        .collect();
    let top_uris: Vec<SpotifyUri> = select_country_top_tracks(&buckets)
        .into_iter()
        .take(10)
        .collect();

    let mut track_set = JoinSet::new();
    for (idx, uri) in top_uris.into_iter().enumerate() {
        let s = session.clone();
        track_set.spawn(async move { (idx, resolve_single_uri(&s, &uri).await) });
    }
    let mut ranked_tracks: Vec<(usize, Track)> = Vec::new();
    while let Some(res) = track_set.join_next().await {
        if let Ok((idx, Some(track))) = res {
            ranked_tracks.push((idx, track));
        }
    }
    ranked_tracks.sort_by_key(|(idx, _)| *idx);
    let top_tracks: Vec<Track> = ranked_tracks.into_iter().map(|(_, t)| t).collect();

    // 2. Discography (albums + singles, up to 12 unique releases resolved in parallel)
    let mut album_uris: Vec<(SpotifyUri, &'static str)> = Vec::new();
    for group in meta.albums.0.iter().take(8) {
        if let Some(uri) = group.0 .0.first() {
            album_uris.push((uri.clone(), "ALBUM"));
        }
    }
    for group in meta.singles.0.iter().take(6) {
        if let Some(uri) = group.0 .0.first() {
            album_uris.push((uri.clone(), "SINGLE"));
        }
    }

    let mut album_set = JoinSet::new();
    for (uri, default_type) in album_uris.into_iter().take(12) {
        let s = session.clone();
        album_set.spawn(async move {
            let al = LibrespotAlbum::get(&s, &uri).await.ok()?;
            let id = al.id.to_id().ok()?;
            let uri_str = al.id.to_uri().ok()?;
            let cover_url = image_url_from_librespot(&al.cover_group)
                .or_else(|| image_url_from_librespot(&al.covers));
            let year = al.date.year();
            let release_year = if year > 1900 {
                year.to_string()
            } else {
                "—".to_string()
            };
            let album_type = match al.album_type {
                AlbumType::SINGLE | AlbumType::EP => "SINGLE".to_string(),
                AlbumType::COMPILATION => "COMPILATION".to_string(),
                AlbumType::ALBUM => "ALBUM".to_string(),
                _ => default_type.to_string(),
            };
            Some(ArtistAlbum {
                id,
                uri: uri_str,
                name: al.name,
                release_year,
                album_type,
                cover_url,
            })
        });
    }
    let mut albums = Vec::new();
    while let Some(res) = album_set.join_next().await {
        if let Ok(Some(al)) = res {
            albums.push(al);
        }
    }
    let albums = dedup_and_sort_artist_albums(albums);

    // 3. Related artists (up to 8, resolving portraits in parallel if absent)
    let mut rel_set = JoinSet::new();
    for (idx, rel) in meta.related.0.into_iter().take(8).enumerate() {
        let s = session.clone();
        rel_set.spawn(async move {
            let id = rel.id.to_id().ok()?;
            let uri_str = rel.id.to_uri().ok()?;
            let mut name = rel.name;
            let mut image_url = image_url_from_librespot(&rel.portrait_group)
                .or_else(|| image_url_from_librespot(&rel.portraits));
            if name.trim().is_empty() || image_url.is_none() {
                if let Ok(full) = LibrespotArtist::get(&s, &rel.id).await {
                    if name.trim().is_empty() {
                        name = full.name;
                    }
                    if image_url.is_none() {
                        image_url = image_url_from_librespot(&full.portrait_group)
                            .or_else(|| image_url_from_librespot(&full.portraits));
                    }
                }
            }
            if name.trim().is_empty() {
                return None;
            }
            Some((
                idx,
                ArtistSummary {
                    id,
                    uri: uri_str,
                    name,
                    image_url,
                    genres: Vec::new(),
                    followers: None,
                },
            ))
        });
    }
    let mut rel_ranked = Vec::new();
    while let Some(res) = rel_set.join_next().await {
        if let Ok(Some(item)) = res {
            rel_ranked.push(item);
        }
    }
    rel_ranked.sort_by_key(|(idx, _)| *idx);
    let related_artists: Vec<ArtistSummary> = rel_ranked.into_iter().map(|(_, a)| a).collect();

    Some(ArtistProfile {
        artist,
        top_tracks,
        albums,
        related_artists,
    })
}

fn extract_playlist_cover_url(pl: &LibrespotPlaylist) -> Option<String> {
    for ps in pl.attributes.picture_sizes.iter() {
        let u = ps.url.trim();
        if u.starts_with("https://") {
            return Some(u.to_string());
        }
        if let Some(hex) = u.strip_prefix("spotify:image:") {
            if !hex.is_empty() {
                return Some(format!("https://i.scdn.co/image/{hex}"));
            }
        }
    }
    if let Some(u) = pl.attributes.format_attributes.get("image_url") {
        let u = u.trim();
        if u.starts_with("https://") {
            return Some(u.to_string());
        }
        if let Some(hex) = u.strip_prefix("spotify:image:") {
            if !hex.is_empty() {
                return Some(format!("https://i.scdn.co/image/{hex}"));
            }
        }
    }
    if pl.attributes.picture.len() == 16 || pl.attributes.picture.len() == 20 {
        let mut hex = String::with_capacity(pl.attributes.picture.len() * 2);
        for b in &pl.attributes.picture {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        return Some(format!("https://i.scdn.co/image/{hex}"));
    }
    None
}

pub(super) fn extract_first_playlist_id(raw_json: &str) -> Option<String> {
    const PREFIX: &str = "spotify:playlist:";
    let mut rest = raw_json;
    while let Some(pos) = rest.find(PREFIX) {
        let after = &rest[pos + PREFIX.len()..];
        let id: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if id.len() >= 16 {
            return Some(id);
        }
        rest = after;
    }
    None
}

pub(super) fn strip_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut tag_buf: Option<String> = None;
    for ch in input.chars() {
        match ch {
            '<' => {
                if let Some(buf) = tag_buf.take() {
                    out.push('<');
                    out.push_str(&buf);
                }
                tag_buf = Some(String::new());
            }
            '>' => {
                if tag_buf.take().is_none() {
                    out.push('>');
                }
            }
            c => {
                if let Some(ref mut buf) = tag_buf {
                    buf.push(c);
                } else {
                    out.push(c);
                }
            }
        }
    }
    if let Some(buf) = tag_buf {
        out.push('<');
        out.push_str(&buf);
    }
    out.replace("&amp;", "&")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .trim()
        .to_string()
}

/// Resolves a list of Spotify track URIs in bounded concurrent chunks while preserving order.
async fn resolve_track_uris_chunked(
    session: &Session,
    uris: Vec<SpotifyUri>,
    chunk_size: usize,
) -> Vec<Track> {
    let mut out = Vec::with_capacity(uris.len());
    for chunk in uris.chunks(chunk_size.max(1)) {
        let mut set = JoinSet::new();
        for (idx, uri) in chunk.iter().cloned().enumerate() {
            let sess = session.clone();
            set.spawn(async move { (idx, resolve_single_uri(&sess, &uri).await) });
        }
        let mut ordered = Vec::with_capacity(chunk.len());
        while let Some(joined) = set.join_next().await {
            if let Ok(pair) = joined {
                ordered.push(pair);
            }
        }
        ordered.sort_by_key(|(idx, _)| *idx);
        out.extend(ordered.into_iter().filter_map(|(_, t)| t));
    }
    out
}

/// Resolves up to `max_tracks` tracks from an already-known Spotify playlist ID via `librespot`.
pub async fn fetch_radio_playlist_tracks_via_librespot(
    session: &Session,
    playlist_id: &str,
    max_tracks: usize,
) -> Vec<Track> {
    let Ok(pl_sp_id) = SpotifyId::from_base62(playlist_id) else {
        return Vec::new();
    };
    let pl_uri = SpotifyUri::Playlist {
        user: None,
        id: pl_sp_id,
    };
    let Ok(pl) = LibrespotPlaylist::get(session, &pl_uri).await else {
        return Vec::new();
    };

    let uris: Vec<SpotifyUri> = pl
        .contents
        .items
        .iter()
        .map(|it| it.id.clone())
        .filter(|u| matches!(u, SpotifyUri::Track { .. }))
        .take(max_tracks)
        .collect();

    resolve_track_uris_chunked(session, uris, 16).await
}

/// Resolves up to `max_tracks` tracks from Spotify's personalized `spclient` radio
/// (`/inspiredby-mix/v2/seed_to_playlist/...`) for a given seed track.
pub async fn fetch_radio_tracks_via_librespot(
    session: &Session,
    seed: &Track,
    max_tracks: usize,
) -> Vec<Track> {
    let Ok(sp_id) = SpotifyId::from_base62(&seed.id) else {
        return Vec::new();
    };
    let sp_uri = if seed.uri.starts_with("spotify:episode:") {
        SpotifyUri::Episode { id: sp_id }
    } else {
        SpotifyUri::Track { id: sp_id }
    };
    let Ok(raw_bytes) = session.spclient().get_radio_for_track(&sp_uri).await else {
        return Vec::new();
    };
    let Ok(raw_json) = std::str::from_utf8(&raw_bytes) else {
        return Vec::new();
    };
    let Some(playlist_id) = extract_first_playlist_id(raw_json) else {
        return Vec::new();
    };
    fetch_radio_playlist_tracks_via_librespot(session, &playlist_id, max_tracks).await
}

/// Fetches fresh autoplay continuation tracks via Spotify's native `/context-resolve/v1/autoplay`
/// endpoint, passing `recent_track_uris` so Spotify actively avoids repeating recent songs.
pub async fn fetch_autoplay_tracks_via_librespot(
    session: &Session,
    context_uri: &str,
    recent_track_uris: &[String],
    max_tracks: usize,
) -> Vec<Track> {
    if context_uri.is_empty() || max_tracks == 0 {
        return Vec::new();
    }
    let req = AutoplayContextRequest {
        context_uri: Some(context_uri.to_string()),
        recent_track_uri: recent_track_uris.iter().take(40).cloned().collect(),
        ..Default::default()
    };
    let Ok(ctx) = session.spclient().get_autoplay_context(&req).await else {
        return Vec::new();
    };

    let recent_set: HashSet<&str> = recent_track_uris.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    let mut track_uris = Vec::new();

    for page in &ctx.pages {
        for item in &page.tracks {
            let Some(uri_str) = item.uri.as_deref() else {
                continue;
            };
            if recent_set.contains(uri_str) || !seen.insert(uri_str.to_string()) {
                continue;
            }
            if let Some(id_str) = uri_str.strip_prefix("spotify:track:") {
                if let Ok(sp_id) = SpotifyId::from_base62(id_str) {
                    track_uris.push(SpotifyUri::Track { id: sp_id });
                    if track_uris.len() >= max_tracks {
                        break;
                    }
                }
            }
        }
        if track_uris.len() >= max_tracks {
            break;
        }
    }

    if track_uris.is_empty() {
        return Vec::new();
    }
    resolve_track_uris_chunked(session, track_uris, 16).await
}

/// Picks a balanced spread of an artist's top tracks (signature hits + deeper catalog picks)
/// instead of always returning only track #1.
pub(crate) fn pick_diverse_artist_track_indices(len: usize, limit: usize) -> Vec<usize> {
    if len == 0 || limit == 0 {
        return Vec::new();
    }
    let preferred = [0usize, 2, 5, 1, 4, 7, 3, 6, 8, 9];
    let mut out = Vec::with_capacity(limit.min(len));
    for idx in preferred {
        if idx < len {
            out.push(idx);
            if out.len() >= limit {
                return out;
            }
        }
    }
    for idx in 10..len {
        if out.len() >= limit {
            break;
        }
        out.push(idx);
    }
    out
}

/// Walks Spotify's native Related Artists graph (`LibrespotArtist::get` -> `meta.related`) from
/// `seed_artist_ids`, prioritizes artists outside `skip_artist_keys`, and resolves up to
/// `tracks_per_artist` tracks for each discovered neighbor. Returns `(Track, seed_artist_uri)`.
pub async fn fetch_related_artist_tracks_via_librespot(
    session: &Session,
    seed_artist_ids: &[String],
    skip_artist_keys: &HashSet<String>,
    max_related_artists: usize,
    tracks_per_artist: usize,
) -> Vec<(Track, String)> {
    if seed_artist_ids.is_empty() || max_related_artists == 0 || tracks_per_artist == 0 {
        return Vec::new();
    }

    // 1. Fetch seed artist graphs in bounded batches of 4
    let mut novel_neighbors: Vec<(SpotifyUri, String)> = Vec::new();
    let mut fallback_neighbors: Vec<(SpotifyUri, String)> = Vec::new();
    let mut seen_rel_uris: HashSet<String> = seed_artist_ids
        .iter()
        .map(|id| format!("spotify:artist:{id}"))
        .collect();

    for chunk in seed_artist_ids.chunks(4) {
        let mut set = JoinSet::new();
        for artist_id in chunk {
            let Ok(sp_id) = SpotifyId::from_base62(artist_id) else {
                continue;
            };
            let seed_uri = SpotifyUri::Artist { id: sp_id };
            let seed_uri_str = format!("spotify:artist:{artist_id}");
            let sess = session.clone();
            set.spawn(async move {
                let meta = LibrespotArtist::get(&sess, &seed_uri).await.ok()?;
                Some((seed_uri_str, meta.related.0))
            });
        }

        while let Some(res) = set.join_next().await {
            let Ok(Some((seed_uri_str, related))) = res else {
                continue;
            };
            for rel in related {
                let Ok(rel_uri_str) = rel.id.to_uri() else {
                    continue;
                };
                if !seen_rel_uris.insert(rel_uri_str) {
                    continue;
                }
                let name_key = rel.name.trim().to_lowercase();
                if !name_key.is_empty() && skip_artist_keys.contains(&name_key) {
                    fallback_neighbors.push((rel.id, seed_uri_str.clone()));
                } else {
                    novel_neighbors.push((rel.id, seed_uri_str.clone()));
                }
            }
        }
    }

    // Rotate neighbor order each refresh so repeated refreshes explore different branches
    {
        let mut rng = rand::thread_rng();
        novel_neighbors.shuffle(&mut rng);
        fallback_neighbors.shuffle(&mut rng);
    }

    let mut chosen: Vec<(SpotifyUri, String)> = novel_neighbors
        .into_iter()
        .take(max_related_artists)
        .collect();
    if chosen.len() < max_related_artists {
        let rem = max_related_artists - chosen.len();
        chosen.extend(fallback_neighbors.into_iter().take(rem));
    }
    if chosen.is_empty() {
        return Vec::new();
    }

    // 2. Fetch each neighbor's top tracks and pick a spread of hits + deeper cuts
    let mut track_requests: Vec<(SpotifyUri, String)> = Vec::new();
    let mut seen_tracks: HashSet<String> = HashSet::new();
    for chunk in chosen.chunks(4) {
        let mut set = JoinSet::new();
        for (rel_uri, seed_uri_str) in chunk {
            let sess = session.clone();
            let rel_u = rel_uri.clone();
            let seed_s = seed_uri_str.clone();
            set.spawn(async move {
                let meta = LibrespotArtist::get(&sess, &rel_u).await.ok()?;
                let name_key = meta.name.trim().to_lowercase();
                let buckets: Vec<(String, Vec<SpotifyUri>)> = meta
                    .top_tracks
                    .0
                    .iter()
                    .map(|b| (b.country.clone(), b.tracks.0.clone()))
                    .collect();
                let top = select_country_top_tracks(&buckets);
                Some((name_key, top, seed_s))
            });
        }

        while let Some(res) = set.join_next().await {
            let Ok(Some((name_key, top, seed_s))) = res else {
                continue;
            };
            if !name_key.is_empty() && skip_artist_keys.contains(&name_key) && chosen.len() > 4 {
                continue;
            }
            for idx in pick_diverse_artist_track_indices(top.len(), tracks_per_artist) {
                let uri = &top[idx];
                if let Ok(u_str) = uri.to_uri() {
                    if seen_tracks.insert(u_str) {
                        track_requests.push((uri.clone(), seed_s.clone()));
                    }
                }
            }
        }
    }

    if track_requests.is_empty() {
        return Vec::new();
    }

    // 3. Resolve full track metadata in bounded batches of 16
    let mut out = Vec::with_capacity(track_requests.len());
    for chunk in track_requests.chunks(16) {
        let mut set = JoinSet::new();
        for (idx, (uri, seed_s)) in chunk.iter().enumerate() {
            let sess = session.clone();
            let u = uri.clone();
            let s = seed_s.clone();
            set.spawn(async move { (idx, resolve_single_uri(&sess, &u).await, s) });
        }
        let mut ordered = Vec::with_capacity(chunk.len());
        while let Some(joined) = set.join_next().await {
            if let Ok(triple) = joined {
                ordered.push(triple);
            }
        }
        ordered.sort_by_key(|(idx, _, _)| *idx);
        for (_, track_opt, seed_s) in ordered {
            if let Some(track) = track_opt {
                out.push((track, seed_s));
            }
        }
    }

    out
}

/// Fetches ALL tracks of ANY playlist (including Spotify editorial / third-party 403 playlists)
/// directly via librespot's authenticated `spclient` protocol, streaming chunks progressively.
pub async fn fetch_playlist_via_librespot(
    session: Session,
    playlist_id: &str,
    event_tx: &Sender<CoreEvent>,
    cancel_gen: &Arc<AtomicU64>,
    my_gen: u64,
) -> Result<Vec<Track>> {
    let sp_id = SpotifyId::from_base62(playlist_id)
        .map_err(|e| anyhow!("Invalid playlist base62 ID: {e}"))?;
    let pl_uri = SpotifyUri::Playlist {
        user: None,
        id: sp_id,
    };

    let pl = LibrespotPlaylist::get(&session, &pl_uri)
        .await
        .map_err(|e| anyhow!("librespot Playlist::get failed: {e}"))?;

    let item_uris: Vec<SpotifyUri> = pl
        .contents
        .items
        .iter()
        .map(|it| it.id.clone())
        .filter(|u| matches!(u, SpotifyUri::Track { .. } | SpotifyUri::Episode { .. }))
        .collect();

    let total = item_uris.len();
    if total == 0 {
        return Ok(Vec::new());
    }

    let mut all_tracks = Vec::with_capacity(total);
    let mut first_batch = true;

    // Resolve metadata concurrently in chunks of 20 while preserving exact playlist order
    for chunk in item_uris.chunks(20) {
        if cancel_gen.load(Ordering::Relaxed) != my_gen {
            break;
        }

        let mut set = JoinSet::new();
        for (idx, uri) in chunk.iter().cloned().enumerate() {
            let sess = session.clone();
            set.spawn(async move {
                let resolved = resolve_single_uri(&sess, &uri).await;
                (idx, resolved)
            });
        }

        let mut ordered: Vec<(usize, Option<Track>)> = Vec::with_capacity(chunk.len());
        while let Some(joined) = set.join_next().await {
            if let Ok(pair) = joined {
                ordered.push(pair);
            }
        }
        ordered.sort_by_key(|(idx, _)| *idx);

        let batch: Vec<Track> = ordered.into_iter().filter_map(|(_, t)| t).collect();
        if batch.is_empty() {
            continue;
        }

        all_tracks.extend(batch.clone());
        if cancel_gen.load(Ordering::Relaxed) != my_gen {
            break;
        }

        if first_batch {
            first_batch = false;
            let _ = event_tx
                .send(CoreEvent::PlaylistTracksLoaded {
                    playlist_id: playlist_id.to_string(),
                    tracks: batch,
                    total,
                })
                .await;
        } else {
            let _ = event_tx
                .send(CoreEvent::PlaylistTracksAppended {
                    playlist_id: playlist_id.to_string(),
                    tracks: batch,
                    total,
                })
                .await;
        }
    }

    Ok(all_tracks)
}

/// Fetch an album's tracklist directly via `librespot` metadata (works even without Web API).
pub async fn fetch_album_tracks_via_librespot(
    session: &Session,
    album_id: &str,
    fallback_album_name: &str,
    fallback_cover: Option<String>,
) -> Result<Vec<Track>> {
    let sp_id = SpotifyId::from_base62(album_id)
        .map_err(|_| anyhow!("Invalid album id '{album_id}'"))?;
    let album_uri = SpotifyUri::Album { id: sp_id };
    let al = LibrespotAlbum::get(session, &album_uri)
        .await
        .map_err(|e| anyhow!("Failed to fetch album metadata: {e}"))?;

    let album_name = if al.name.is_empty() {
        fallback_album_name.to_string()
    } else {
        al.name.clone()
    };
    let album_cover = image_url_from_librespot(&al.cover_group)
        .or_else(|| image_url_from_librespot(&al.covers))
        .or(fallback_cover);

    let track_uris: Vec<SpotifyUri> = al.tracks().take(80).cloned().collect();
    let mut set = JoinSet::new();
    for (idx, uri) in track_uris.into_iter().enumerate() {
        let s = session.clone();
        set.spawn(async move { (idx, resolve_single_uri(&s, &uri).await) });
    }

    let mut indexed = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok((idx, Some(mut track))) = res {
            if track.album.is_empty() {
                track.album = album_name.clone();
            }
            if track.cover_url.is_none() {
                track.cover_url = album_cover.clone();
            }
            indexed.push((idx, track));
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    Ok(indexed.into_iter().map(|(_, t)| t).collect())
}

async fn resolve_single_uri(session: &Session, uri: &SpotifyUri) -> Option<Track> {
    let uri_str = uri.to_uri().ok()?;
    let id = uri.to_id().ok()?;

    match uri {
        SpotifyUri::Track { .. } => {
            let meta = LibrespotTrack::get(session, uri).await.ok()?;
            let artists = meta
                .artists
                .0
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let cover_url = meta.album.covers.last().and_then(|c| {
                let hex = c.id.to_string();
                (!hex.is_empty()).then(|| format!("https://i.scdn.co/image/{hex}"))
            });
            Some(Track {
                id,
                uri: uri_str,
                name: meta.name,
                artists,
                album: meta.album.name,
                duration_ms: meta.duration.max(0) as u32,
                cover_url,
            })
        }
        SpotifyUri::Episode { .. } => {
            let ep = LibrespotEpisode::get(session, uri).await.ok()?;
            Some(Track {
                id,
                uri: uri_str,
                name: ep.name,
                artists: ep.show_name,
                album: "Podcast".to_string(),
                duration_ms: ep.duration.max(0) as u32,
                cover_url: None,
            })
        }
        _ => None,
    }
}
