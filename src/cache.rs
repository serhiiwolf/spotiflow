use crate::models::{Playlist, Track};
use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use std::path::Path;

pub struct MetadataCache {
    conn: Connection,
}

impl MetadataCache {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)
            .with_context(|| format!("Failed to open SQLite cache at {}", path.display()))?;

        // WAL mode keeps reads non-blocking and lightweight
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;

            CREATE TABLE IF NOT EXISTS playlists (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                owner TEXT NOT NULL,
                track_count INTEGER NOT NULL,
                cover_url TEXT,
                sort_order INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS collection_tracks (
                collection_key TEXT NOT NULL,
                position INTEGER NOT NULL,
                id TEXT NOT NULL,
                uri TEXT NOT NULL,
                name TEXT NOT NULL,
                artists TEXT NOT NULL,
                album TEXT NOT NULL,
                duration_ms INTEGER NOT NULL,
                cover_url TEXT,
                PRIMARY KEY (collection_key, position)
            );
            ",
        )?;

        Ok(Self { conn })
    }

    pub fn save_playlists(&mut self, playlists: &[Playlist]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM playlists", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO playlists (id, name, owner, track_count, cover_url, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (idx, p) in playlists.iter().enumerate() {
                stmt.execute(params![
                    p.id,
                    p.name,
                    p.owner,
                    p.track_count,
                    p.cover_url,
                    idx as i64
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_playlists(&self) -> Result<Vec<Playlist>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, owner, track_count, cover_url
             FROM playlists
             ORDER BY sort_order ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Playlist {
                id: row.get(0)?,
                name: row.get(1)?,
                owner: row.get(2)?,
                track_count: row.get(3)?,
                cover_url: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn save_tracks(&mut self, collection_key: &str, tracks: &[Track]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM collection_tracks WHERE collection_key = ?1",
            params![collection_key],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO collection_tracks
                 (collection_key, position, id, uri, name, artists, album, duration_ms, cover_url)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for (idx, t) in tracks.iter().enumerate() {
                stmt.execute(params![
                    collection_key,
                    idx as i64,
                    t.id,
                    t.uri,
                    t.name,
                    t.artists,
                    t.album,
                    t.duration_ms,
                    t.cover_url
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_tracks(&self, collection_key: &str) -> Result<Vec<Track>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, uri, name, artists, album, duration_ms, cover_url
             FROM collection_tracks
             WHERE collection_key = ?1
             ORDER BY position ASC",
        )?;
        let rows = stmt.query_map(params![collection_key], |row| {
            Ok(Track {
                id: row.get(0)?,
                uri: row.get(1)?,
                name: row.get(2)?,
                artists: row.get(3)?,
                album: row.get(4)?,
                duration_ms: row.get(5)?,
                cover_url: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::MetadataCache;
    use crate::models::{Playlist, Track};

    #[test]
    fn round_trips_playlists_and_tracks() {
        let dir = std::env::temp_dir().join(format!("spotiflow-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("cache.db");

        let mut cache = MetadataCache::open(&db).unwrap();
        let playlists = vec![Playlist {
            id: "pl1".into(),
            name: "Focus".into(),
            owner: "serhii".into(),
            track_count: 1,
            cover_url: None,
        }];
        cache.save_playlists(&playlists).unwrap();
        assert_eq!(cache.load_playlists().unwrap(), playlists);

        let tracks = vec![Track {
            id: "t1".into(),
            uri: "spotify:track:t1".into(),
            name: "Track 1".into(),
            artists: "Artist".into(),
            album: "Album".into(),
            duration_ms: 185_000,
            cover_url: None,
        }];
        cache.save_tracks("liked", &tracks).unwrap();
        assert_eq!(cache.load_tracks("liked").unwrap(), tracks);

        drop(cache);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
