use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::path::PathBuf;

pub const DEFAULT_REDIRECT_URI: &str = "http://127.0.0.1:8889/callback";
pub const DEFAULT_DEVICE_NAME: &str = "Spotiflow";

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
        // Load .env from current working directory and/or beside the executable
        // (`dotenvy` preserves already-set env vars, so CWD/process env takes precedence).
        let _ = dotenvy::dotenv();
        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(exe_dir) = exe_path.parent() {
                let exe_env = exe_dir.join(".env");
                if exe_env.is_file() {
                    let _ = dotenvy::from_path(&exe_env);
                }
            }
        }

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
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_REDIRECT_URI.to_string());

        let device_name = std::env::var("SPOTIFLOW_DEVICE_NAME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_DEVICE_NAME.to_string());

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

    pub fn log_path(&self) -> PathBuf {
        self.data_dir.join("spotiflow.log")
    }
}

pub fn atomic_write(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create directory {}", parent.display()))?;
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.{}.{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("spotiflow"),
        std::process::id(),
        stamp,
        seq
    );
    let tmp_path = path.with_file_name(tmp_name);
    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err)
            .with_context(|| format!("Failed to write temp file {}", tmp_path.display()));
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err)
            .with_context(|| format!("Failed to rename {} to {}", tmp_path.display(), path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_constants_match_env_example() {
        assert_eq!(DEFAULT_REDIRECT_URI, "http://127.0.0.1:8889/callback");
        assert_eq!(DEFAULT_DEVICE_NAME, "Spotiflow");
    }

    #[test]
    fn atomic_write_creates_dirs_and_cleans_tmp() {
        let base = std::env::temp_dir().join(format!(
            "spotiflow_atomic_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let target = base.join("nested").join("file.json");
        atomic_write(&target, b"{\"ok\":true}").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{\"ok\":true}");
        let leftover_tmp = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| {
                e.file_name()
                    .to_str()
                    .map(|n| n.ends_with(".tmp"))
                    .unwrap_or(false)
            });
        assert!(!leftover_tmp);
        let _ = std::fs::remove_dir_all(&base);
    }
}
