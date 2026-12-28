use crate::models::{ArtistSummary, Playlist, SpotifyDevice, TopArtist, Track};
use anyhow::{anyhow, Context, Result};
use reqwest::{Client, StatusCode};
use serde::Deserialize;

const API_BASE: &str = "https://api.spotify.com/v1";

fn parse_retry_after_secs(raw: &str) -> Option<u64> {
    raw.trim().parse::<u64>().ok()
}

fn compact_error_body(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(140)
        .collect()
}

pub enum PlaylistPageOutcome {
    Page {
        tracks: Vec<Track>,
        total: usize,
        raw_count: usize,
    },
    /// Spotify 2026 Development Mode returns 403/404 on `/playlists/{id}/items`
    /// for playlists not owned/collaborated on by the user.
    Restricted,
}

#[derive(Clone)]
struct AuthRefreshCtx {
    client_id: String,
    token_path: std::path::PathBuf,
}

fn is_spotify_api_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.port().is_none()
            && u.username().is_empty()
            && u.password().is_none()
            && u.host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case("api.spotify.com"))
    })
}

fn encode_path_segment(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

#[derive(Clone)]
pub struct SpotifyWebApi {
    http: Client,
    access_token: std::sync::Arc<std::sync::RwLock<String>>,
    refresh_ctx: Option<AuthRefreshCtx>,
    refresh_lock: std::sync::Arc<tokio::sync::Mutex<()>>,
}

pub struct SearchOutput {
    pub tracks: Vec<Track>,
    pub artists: Vec<ArtistSummary>,
}

impl SpotifyWebApi {
    pub fn new(access_token: String) -> Result<Self> {
        let http = Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(concat!(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Spotiflow/",
                env!("CARGO_PKG_VERSION")
            ))
            .build()
            .context("Failed to build HTTP client")?;
        Ok(Self {
            http,
            access_token: std::sync::Arc::new(std::sync::RwLock::new(access_token)),
            refresh_ctx: None,
            refresh_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    pub fn with_auth_refresh(mut self, client_id: String, token_path: std::path::PathBuf) -> Self {
        self.refresh_ctx = Some(AuthRefreshCtx {
            client_id,
            token_path,
        });
        self
    }

    pub fn token(&self) -> String {
        self.access_token
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_token(&mut self, token: String) {
        if let Ok(mut g) = self.access_token.write() {
            *g = token;
        }
    }

    async fn refresh_token_single_flight(&self, failed_token: &str) -> bool {
        let Some(ref ctx) = self.refresh_ctx else {
            return false;
        };
        let _guard = self.refresh_lock.lock().await;
        let current = self.token();
        if !current.is_empty() && current != failed_token {
            return true;
        }
        match crate::spotify::auth::force_refresh_token(&ctx.client_id, &ctx.token_path).await {
            Ok(Some(new_token)) => {
                if let Ok(mut g) = self.access_token.write() {
                    *g = new_token;
                }
                true
            }
            _ => false,
        }
    }

    async fn send_with_retry<F>(
        &self,
        method: &str,
        url: &str,
        mut build: F,
    ) -> Result<reqwest::Response>
    where
        F: FnMut(&Client, &str) -> reqwest::RequestBuilder,
    {
        if !is_spotify_api_url(url) {
            return Err(anyhow!(
                "Refusing to send Bearer token to non-Spotify API URL: {url}"
            ));
        }

        const MAX_429_RETRIES: usize = 2;
        let mut retried_401 = false;
        let mut retries_429 = 0;
        loop {
            let token = self.token();
            let resp = build(&self.http, url)
                .bearer_auth(&token)
                .send()
                .await
                .with_context(|| format!("{method} {url} failed"))?;

            let status = resp.status();
            if status == StatusCode::UNAUTHORIZED && !retried_401 {
                if self.refresh_token_single_flight(&token).await {
                    retried_401 = true;
                    continue;
                }
            }
            if status == StatusCode::TOO_MANY_REQUESTS && retries_429 < MAX_429_RETRIES {
                retries_429 += 1;
                let wait_secs = resp
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_retry_after_secs)
                    .unwrap_or(1)
                    .min(10);
                tokio::time::sleep(std::time::Duration::from_secs(wait_secs)).await;
                continue;
            }
            return Ok(resp);
        }
    }

    async fn get_raw(&self, path: &str) -> Result<(StatusCode, String)> {
        let url = if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{API_BASE}{path}")
        };

        let resp = self
            .send_with_retry("GET", &url, |http, u| http.get(u))
            .await?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        Ok((status, body))
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T> {
        let (status, body) = self.get_raw(path).await?;
        if !status.is_success() {
            return Err(anyhow!("Spotify API HTTP {status}: {body}"));
        }
        serde_json::from_str::<T>(&body)
            .with_context(|| format!("Failed to decode JSON from {path}"))
    }

    pub async fn current_user_name(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct UserProfile {
            display_name: Option<String>,
            id: String,
        }
        let me: UserProfile = self.get_json("/me").await?;
        Ok(me.display_name.unwrap_or(me.id))
    }

    pub async fn create_playlist(&self, name: &str, is_public: bool) -> Result<Playlist> {
        let payload = serde_json::json!({
            "name": name,
            "public": is_public,
            "description": "Created in Spotiflow",
        });

        let me_url = format!("{API_BASE}/me/playlists");
        let mut resp = self
            .send_with_retry("POST", &me_url, |http, u| http.post(u).json(&payload))
            .await
            .context("POST /me/playlists failed")?;

        if matches!(resp.status(), StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED) {
            #[derive(Deserialize)]
            struct UserIdOnly {
                id: String,
            }
            let me: UserIdOnly = self.get_json("/me").await?;
            let encoded_id = encode_path_segment(&me.id);
            let user_url = format!("{API_BASE}/users/{encoded_id}/playlists");
            resp = self
                .send_with_retry("POST", &user_url, |http, u| http.post(u).json(&payload))
                .await
                .context("POST /users/{id}/playlists failed")?;
        }

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if status == StatusCode::FORBIDDEN {
            return Err(anyhow!(
                "Playlist editing requires re-auth (:auth) to grant playlist-modify scopes"
            ));
        }
        if !status.is_success() {
            return Err(anyhow!("Create playlist failed (HTTP {status}): {body}"));
        }

        let p: ApiPlaylist =
            serde_json::from_str(&body).context("Failed to decode created playlist JSON")?;
        let track_count = p.items.or(p.tracks).and_then(|t| t.total).unwrap_or(0);
        let owner = p
            .owner
            .and_then(|o| o.display_name)
            .unwrap_or_else(|| "You".to_string());
        let cover_url = p.images.and_then(|imgs| imgs.into_iter().next().map(|i| i.url));
        Ok(Playlist {
            id: p.id,
            name: p.name,
            owner,
            track_count,
            cover_url,
        })
    }

    pub async fn add_track_to_playlist(&self, playlist_id: &str, track_uri: &str) -> Result<()> {
        let payload = serde_json::json!({ "uris": [track_uri] });
        let items_url = format!("{API_BASE}/playlists/{playlist_id}/items");
        let mut resp = self
            .send_with_retry("POST", &items_url, |http, u| http.post(u).json(&payload))
            .await
            .context("POST /playlists/{id}/items failed")?;

        if matches!(resp.status(), StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED) {
            let tracks_url = format!("{API_BASE}/playlists/{playlist_id}/tracks");
            resp = self
                .send_with_retry("POST", &tracks_url, |http, u| http.post(u).json(&payload))
                .await
                .context("POST /playlists/{id}/tracks failed")?;
        }

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if status == StatusCode::FORBIDDEN {
            return Err(anyhow!(
                "Playlist editing requires re-auth (:auth) to grant playlist-modify scopes"
            ));
        }
        if !status.is_success() {
            return Err(anyhow!("Add track to playlist failed (HTTP {status}): {body}"));
        }
        Ok(())
    }

    pub async fn remove_track_from_playlist(
        &self,
        playlist_id: &str,
        track_uri: &str,
    ) -> Result<()> {
        let items_payload = serde_json::json!({ "items": [{ "uri": track_uri }] });
        let items_url = format!("{API_BASE}/playlists/{playlist_id}/items");
        let mut resp = self
            .send_with_retry("DELETE", &items_url, |http, u| {
                http.delete(u).json(&items_payload)
            })
            .await
            .context("DELETE /playlists/{id}/items failed")?;

        if matches!(resp.status(), StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED) {
            let tracks_payload = serde_json::json!({ "tracks": [{ "uri": track_uri }] });
            let tracks_url = format!("{API_BASE}/playlists/{playlist_id}/tracks");
            resp = self
                .send_with_retry("DELETE", &tracks_url, |http, u| {
                    http.delete(u).json(&tracks_payload)
                })
                .await
                .context("DELETE /playlists/{id}/tracks failed")?;
        }

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if status == StatusCode::FORBIDDEN {
            return Err(anyhow!(
                "Playlist editing requires re-auth (:auth) to grant playlist-modify scopes"
            ));
        }
        if !status.is_success() {
            return Err(anyhow!(
                "Remove track from playlist failed (HTTP {status}): {body}"
            ));
        }
        Ok(())
    }

    pub async fn unfollow_playlist(&self, playlist_id: &str) -> Result<()> {
        let followers_url = format!("{API_BASE}/playlists/{playlist_id}/followers");
        let mut resp = self
            .send_with_retry("DELETE", &followers_url, |http, u| {
                http.delete(u).header(reqwest::header::CONTENT_LENGTH, 0)
            })
            .await
            .context("DELETE /playlists/{id}/followers failed")?;

        if matches!(
            resp.status(),
            StatusCode::FORBIDDEN
                | StatusCode::NOT_FOUND
                | StatusCode::METHOD_NOT_ALLOWED
                | StatusCode::LENGTH_REQUIRED
        ) {
            let encoded_uri = url::form_urlencoded::byte_serialize(
                format!("spotify:playlist:{playlist_id}").as_bytes(),
            )
            .collect::<String>();
            let lib_url = format!("{API_BASE}/me/library?uris={encoded_uri}");
            resp = self
                .send_with_retry("DELETE", &lib_url, |http, u| {
                    http.delete(u).header(reqwest::header::CONTENT_LENGTH, 0)
                })
                .await
                .context("DELETE /me/library failed")?;
        }

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if status == StatusCode::FORBIDDEN {
            if body.to_ascii_lowercase().contains("scope") {
                return Err(anyhow!(
                    "Deleting playlists requires re-auth (:auth) to grant playlist-modify scopes"
                ));
            }
            return Err(anyhow!(
                "Delete playlist forbidden (HTTP 403): {}",
                compact_error_body(&body)
            ));
        }
        if !status.is_success() {
            return Err(anyhow!(
                "Delete playlist failed (HTTP {status}): {}",
                compact_error_body(&body)
            ));
        }
        Ok(())
    }

    /// Fetch a single page of Liked Songs (`/me/tracks`), returning `(tracks, total, raw_count)`.
    /// Supports both 2026 `"item"` and legacy `"track"` wrapper keys.
    pub async fn liked_songs_page(
        &self,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<Track>, usize, usize)> {
        let page_size = limit.clamp(1, 50);
        let path = format!("/me/tracks?limit={page_size}&offset={offset}");
        let page: Paging<WrappedTrackItem> = self.get_json(&path).await?;
        let raw_count = page.items.len();
        let mut tracks = Vec::with_capacity(raw_count);
        for wrapper in page.items {
            if let Some(t) = wrapper.into_track() {
                tracks.push(t);
            }
        }
        let total = page.total.unwrap_or(offset + raw_count);
        Ok((tracks, total, raw_count))
    }

    /// Fetch ALL user playlists across all pages, supporting both 2026 `items.total` and legacy `tracks.total`.
    pub async fn playlists(&self) -> Result<Vec<Playlist>> {
        let mut out = Vec::new();
        let mut offset = 0usize;

        loop {
            let path = format!("/me/playlists?limit=50&offset={offset}");
            let page: Paging<ApiPlaylist> = self.get_json(&path).await?;
            let page_len = page.items.len();
            if page_len == 0 {
                break;
            }

            for p in page.items {
                let track_count = p
                    .items
                    .or(p.tracks)
                    .and_then(|t| t.total)
                    .unwrap_or(0);

                out.push(Playlist {
                    id: p.id,
                    name: p.name,
                    owner: p
                        .owner
                        .and_then(|o| o.display_name)
                        .unwrap_or_else(|| "Spotify".to_string()),
                    track_count,
                    cover_url: p.images.and_then(|imgs| {
                        imgs.get(1)
                            .or_else(|| imgs.first())
                            .map(|i| i.url.clone())
                    }),
                });
            }

            offset += page_len;
            let total = page.total.unwrap_or(offset);
            if page.next.is_none() || offset >= total {
                break;
            }
        }
        Ok(out)
    }

    pub async fn top_tracks(&self, limit: usize) -> Result<Vec<Track>> {
        self.top_tracks_with_range(limit, "medium_term").await
    }

    pub async fn top_tracks_with_range(
        &self,
        limit: usize,
        time_range: &str,
    ) -> Result<Vec<Track>> {
        let page_size = limit.clamp(1, 50);
        let encoded_range =
            url::form_urlencoded::byte_serialize(time_range.as_bytes()).collect::<String>();
        let path = format!("/me/top/tracks?limit={page_size}&time_range={encoded_range}");
        let (status, body) = self.get_raw(&path).await?;
        if status == StatusCode::FORBIDDEN {
            return Err(anyhow!(
                "Top Tracks requires user-top-read permission — click \"Re-authorize Spotify\" in Settings (⚙)."
            ));
        }
        if !status.is_success() {
            return Err(anyhow!("Spotify API HTTP {status}: {body}"));
        }
        let page: Paging<ApiTrack> = serde_json::from_str(&body)?;
        Ok(page.items.into_iter().filter_map(ApiTrack::into_track).collect())
    }

    /// Save or remove a track in Liked Songs using Spotify's unified 2026 `/me/library` endpoint.
    pub async fn set_track_liked(&self, track_uri: &str, save: bool) -> Result<()> {
        let encoded = url::form_urlencoded::byte_serialize(track_uri.as_bytes()).collect::<String>();
        let url = format!("{API_BASE}/me/library?uris={encoded}");
        let method = if save { "PUT" } else { "DELETE" };
        let resp = self
            .send_with_retry(method, &url, |http, u| {
                if save {
                    http.put(u).header(reqwest::header::CONTENT_LENGTH, 0)
                } else {
                    http.delete(u).header(reqwest::header::CONTENT_LENGTH, 0)
                }
            })
            .await?;
        if resp.status() == StatusCode::FORBIDDEN {
            return Err(anyhow!(
                "Saving tracks requires user-library-modify permission — click \"Re-authorize Spotify\" in Settings (⚙)."
            ));
        }
        if !resp.status().is_success() {
            let status = resp.status();
            let raw = resp.text().await.unwrap_or_default();
            let compact: String = raw
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(120)
                .collect();
            return Err(anyhow!("Library update failed ({status}): {compact}"));
        }
        Ok(())
    }

    /// Fetch album tracks via Web API (`GET /v1/albums/{id}/tracks`).
    pub async fn album_tracks(
        &self,
        album_id: &str,
        album_name: &str,
        cover_url: Option<String>,
    ) -> Result<Vec<Track>> {
        #[derive(Deserialize)]
        struct SimpleAlbumTrack {
            id: Option<String>,
            uri: Option<String>,
            name: String,
            artists: Option<Vec<ApiArtist>>,
            duration_ms: Option<u32>,
        }
        let path = format!("/albums/{album_id}/tracks?limit=50");
        let page: Paging<SimpleAlbumTrack> = self.get_json(&path).await?;
        let mut out = Vec::with_capacity(page.items.len());
        for t in page.items {
            let id = match t.id {
                Some(id) if !id.is_empty() => id,
                _ => continue,
            };
            let uri = t.uri.unwrap_or_else(|| format!("spotify:track:{id}"));
            let artists = t
                .artists
                .unwrap_or_default()
                .into_iter()
                .map(|a| a.name)
                .collect::<Vec<_>>()
                .join(", ");
            out.push(Track {
                id,
                uri,
                name: t.name,
                artists,
                album: album_name.to_string(),
                duration_ms: t.duration_ms.unwrap_or(0),
                cover_url: cover_url.clone(),
            });
        }
        Ok(out)
    }

    /// Fetch similar tracks by the primary artist (SpotitUI `:similar` / `R` radio helper).
    pub async fn similar_tracks(&self, seed: &Track, count: usize) -> Result<Vec<Track>> {
        let primary_artist = seed
            .artists
            .split(',')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&seed.name);
        let q = format!("-a \"{primary_artist}\"");
        let candidates = self.search(&q).await?;
        let seed_lower = seed.name.to_lowercase();
        let mut out = Vec::new();
        for t in candidates {
            if t.uri != seed.uri && t.name.to_lowercase() != seed_lower {
                out.push(t);
                if out.len() >= count {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Fetch a single page of playlist items via 2026 `/playlists/{id}/items` endpoint.
    /// Returns `PlaylistPageOutcome::Restricted` on HTTP 403/404 (third-party playlists in Dev Mode).
    pub async fn playlist_items_page(
        &self,
        playlist_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<PlaylistPageOutcome> {
        let page_size = limit.clamp(1, 100);
        let path = format!(
            "/playlists/{playlist_id}/items?limit={page_size}&offset={offset}&additional_types=track,episode"
        );
        let (status, body) = self.get_raw(&path).await?;

        if status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND {
            return Ok(PlaylistPageOutcome::Restricted);
        }
        if !status.is_success() {
            return Err(anyhow!(
                "Spotify API HTTP {status}: {}",
                compact_error_body(&body)
            ));
        }

        let page: Paging<WrappedTrackItem> = serde_json::from_str(&body)
            .with_context(|| format!("Failed to parse playlist items for {playlist_id}"))?;

        let raw_count = page.items.len();
        let mut tracks = Vec::with_capacity(raw_count);
        for wrapper in page.items {
            if let Some(t) = wrapper.into_track() {
                tracks.push(t);
            }
        }
        let total = page.total.unwrap_or(offset + raw_count);
        Ok(PlaylistPageOutcome::Page {
            tracks,
            total,
            raw_count,
        })
    }

    /// Fallback for third-party playlists when Web API is in Dev Mode (403) and librespot is disconnected.
    pub async fn fetch_embed_playlist_tracks(&self, playlist_id: &str) -> Result<Vec<Track>> {
        let url = format!("https://open.spotify.com/embed/playlist/{playlist_id}");
        let html = self
            .http
            .get(&url)
            .send()
            .await
            .with_context(|| format!("GET {url} failed"))?
            .text()
            .await?;

        Ok(parse_embed_next_data(&html, playlist_id))
    }

    pub async fn recently_played(&self, limit: usize) -> Result<Vec<Track>> {
        let page_size = limit.clamp(1, 50);
        let path = format!("/me/player/recently-played?limit={page_size}");
        let page: Paging<WrappedTrackItem> = self.get_json(&path).await?;
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for wrapper in page.items {
            if let Some(t) = wrapper.into_track() {
                if seen.insert(t.uri.clone()) {
                    out.push(t);
                }
            }
        }
        Ok(out)
    }

    /// Search respecting Spotify 2026 Dev Mode `limit=10` maximum per call,
    /// plus SpotitUI-compatible modifiers: `-p` (playlist), `-s`/`-t` (track), `-a` (artist), `-b` (album).
    pub async fn search(&self, raw_query: &str) -> Result<Vec<Track>> {
        let parsed = parse_search_modifiers(raw_query);
        if parsed.spotify_query.trim().is_empty() {
            return Ok(Vec::new());
        }

        let encoded = url::form_urlencoded::byte_serialize(parsed.spotify_query.as_bytes())
            .collect::<String>();

        if parsed.playlist_mode {
            let mut out = Vec::new();
            for offset in [0usize, 10] {
                let path = format!("/search?q={encoded}&type=playlist&limit=10&offset={offset}");
                let Ok(resp) = self.get_json::<SearchResponse>(&path).await else {
                    break;
                };
                let Some(pl_page) = resp.playlists else {
                    break;
                };
                let count = pl_page.items.len();
                for p in pl_page.items.into_iter().flatten() {
                    let owner = p
                        .owner
                        .and_then(|o| o.display_name)
                        .unwrap_or_else(|| "Spotify".to_string());
                    let total = p.items.or(p.tracks).and_then(|t| t.total).unwrap_or(0);
                    out.push(Track {
                        id: p.id.clone(),
                        uri: format!("spotify:playlist:{}", p.id),
                        name: format!("▶ Playlist: {}", p.name),
                        artists: owner,
                        album: if total > 0 {
                            format!("{total} tracks")
                        } else {
                            "Playlist".to_string()
                        },
                        duration_ms: 0,
                        cover_url: p
                            .images
                            .and_then(|imgs| imgs.into_iter().next().map(|i| i.url)),
                    });
                }
                let total = pl_page.total.unwrap_or(0);
                if count < 10 || offset + 10 >= total {
                    break;
                }
            }
            return Ok(out);
        }

        // Track search: fetch up to 3 pages of 10 (30 results) respecting Dev Mode limit=10
        let mut tracks = Vec::new();
        for offset in [0usize, 10, 20] {
            let path = format!("/search?q={encoded}&type=track&limit=10&offset={offset}");
            let resp: SearchResponse = match self.get_json(&path).await {
                Ok(r) => r,
                Err(e) => {
                    if offset == 0 {
                        return Err(e);
                    }
                    break;
                }
            };
            let Some(tr_page) = resp.tracks else {
                break;
            };
            let count = tr_page.items.len();
            for item in tr_page.items.into_iter().flatten() {
                if let Some(t) = item.into_track() {
                    tracks.push(t);
                }
            }
            let total = tr_page.total.unwrap_or(0);
            if count < 10 || offset + 10 >= total {
                break;
            }
        }
        Ok(tracks)
    }

    /// Extended search returning both tracks and artist summaries (respecting Dev Mode `limit=10`).
    /// - `-p` mode: playlist search only (`artists` empty).
    /// - `-a` only mode: up to 20 artists + 1 page of tracks matching `artist:"..."`.
    /// - `All` / default mode: up to 5 matching artists alongside up to 30 tracks.
    pub async fn search_tracks_page(
        &self,
        raw_query: &str,
        start_offset: usize,
    ) -> Result<(Vec<Track>, bool)> {
        let parsed = parse_search_modifiers(raw_query);
        if parsed.spotify_query.trim().is_empty() || parsed.artist_mode || parsed.playlist_mode {
            return Ok((Vec::new(), false));
        }

        let encoded = url::form_urlencoded::byte_serialize(parsed.spotify_query.as_bytes())
            .collect::<String>();

        let mut out = Vec::new();
        let mut has_more = false;
        let mut offset = start_offset;
        for _ in 0..2 {
            let path = format!("/search?q={encoded}&type=track&limit=10&offset={offset}");
            let resp: SearchResponse = match self.get_json(&path).await {
                Ok(r) => r,
                Err(e) => {
                    if out.is_empty() {
                        return Err(e);
                    }
                    break;
                }
            };
            let Some(page) = resp.tracks else {
                has_more = false;
                break;
            };
            let count = page.items.len();
            for item in page.items.into_iter().flatten() {
                if let Some(t) = item.into_track() {
                    out.push(t);
                }
            }
            let total = page.total.unwrap_or(0);
            offset += count;
            has_more = count == 10 && offset < total;
            if !has_more {
                break;
            }
        }
        Ok((out, has_more))
    }

    pub async fn search_with_artists(&self, raw_query: &str) -> Result<SearchOutput> {
        let parsed = parse_search_modifiers(raw_query);
        if parsed.spotify_query.trim().is_empty() && parsed.artist_query.trim().is_empty() {
            return Ok(SearchOutput {
                tracks: Vec::new(),
                artists: Vec::new(),
            });
        }

        if parsed.playlist_mode {
            let tracks = self.search(raw_query).await?;
            return Ok(SearchOutput {
                tracks,
                artists: Vec::new(),
            });
        }

        let artist_q = if !parsed.artist_query.trim().is_empty() {
            parsed.artist_query.trim().to_string()
        } else {
            parsed.spotify_query.trim().to_string()
        };
        let encoded_artist =
            url::form_urlencoded::byte_serialize(artist_q.as_bytes()).collect::<String>();

        let mut artists = Vec::new();
        if parsed.artist_mode {
            for offset in [0usize, 10] {
                let path = format!(
                    "/search?q={encoded_artist}&type=artist&limit=10&offset={offset}"
                );
                let resp: SearchResponse = match self.get_json(&path).await {
                    Ok(r) => r,
                    Err(e) => {
                        if offset == 0 {
                            return Err(e);
                        }
                        break;
                    }
                };
                let Some(art_page) = resp.artists else {
                    break;
                };
                let count = art_page.items.len();
                for a in art_page.items.into_iter().flatten() {
                    if let Some(summary) = a.into_summary() {
                        artists.push(summary);
                    }
                }
                let total = art_page.total.unwrap_or(0);
                if count < 10 || offset + 10 >= total {
                    break;
                }
            }
            return Ok(SearchOutput {
                tracks: Vec::new(),
                artists,
            });
        }

        // Standard All-mode search: fetch up to 5 artists + existing multi-page tracks
        if parsed.fetch_artists && !encoded_artist.is_empty() {
            let art_path = format!("/search?q={encoded_artist}&type=artist&limit=5");
            if let Ok(resp) = self.get_json::<SearchResponse>(&art_path).await {
                if let Some(art_page) = resp.artists {
                    for a in art_page.items.into_iter().flatten() {
                        if let Some(summary) = a.into_summary() {
                            artists.push(summary);
                        }
                    }
                }
            }
        }

        let tracks = self.search(raw_query).await?;
        Ok(SearchOutput { tracks, artists })
    }

    /// Fallback track lookup for an artist when `librespot` metadata is unavailable.
    pub async fn search_artist_tracks(&self, artist_name: &str) -> Result<Vec<Track>> {
        let clean = artist_name.trim();
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        let q = format!("artist:\"{clean}\"");
        let encoded = url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>();
        let path = format!("/search?q={encoded}&type=track&limit=10");
        let resp: SearchResponse = self.get_json(&path).await?;
        let mut tracks = Vec::new();
        if let Some(tr_page) = resp.tracks {
            for item in tr_page.items.into_iter().flatten() {
                if let Some(t) = item.into_track() {
                    tracks.push(t);
                }
            }
        }
        Ok(tracks)
    }

    /// Lightweight playlist lookup (used as fallback for Home mixes if `librespot` session is offline).
    pub async fn search_first_playlist(&self, query: &str) -> Option<Playlist> {
        let encoded = url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect::<String>();
        if encoded.is_empty() {
            return None;
        }
        let path = format!("/search?q={encoded}&type=playlist&limit=5");
        let resp: SearchResponse = self.get_json(&path).await.ok()?;
        let pl_page = resp.playlists?;
        for p in pl_page.items.into_iter().flatten() {
            if p.id.is_empty() || p.name.trim().is_empty() {
                continue;
            }
            let owner = p
                .owner
                .and_then(|o| o.display_name)
                .unwrap_or_else(|| "Spotify".to_string());
            let track_count = p.items.or(p.tracks).and_then(|t| t.total).unwrap_or(50);
            let cover_url = p
                .images
                .and_then(|imgs| imgs.into_iter().next().map(|i| i.url));
            return Some(Playlist {
                id: p.id,
                name: p.name,
                owner,
                track_count,
                cover_url,
            });
        }
        None
    }

    /// Fetches the user's Top Artists for generating personalized Artist Radio stations on Home v2.
    pub async fn top_artists(&self, limit: usize) -> Result<Vec<TopArtist>> {
        self.top_artists_with_range(limit, "short_term").await
    }

    pub async fn top_artists_with_range(
        &self,
        limit: usize,
        time_range: &str,
    ) -> Result<Vec<TopArtist>> {
        let clamped = limit.clamp(1, 50);
        let encoded_range =
            url::form_urlencoded::byte_serialize(time_range.as_bytes()).collect::<String>();
        let url = format!("{API_BASE}/me/top/artists?limit={clamped}&time_range={encoded_range}");
        let resp = self
            .send_with_retry("GET", &url, |http, u| http.get(u))
            .await
            .context("Failed to fetch top artists")?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!("Top artists API error ({status}): {body}"));
        }
        let val: serde_json::Value = serde_json::from_str(&body)?;
        let mut out = Vec::new();
        if let Some(items) = val.get("items").and_then(|v| v.as_array()) {
            for item in items {
                let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
                    continue;
                };
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown Artist")
                    .to_string();
                let uri = item
                    .get("uri")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .unwrap_or_else(|| format!("spotify:artist:{id}"));
                let image_url = item
                    .get("images")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|img| img.get("url"))
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let genres = item
                    .get("genres")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|g| g.as_str().map(|s| s.trim().to_lowercase()))
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                out.push(TopArtist {
                    id: id.to_string(),
                    name,
                    uri,
                    image_url,
                    genres,
                });
            }
        }
        Ok(out)
    }

    /// Lists available Spotify Connect devices via `GET /v1/me/player/devices`.
    pub async fn devices(&self) -> Result<Vec<SpotifyDevice>> {
        let url = format!("{API_BASE}/me/player/devices");
        let resp = self
            .send_with_retry("GET", &url, |http, u| http.get(u))
            .await
            .context("Failed to fetch Spotify Connect devices")?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!("Devices API error ({status}): {body}"));
        }
        let val: serde_json::Value = serde_json::from_str(&body)?;
        let mut out = Vec::new();
        if let Some(arr) = val.get("devices").and_then(|v| v.as_array()) {
            for d in arr {
                let Some(id) = d.get("id").and_then(|v| v.as_str()) else {
                    continue;
                };
                let name = d
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Spotify Device")
                    .to_string();
                let device_type = d
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Computer")
                    .to_string();
                let is_active = d
                    .get("is_active")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let volume_percent = d
                    .get("volume_percent")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32);
                out.push(SpotifyDevice {
                    id: id.to_string(),
                    name,
                    device_type,
                    is_active,
                    volume_percent,
                });
            }
        }
        Ok(out)
    }

    /// Transfers active Spotify Connect playback to `device_id` via `PUT /v1/me/player`.
    pub async fn transfer_playback(&self, device_id: &str) -> Result<()> {
        let url = format!("{API_BASE}/me/player");
        let payload = serde_json::json!({
            "device_ids": [device_id],
            "play": true
        });
        let resp = self
            .send_with_retry("PUT", &url, |http, u| http.put(u).json(&payload))
            .await
            .context("Failed to transfer playback")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Transfer playback failed ({status}): {body}"));
        }
        Ok(())
    }
}

