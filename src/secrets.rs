use anyhow::Result;
use keyring::{Entry, Error as KeyringError};
use std::path::{Path, PathBuf};
use tracing::warn;

use crate::config::{atomic_write, AppConfig};

const SERVICE_NAME: &str = "dev.spotiflow.Spotiflow";
const KEY_WEB_API_TOKEN: &str = "web_api_token";
const KEY_LIBRESPOT_CREDENTIALS: &str = "librespot_credentials";

/// Windows Credential Manager caps credential blobs at 2,560 bytes (`5 * 512`),
/// and `keyring` stores passwords as UTF-16LE.
const WIN_CRED_MAX_BYTES: usize = 2560;

pub fn librespot_credentials_path(config: &AppConfig) -> PathBuf {
    config.librespot_cache_dir().join("credentials.json")
}

pub fn load_web_token(legacy_path: &Path) -> Option<String> {
    load_with_migration(&OsKeyring, KEY_WEB_API_TOKEN, legacy_path)
}

pub fn save_web_token(secret: &str, legacy_path: &Path) -> Result<()> {
    save_with_fallback(&OsKeyring, KEY_WEB_API_TOKEN, secret, legacy_path)
}

pub fn load_librespot_credentials(legacy_path: &Path) -> Option<String> {
    load_with_migration(&OsKeyring, KEY_LIBRESPOT_CREDENTIALS, legacy_path)
}

pub fn save_librespot_credentials(secret: &str, legacy_path: &Path) -> Result<()> {
    save_with_fallback(&OsKeyring, KEY_LIBRESPOT_CREDENTIALS, secret, legacy_path)
}

pub fn has_librespot_credentials(config: &AppConfig) -> bool {
    let legacy_path = librespot_credentials_path(config);
    load_with_migration(&OsKeyring, KEY_LIBRESPOT_CREDENTIALS, &legacy_path).is_some()
}

