use anyhow::{anyhow, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

const TOKEN_ENDPOINT: &str = "https://accounts.spotify.com/api/token";
const AUTHORIZE_ENDPOINT: &str = "https://accounts.spotify.com/authorize";

const WEB_API_SCOPES: &str =
    "user-library-read user-library-modify playlist-read-private playlist-read-collaborative playlist-modify-public playlist-modify-private user-read-private user-read-playback-state user-modify-playback-state user-read-currently-playing user-read-recently-played user-top-read";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedWebToken {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: u64,
}

impl SavedWebToken {
    pub fn is_valid(&self) -> bool {
        now_epoch().saturating_add(60) < self.expires_at
    }

    pub fn load(path: &Path) -> Option<Self> {
        let data = crate::secrets::load_web_token(path)?;
        serde_json::from_str(&data).ok()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        crate::secrets::save_web_token(&json, path)
            .with_context(|| format!("Failed to save Web API token (fallback: {})", path.display()))
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
}

pub async fn get_or_refresh_token(
    client_id: &str,
    token_path: &Path,
) -> Result<Option<String>> {
    let Some(saved) = SavedWebToken::load(token_path) else {
        return Ok(None);
    };

    if saved.is_valid() {
        return Ok(Some(saved.access_token));
    }

    let Some(refresh_token) = saved.refresh_token.as_deref() else {
        return Ok(None);
    };

    let refreshed = refresh_access_token(client_id, refresh_token).await?;
    refreshed.save(token_path)?;
    Ok(Some(refreshed.access_token))
}

/// Forces a token refresh even if the locally cached `expires_at` has not elapsed yet
/// (used when Spotify returns `401 Unauthorized`).
pub async fn force_refresh_token(client_id: &str, token_path: &Path) -> Result<Option<String>> {
    let Some(saved) = SavedWebToken::load(token_path) else {
        return Ok(None);
    };
    let Some(refresh_token) = saved.refresh_token.as_deref() else {
        return Ok(None);
    };
    let refreshed = refresh_access_token(client_id, refresh_token).await?;
    refreshed.save(token_path)?;
    Ok(Some(refreshed.access_token))
}

pub async fn authorize_pkce_interactive(
    client_id: &str,
    redirect_uri: &str,
    token_path: &Path,
) -> Result<String> {
    let parsed_redirect =
        Url::parse(redirect_uri).context("Invalid SPOTIFY_REDIRECT_URI format")?;
    let host = parsed_redirect
        .host_str()
        .ok_or_else(|| anyhow!("Redirect URI must include host"))?;
    let port = parsed_redirect.port_or_known_default().unwrap_or(8889);
    let bind_addr = format!("{host}:{port}");

    let listener = TcpListener::bind(&bind_addr)
        .await
        .with_context(|| format!("Failed to bind OAuth callback listener on {bind_addr}"))?;

    let verifier = random_url_safe(64);
    let challenge = pkce_challenge(&verifier);
    let state = random_url_safe(24);

    let mut auth_url = Url::parse(AUTHORIZE_ENDPOINT)?;
    auth_url
        .query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &challenge)
        .append_pair("scope", WEB_API_SCOPES)
        .append_pair("state", &state);

    open::that(auth_url.as_str()).context("Failed to open system browser for Spotify OAuth")?;

    let code = tokio::time::timeout(
        std::time::Duration::from_secs(180),
        wait_for_callback(listener, &state),
    )
    .await
    .map_err(|_| anyhow!("Timed out waiting for Spotify OAuth callback (180s)"))??;

    let token = exchange_code(client_id, redirect_uri, &code, &verifier).await?;
    token.save(token_path)?;
    Ok(token.access_token)
}

async fn wait_for_callback(listener: TcpListener, expected_state: &str) -> Result<String> {
    loop {
        let (mut socket, _) = listener.accept().await?;
        let mut buf = [0u8; 4096];
        let n = match tokio::time::timeout(
            std::time::Duration::from_secs(10),
            socket.read(&mut buf),
        )
        .await
        {
            Ok(Ok(n)) => n,
            Ok(Err(_)) | Err(_) => continue,
        };
        if n == 0 {
            continue;
        }
        let req = String::from_utf8_lossy(&buf[..n]);
        let first_line = req.lines().next().unwrap_or_default();
        let path = first_line.split_whitespace().nth(1).unwrap_or("/");

        // Ignore favicon requests
        if path.starts_with("/favicon") {
            let _ = socket
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            continue;
        }

        let Ok(dummy) = Url::parse(&format!("http://127.0.0.1{path}")) else {
            let _ = socket
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            continue;
        };
        let mut code = None;
        let mut state = None;
        let mut error = None;

        for (k, v) in dummy.query_pairs() {
            match k.as_ref() {
                "code" => code = Some(v.into_owned()),
                "state" => state = Some(v.into_owned()),
                "error" => error = Some(v.into_owned()),
                _ => {}
            }
        }

        if error.is_none() && code.is_none() && state.is_none() {
            let _ = socket
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            continue;
        }

        if state.as_deref() != Some(expected_state) {
            let _ = socket
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 13\r\nConnection: close\r\n\r\nInvalid state")
                .await;
            continue;
        }

        if let Some(err) = error {
            let escaped = escape_html(&err);
            let body = format!(
                "<html><body style='background:#121212;color:#f87171;font-family:sans-serif;padding:40px'><h2>Spotify authorization failed</h2><p>{escaped}</p></body></html>"
            );
            let resp = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            return Err(anyhow!("Spotify returned OAuth error: {err}"));
        }

        if let Some(auth_code) = code {
            let body = "<html><body style='background:#0f0f12;color:#e4e4e7;font-family:sans-serif;padding:48px;text-align:center'><h2 style='color:#1db954'>Spotiflow authorized!</h2><p>You can close this browser tab and return to Spotiflow.</p></body></html>";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            return Ok(auth_code);
        }

        let _ = socket
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 26\r\nConnection: close\r\n\r\nMissing authorization code")
            .await;
    }
}

async fn exchange_code(
    client_id: &str,
    redirect_uri: &str,
    code: &str,
    verifier: &str,
) -> Result<SavedWebToken> {
    let http = Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .context("Failed to build HTTP client")?;
    let resp = http
        .post(TOKEN_ENDPOINT)
        .form(&[
            ("client_id", client_id),
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier),
        ])
        .send()
        .await
        .context("Failed to exchange Spotify OAuth code")?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(anyhow!("Token exchange failed ({status}): {text}"));
    }

    let parsed: TokenResponse = resp.json().await?;
    Ok(SavedWebToken {
        access_token: parsed.access_token,
        refresh_token: parsed.refresh_token,
        expires_at: now_epoch().saturating_add(parsed.expires_in),
    })
}

async fn refresh_access_token(client_id: &str, refresh_token: &str) -> Result<SavedWebToken> {
    let http = Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .context("Failed to build HTTP client")?;
    let resp = http
        .post(TOKEN_ENDPOINT)
        .form(&[
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ])
        .send()
        .await
        .context("Failed to refresh Spotify Web API token")?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(anyhow!("Token refresh failed ({status}): {text}"));
    }

    let parsed: TokenResponse = resp.json().await?;
    Ok(SavedWebToken {
        access_token: parsed.access_token,
        refresh_token: parsed
            .refresh_token
            .or_else(|| Some(refresh_token.to_string())),
        expires_at: now_epoch().saturating_add(parsed.expires_in),
    })
}

fn random_url_safe(num_bytes: usize) -> String {
    let mut bytes = vec![0u8; num_bytes];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_html_neutralizes_script_injection() {
        assert_eq!(
            escape_html("<script>alert(\"x\" & 'y')</script>"),
            "&lt;script&gt;alert(&quot;x&quot; &amp; &#x27;y&#x27;)&lt;/script&gt;"
        );
    }
}