pub fn is_artist_only_query(raw: &str) -> bool {
    parse_search_modifiers(raw).artist_mode
}

struct ParsedSearch {
    spotify_query: String,
    playlist_mode: bool,
    artist_mode: bool,
    fetch_artists: bool,
    artist_query: String,
}

/// Parses SpotitUI-style modifiers: `-p` (playlist), `-s`/`-t` (song/track), `-a` (artist), `-b` (album).
fn parse_search_modifiers(raw: &str) -> ParsedSearch {
    let tokens = tokenize_quotes(raw);
    let mut playlist_mode = false;
    let mut track_part = Vec::new();
    let mut artist_part = Vec::new();
    let mut album_part = Vec::new();
    let mut free_part = Vec::new();

    let mut current_flag: Option<&str> = None;
    for tok in &tokens {
        match tok.as_str() {
            "-p" | "--playlist" => {
                playlist_mode = true;
                current_flag = Some("p");
            }
            "-s" | "-t" | "--song" | "--track" => current_flag = Some("t"),
            "-a" | "--artist" | "--author" => current_flag = Some("a"),
            "-b" | "--album" => current_flag = Some("b"),
            val => match current_flag {
                Some("t") => track_part.push(val.to_string()),
                Some("a") => artist_part.push(val.to_string()),
                Some("b") => album_part.push(val.to_string()),
                _ => free_part.push(val.to_string()),
            },
        }
    }

    let artist_only = !playlist_mode
        && !artist_part.is_empty()
        && track_part.is_empty()
        && album_part.is_empty()
        && free_part.is_empty();
    let fetch_artists = !playlist_mode && track_part.is_empty() && album_part.is_empty();
    let artist_query = if !artist_part.is_empty() {
        artist_part.join(" ")
    } else {
        free_part.join(" ")
    };

    let mut parts = Vec::new();
    if !free_part.is_empty() {
        parts.push(free_part.join(" "));
    }
    if !track_part.is_empty() {
        parts.push(format!("track:\"{}\"", track_part.join(" ")));
    }
    if !artist_part.is_empty() {
        parts.push(format!("artist:\"{}\"", artist_part.join(" ")));
    }
    if !album_part.is_empty() {
        parts.push(format!("album:\"{}\"", album_part.join(" ")));
    }

    ParsedSearch {
        spotify_query: if parts.is_empty() {
            raw.trim().to_string()
        } else {
            parts.join(" ")
        },
        playlist_mode,
        artist_mode: artist_only,
        fetch_artists,
        artist_query,
    }
}