pub fn clear_all(config: &AppConfig) {
    delete_with_legacy(&OsKeyring, KEY_WEB_API_TOKEN, &config.web_api_token_path());
    delete_with_legacy(
        &OsKeyring,
        KEY_LIBRESPOT_CREDENTIALS,
        &librespot_credentials_path(config),
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ReadResult {
    Found(String),
    Missing,
    Unavailable(String),
}

trait SecretBackend {
    fn get(&self, key: &str) -> ReadResult;
    fn set(&self, key: &str, secret: &str) -> std::result::Result<(), String>;
    fn delete(&self, key: &str);
}

struct OsKeyring;

impl SecretBackend for OsKeyring {
    fn get(&self, key: &str) -> ReadResult {
        let entry = match Entry::new(SERVICE_NAME, key) {
            Ok(e) => e,
            Err(e) => return ReadResult::Unavailable(e.to_string()),
        };
        match entry.get_password() {
            Ok(value) => ReadResult::Found(value),
            Err(KeyringError::NoEntry) => ReadResult::Missing,
            Err(e) => ReadResult::Unavailable(e.to_string()),
        }
    }

    fn set(&self, key: &str, secret: &str) -> std::result::Result<(), String> {
        #[cfg(windows)]
        {
            let utf16_bytes = secret.encode_utf16().count().saturating_mul(2);
            if utf16_bytes > WIN_CRED_MAX_BYTES {
                return Err(format!(
                    "secret exceeds Windows Credential Manager limit ({utf16_bytes} > {WIN_CRED_MAX_BYTES} bytes)"
                ));
            }
        }
        let entry = Entry::new(SERVICE_NAME, key).map_err(|e| e.to_string())?;
        entry.set_password(secret).map_err(|e| e.to_string())
    }

    fn delete(&self, key: &str) {
        if let Ok(entry) = Entry::new(SERVICE_NAME, key) {
            match entry.delete_credential() {
                Ok(()) | Err(KeyringError::NoEntry) => {}
                Err(e) => warn!("Failed to delete OS keyring entry '{key}': {e}"),
            }
        }
    }
}

fn load_with_migration(backend: &dyn SecretBackend, key: &str, legacy_path: &Path) -> Option<String> {
    match backend.get(key) {
        ReadResult::Found(value) => return Some(value),
        ReadResult::Unavailable(reason) => {
            warn!("OS keyring unavailable for '{key}', falling back to disk: {reason}");
            return std::fs::read_to_string(legacy_path).ok();
        }
        ReadResult::Missing => {}
    }

    // One-time migration from legacy plaintext file into OS keyring.
    let legacy = std::fs::read_to_string(legacy_path).ok()?;
    match backend.set(key, &legacy) {
        Ok(()) => {
            let _ = std::fs::remove_file(legacy_path);
        }
        Err(reason) => {
            warn!("Could not migrate '{key}' to OS keyring, keeping file fallback: {reason}");
        }
    }
    Some(legacy)
}

fn save_with_fallback(
    backend: &dyn SecretBackend,
    key: &str,
    secret: &str,
    legacy_path: &Path,
) -> Result<()> {
    match backend.set(key, secret) {
        Ok(()) => {
            let _ = std::fs::remove_file(legacy_path);
            Ok(())
        }
        Err(reason) => {
            warn!("OS keyring save failed for '{key}', falling back to disk: {reason}");
            let res = atomic_write(legacy_path, secret.as_bytes());
            if res.is_ok() {
                backend.delete(key);
            }
            res
        }
    }
}

fn delete_with_legacy(backend: &dyn SecretBackend, key: &str, legacy_path: &Path) {
    backend.delete(key);
    let _ = std::fs::remove_file(legacy_path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    struct MockKeyring {
        data: RefCell<HashMap<String, String>>,
        fail_get: Option<String>,
        fail_set: Option<String>,
    }

    impl MockKeyring {
        fn new() -> Self {
            Self {
                data: RefCell::new(HashMap::new()),
                fail_get: None,
                fail_set: None,
            }
        }
    }

    impl SecretBackend for MockKeyring {
        fn get(&self, key: &str) -> ReadResult {
            if let Some(ref err) = self.fail_get {
                return ReadResult::Unavailable(err.clone());
            }
            match self.data.borrow().get(key) {
                Some(v) => ReadResult::Found(v.clone()),
                None => ReadResult::Missing,
            }
        }

        fn set(&self, key: &str, secret: &str) -> std::result::Result<(), String> {
            if let Some(ref err) = self.fail_set {
                return Err(err.clone());
            }
            self.data
                .borrow_mut()
                .insert(key.to_string(), secret.to_string());
            Ok(())
        }

        fn delete(&self, key: &str) {
            self.data.borrow_mut().remove(key);
        }
    }

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "spotiflow_secrets_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn migrates_legacy_file_and_removes_it() {
        let path = temp_path("web_api_token.json");
        std::fs::write(&path, "{\"access_token\":\"abc\"}").unwrap();
        let backend = MockKeyring::new();

        let loaded = load_with_migration(&backend, KEY_WEB_API_TOKEN, &path);
        assert_eq!(loaded.as_deref(), Some("{\"access_token\":\"abc\"}"));
        assert!(!path.exists());
        assert_eq!(
            backend.data.borrow().get(KEY_WEB_API_TOKEN).map(String::as_str),
            Some("{\"access_token\":\"abc\"}")
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn keeps_legacy_file_when_keyring_save_fails_during_migration() {
        let path = temp_path("web_api_token.json");
        std::fs::write(&path, "{\"access_token\":\"abc\"}").unwrap();
        let mut backend = MockKeyring::new();
        backend.fail_set = Some("too large".to_string());

        let loaded = load_with_migration(&backend, KEY_WEB_API_TOKEN, &path);
        assert_eq!(loaded.as_deref(), Some("{\"access_token\":\"abc\"}"));
        assert!(path.exists());

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn save_falls_back_to_disk_when_keyring_unavailable() {
        let path = temp_path("web_api_token.json");
        let mut backend = MockKeyring::new();
        backend.fail_set = Some("no daemon".to_string());

        save_with_fallback(&backend, KEY_WEB_API_TOKEN, "{\"ok\":true}", &path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"ok\":true}");

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn save_fallback_deletes_stale_keyring_entry() {
        let path = temp_path("web_api_token.json");
        let mut backend = MockKeyring::new();
        backend
            .data
            .borrow_mut()
            .insert(KEY_WEB_API_TOKEN.to_string(), "stale".to_string());
        backend.fail_set = Some("too large".to_string());

        save_with_fallback(&backend, KEY_WEB_API_TOKEN, "newer", &path).unwrap();
        assert!(!backend.data.borrow().contains_key(KEY_WEB_API_TOKEN));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "newer");
        assert_eq!(
            load_with_migration(&backend, KEY_WEB_API_TOKEN, &path).as_deref(),
            Some("newer")
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn save_removes_legacy_file_when_keyring_succeeds() {
        let path = temp_path("web_api_token.json");
        std::fs::write(&path, "old").unwrap();
        let backend = MockKeyring::new();

        save_with_fallback(&backend, KEY_WEB_API_TOKEN, "new", &path).unwrap();
        assert!(!path.exists());
        assert_eq!(
            backend.data.borrow().get(KEY_WEB_API_TOKEN).map(String::as_str),
            Some("new")
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn delete_clears_both_keyring_and_legacy_file() {
        let path = temp_path("credentials.json");
        std::fs::write(&path, "old").unwrap();
        let backend = MockKeyring::new();
        backend
            .data
            .borrow_mut()
            .insert(KEY_LIBRESPOT_CREDENTIALS.to_string(), "stored".to_string());

        delete_with_legacy(&backend, KEY_LIBRESPOT_CREDENTIALS, &path);
        assert!(!path.exists());
        assert!(!backend.data.borrow().contains_key(KEY_LIBRESPOT_CREDENTIALS));

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
