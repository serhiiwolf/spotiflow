use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub client_id: Option<String>,
    pub redirect_uri: String,
    pub device_name: String,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppConfig {
    pub fn load() -> Result<Self> {
        // Load .env from current working directory or exe parent if present
        let _ = dotenvy::dotenv();

        let proj_dirs = ProjectDirs::from("dev", "spotiflow", "Spotiflow")
            .context("Failed to determine OS application directories")?;

        let data_dir = proj_dirs.data_local_dir().to_path_buf();
        let cache_dir = proj_dirs.cache_dir().to_path_buf();

        std::fs::create_dir_all(&data_dir)
            .with_context(|| format!("Failed to create data dir {}", data_dir.display()))?;
        std::fs::create_dir_all(&cache_dir)
            .with_context(|| format!("Failed to create cache dir {}", cache_dir.display()))?;
        std::fs::create_dir_all(cache_dir.join("covers"))?;

        // Support both SPOTIFY_CLIENT_ID and legacy SPOTIPY_CLIENT_ID
        let client_id = std::env::var("SPOTIFY_CLIENT_ID")
            .or_else(|_| std::env::var("SPOTIPY_CLIENT_ID"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.contains("your_spotify_client_id"));

        let redirect_uri = std::env::var("SPOTIFY_REDIRECT_URI")
            .or_else(|_| std::env::var("SPOTIPY_REDIRECT_URI"))
            .unwrap_or_else(|_| "http://127.0.0.1:8888/callback".to_string());

        let device_name = std::env::var("SPOTIFLOW_DEVICE_NAME")
            .unwrap_or_else(|_| "cmdplayer".to_string());

        Ok(Self {
            client_id,
            redirect_uri,
            device_name,
            data_dir,
            cache_dir,
        })
    }

    pub fn librespot_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("librespot")
    }

    pub fn covers_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("covers")
    }

    pub fn web_api_token_path(&self) -> PathBuf {
        self.data_dir.join("web_api_token.json")
    }

    pub fn ui_prefs_path(&self) -> PathBuf {
        self.data_dir.join("ui_prefs.json")
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("spotiflow_cache.db")
    }
}