fn tokenize_quotes(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !buf.is_empty() {
                    out.push(std::mem::take(&mut buf));
                }
            }
            c => buf.push(c),
        }
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

fn parse_embed_next_data(html: &str, playlist_id: &str) -> Vec<Track> {
    let Some(marker_pos) = html.find("__NEXT_DATA__") else {
        return Vec::new();
    };
    let after_marker = &html[marker_pos..];
    let Some(gt_pos) = after_marker.find('>') else {
        return Vec::new();
    };
    let json_start = &after_marker[gt_pos + 1..];
    let Some(end_pos) = json_start.find("</script>") else {
        return Vec::new();
    };
    let raw_json = &json_start[..end_pos];

    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_json) else {
        return Vec::new();
    };

    let Some(entity) = val
        .pointer("/props/pageProps/state/data/entity")
    else {
        return Vec::new();
    };

    let pl_name = entity
        .get("name")
        .or_else(|| entity.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("Playlist");

    let Some(list) = entity.get("trackList").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut tracks = Vec::with_capacity(list.len());
    for (idx, item) in list.iter().enumerate() {
        let uri = item
            .get("uri")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if uri.is_empty() {
            continue;
        }
        let id = uri
            .rsplit(':')
            .next()
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{playlist_id}_{idx}"));
        let name = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown Track")
            .to_string();
        let artists = item
            .get("subtitle")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .replace('\u{00a0}', " ");
        let duration_ms = item
            .get("duration")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;

        tracks.push(Track {
            id,
            uri,
            name,
            artists,
            album: pl_name.to_string(),
            duration_ms,
            cover_url: None,
        });
    }
    tracks
}

