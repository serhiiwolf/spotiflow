use crate::models::{Playlist, Track};
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::Deserialize;

const API_BASE: &str = "https://api.spotify.com/v1";

#[derive(Clone)]
pub struct SpotifyWebApi {
    http: Client,
    access_token: String,
}

impl SpotifyWebApi {
    pub fn new(access_token: String) -> Self {
        let http = Client::builder()
            .user_agent("Spotiflow/0.1")
            .build()
            .expect("Failed to build HTTP client");
        Self { http, access_token }
    }

    pub fn set_token(&mut self, token: String) {
        self.access_token = token;
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T> {
        let url = if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{API_BASE}{path}")
        };

        let resp = self
            .http
            .get(&url)
            .bearer_auth(&self.access_token)
            .send()
            .await
            .with_context(|| format!("GET {url} failed"))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Spotify API HTTP {status}: {body}"));
        }

        resp.json::<T>()
            .await
            .with_context(|| format!("Failed to decode JSON from {url}"))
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

    pub async fn liked_songs(&self, limit: usize) -> Result<Vec<Track>> {
        let mut tracks = Vec::new();
        let page_size = limit.min(50);
        let mut next_url = Some(format!("/me/tracks?limit={page_size}"));

        while let Some(url) = next_url {
            let page: Paging<SavedTrackItem> = self.get_json(&url).await?;
            for item in page.items {
                if let Some(t) = item.track.into_track() {
                    tracks.push(t);
                    if tracks.len() >= limit {
                        return Ok(tracks);
                    }
                }
            }
            next_url = page.next;
        }
        Ok(tracks)
    }

    pub async fn playlists(&self) -> Result<Vec<Playlist>> {
        let mut out = Vec::new();
        let mut next_url = Some("/me/playlists?limit=50".to_string());

        while let Some(url) = next_url {
            let page: Paging<ApiPlaylist> = self.get_json(&url).await?;
            for p in page.items {
                out.push(Playlist {
                    id: p.id,
                    name: p.name,
                    owner: p
                        .owner
                        .and_then(|o| o.display_name)
                        .unwrap_or_else(|| "Spotify".to_string()),
                    track_count: p.tracks.map(|t| t.total).unwrap_or(0),
                    cover_url: p.images.and_then(|imgs| imgs.into_iter().next().map(|i| i.url)),
                });
            }
            next_url = page.next;
        }
        Ok(out)
    }

    pub async fn playlist_tracks(&self, playlist_id: &str, limit: usize) -> Result<Vec<Track>> {
        let mut out = Vec::new();
        let mut next_url = Some(format!("/playlists/{playlist_id}/tracks?limit=50"));

        while let Some(url) = next_url {
            let page: Paging<PlaylistTrackItem> = self.get_json(&url).await?;
            for item in page.items {
                if let Some(raw) = item.track {
                    if let Some(t) = raw.into_track() {
                        out.push(t);
                        if out.len() >= limit {
                            return Ok(out);
                        }
                    }
                }
            }
            next_url = page.next;
        }
        Ok(out)
    }

    pub async fn search_tracks(&self, query: &str, limit: usize) -> Result<Vec<Track>> {
        let encoded = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
        let path = format!("/search?q={encoded}&type=track&limit={}", limit.min(50));
        let resp: SearchResponse = self.get_json(&path).await?;
        let tracks = resp
            .tracks
            .map(|p| {
                p.items
                    .into_iter()
                    .filter_map(ApiTrack::into_track)
                    .collect()
            })
            .unwrap_or_default();
        Ok(tracks)
    }
}

#[derive(Deserialize)]
struct Paging<T> {
    items: Vec<T>,
    next: Option<String>,
}

#[derive(Deserialize)]
struct SavedTrackItem {
    track: ApiTrack,
}

#[derive(Deserialize)]
struct PlaylistTrackItem {
    track: Option<ApiTrack>,
}

#[derive(Deserialize)]
struct SearchResponse {
    tracks: Option<Paging<ApiTrack>>,
}

#[derive(Deserialize)]
struct ApiPlaylist {
    id: String,
    name: String,
    owner: Option<ApiOwner>,
    tracks: Option<ApiTrackCount>,
    images: Option<Vec<ApiImage>>,
}

#[derive(Deserialize)]
struct ApiOwner {
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct ApiTrackCount {
    total: u32,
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
    name: String,
    images: Option<Vec<ApiImage>>,
}

#[derive(Deserialize)]
struct ApiTrack {
    id: Option<String>,
    uri: Option<String>,
    name: Option<String>,
    duration_ms: Option<u32>,
    artists: Option<Vec<ApiArtist>>,
    album: Option<ApiAlbum>,
}

impl ApiTrack {
    fn into_track(self) -> Option<Track> {
        let id = self.id?;
        let uri = self.uri.unwrap_or_else(|| format!("spotify:track:{id}"));
        let name = self.name?;
        let artists = self
            .artists
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.name)
            .collect::<Vec<_>>()
            .join(", ");
        let (album, cover_url) = match self.album {
            Some(a) => (
                a.name,
                a.images.and_then(|mut imgs| imgs.pop().map(|i| i.url)),
            ),
            None => (String::new(), None),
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