#[derive(Deserialize)]
struct Paging<T> {
    #[serde(default = "Vec::new")]
    items: Vec<T>,
    next: Option<String>,
    total: Option<usize>,
}

/// Handles both Spotify 2026 `"item"` wrapper field and legacy `"track"` wrapper field.
#[derive(Deserialize)]
struct WrappedTrackItem {
    item: Option<ApiTrack>,
    track: Option<ApiTrack>,
}

impl WrappedTrackItem {
    fn into_track(self) -> Option<Track> {
        self.item.or(self.track).and_then(ApiTrack::into_track)
    }
}

#[derive(Deserialize)]
struct SearchResponse {
    tracks: Option<Paging<Option<ApiTrack>>>,
    playlists: Option<Paging<Option<ApiPlaylist>>>,
    artists: Option<Paging<Option<ApiFullArtist>>>,
}

#[derive(Deserialize)]
struct ApiFollowers {
    total: Option<u64>,
}

#[derive(Deserialize)]
struct ApiFullArtist {
    id: Option<String>,
    uri: Option<String>,
    name: Option<String>,
    images: Option<Vec<ApiImage>>,
    genres: Option<Vec<String>>,
    followers: Option<ApiFollowers>,
}

impl ApiFullArtist {
    fn into_summary(self) -> Option<ArtistSummary> {
        let name = self.name?.trim().to_string();
        if name.is_empty() {
            return None;
        }
        let id = self.id.or_else(|| {
            self.uri
                .as_deref()
                .and_then(|u| u.rsplit(':').next().map(|s| s.to_string()))
        })?;
        let uri = self.uri.unwrap_or_else(|| format!("spotify:artist:{id}"));
        let image_url = self.images.and_then(|imgs| {
            imgs.get(1)
                .or_else(|| imgs.first())
                .map(|i| i.url.clone())
        });
        let genres = self
            .genres
            .unwrap_or_default()
            .into_iter()
            .filter(|g| !g.trim().is_empty())
            .collect();
        let followers = self.followers.and_then(|f| f.total);
        Some(ArtistSummary {
            id,
            uri,
            name,
            image_url,
            genres,
            followers,
        })
    }
}

#[derive(Deserialize)]
struct ApiPlaylist {
    id: String,
    name: String,
    owner: Option<ApiOwner>,
    /// New 2026 Spotify Web API field
    items: Option<ApiTrackCount>,
    /// Legacy Spotify Web API field
    tracks: Option<ApiTrackCount>,
    images: Option<Vec<ApiImage>>,
}

#[derive(Deserialize)]
struct ApiOwner {
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct ApiTrackCount {
    total: Option<u32>,
}

#[derive(Deserialize)]
struct ApiImage {
    url: String,
}

#[derive(Deserialize)]
struct ApiArtist {
    name: String,
}

#[derive(Deserialize)]
struct ApiAlbum {
    name: Option<String>,
    images: Option<Vec<ApiImage>>,
}

#[derive(Deserialize)]
struct ApiShow {
    name: Option<String>,
}

#[derive(Deserialize)]
struct ApiTrack {
    id: Option<String>,
    uri: Option<String>,
    name: Option<String>,
    duration_ms: Option<u32>,
    artists: Option<Vec<ApiArtist>>,
    album: Option<ApiAlbum>,
    show: Option<ApiShow>,
}

impl ApiTrack {
    fn into_track(self) -> Option<Track> {
        let name = self.name?.trim().to_string();
        if name.is_empty() {
            return None;
        }
        let id = self.id.or_else(|| {
            self.uri
                .as_deref()
                .and_then(|u| u.rsplit(':').next().map(|s| s.to_string()))
        })?;
        let uri = self.uri.unwrap_or_else(|| format!("spotify:track:{id}"));

        let mut artists = self
            .artists
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.name)
            .collect::<Vec<_>>()
            .join(", ");

        let show_name = self.show.and_then(|s| s.name).unwrap_or_default();
        if artists.is_empty() && !show_name.is_empty() {
            artists = show_name.clone();
        }

        let (album, cover_url) = match self.album {
            Some(a) => (
                a.name.unwrap_or(show_name),
                a.images.and_then(|mut imgs| imgs.pop().map(|i| i.url)),
            ),
            None => (show_name, None),
        };

        Some(Track {
            id,
            uri,
            name,
            artists,
            album,
            duration_ms: self.duration_ms.unwrap_or(0),
            cover_url,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_new_2026_item_wrapper_and_legacy_track_wrapper() {
        let json_2026 = r#"{
            "items": [{
                "added_at": "2026-10-01T00:00:00Z",
                "item": {
                    "id": "abc123",
                    "uri": "spotify:track:abc123",
                    "name": "Midnight City",
                    "duration_ms": 243000,
                    "artists": [{"name": "M83"}],
                    "album": {"name": "Hurry Up, We're Dreaming"}
                }
            }],
            "total": 542
        }"#;
        let page: Paging<WrappedTrackItem> = serde_json::from_str(json_2026).unwrap();
        assert_eq!(page.total, Some(542));
        let track = page.items.into_iter().next().unwrap().into_track().unwrap();
        assert_eq!(track.name, "Midnight City");
        assert_eq!(track.artists, "M83");
    }

    #[test]
    fn parses_2026_playlist_items_total() {
        let json_pl = r#"{
            "id": "pl_1",
            "name": "Synthwave",
            "owner": {"display_name": "Serhii"},
            "items": {"total": 128}
        }"#;
        let pl: ApiPlaylist = serde_json::from_str(json_pl).unwrap();
        let count = pl.items.or(pl.tracks).and_then(|t| t.total).unwrap_or(0);
        assert_eq!(count, 128);
    }

    #[test]
    fn parses_search_modifiers() {
        let m1 = parse_search_modifiers("-p \"Daily Mix\"");
        assert!(m1.playlist_mode);
        assert_eq!(m1.spotify_query, "Daily Mix");

        let m2 = parse_search_modifiers("-a \"Daft Punk\" -s Veridis");
        assert!(!m2.playlist_mode);
        assert!(m2.spotify_query.contains("artist:\"Daft Punk\""));
        assert!(m2.spotify_query.contains("track:\"Veridis\""));
    }

    #[test]
    fn parses_search_artist_response_with_partial_fields() {
        let json = r#"{
            "artists": {
                "items": [
                    {
                        "id": "63MQldklfxkjYDoUE4Tppz",
                        "uri": "spotify:artist:63MQldklfxkjYDoUE4Tppz",
                        "name": "M83",
                        "images": [{"url": "https://i.scdn.co/image/m83"}],
                        "genres": ["french shoegaze", "synthwave"],
                        "followers": {"total": 3420000}
                    },
                    {
                        "id": "partial123",
                        "name": "Minimal Artist"
                    },
                    null
                ],
                "total": 2
            }
        }"#;
        let resp: SearchResponse = serde_json::from_str(json).unwrap();
        let artists: Vec<ArtistSummary> = resp
            .artists
            .unwrap()
            .items
            .into_iter()
            .flatten()
            .filter_map(ApiFullArtist::into_summary)
            .collect();
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[0].name, "M83");
        assert_eq!(artists[0].followers, Some(3_420_000));
        assert_eq!(artists[0].genres.len(), 2);
        assert_eq!(artists[1].uri, "spotify:artist:partial123");
        assert_eq!(artists[1].image_url, None);
        assert_eq!(artists[1].followers, None);
        assert!(artists[1].genres.is_empty());
    }

    #[test]
    fn parses_artist_only_modifier_flag() {
        let m1 = parse_search_modifiers("-a M83");
        assert!(m1.artist_mode);
        assert_eq!(m1.artist_query, "M83");

        let m2 = parse_search_modifiers("-a \"Daft Punk\" -s Veridis");
        assert!(!m2.artist_mode);
        assert!(!m2.fetch_artists);

        assert!(is_artist_only_query("-a M83"));
        assert!(!is_artist_only_query("k-pop"));
        assert!(!is_artist_only_query("post-punk"));
        assert!(!is_artist_only_query("-s Midnight"));
        assert!(!is_artist_only_query("-b Fantasy"));
        assert!(parse_search_modifiers("M83").fetch_artists);
        assert!(!parse_search_modifiers("-s Midnight").fetch_artists);
        assert!(!parse_search_modifiers("-b Fantasy").fetch_artists);
    }

    #[test]
    fn restricts_bearer_token_to_spotify_api_host() {
        assert!(is_spotify_api_url("https://api.spotify.com/v1/me"));
        assert!(is_spotify_api_url("https://API.SPOTIFY.COM/v1/me/tracks"));
        assert!(!is_spotify_api_url("http://api.spotify.com/v1/me"));
        assert!(!is_spotify_api_url("https://evil.example.com/v1/me"));
        assert!(!is_spotify_api_url("https://api.spotify.com.evil.example/v1/me"));
        assert!(!is_spotify_api_url("not-a-url"));
    }

    #[test]
    fn encodes_user_id_path_segment() {
        assert_eq!(encode_path_segment("simple_id"), "simple_id");
        assert_eq!(encode_path_segment("a b/c?d#e"), "a%20b%2Fc%3Fd%23e");
    }
}
