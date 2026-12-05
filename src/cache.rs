use crate::models::{HomeMix, HomeMixSource, Playlist, Track};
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

            CREATE TABLE IF NOT EXISTS home_mixes (
                sort_order INTEGER PRIMARY KEY,
                playlist_id TEXT NOT NULL,
                playlist_uri TEXT NOT NULL,
                title TEXT NOT NULL,
                subtitle TEXT NOT NULL,
                seed_badge TEXT NOT NULL,
                tag_label TEXT NOT NULL,
                monogram TEXT NOT NULL,
                track_count INTEGER NOT NULL,
                cover_url TEXT,
                source TEXT NOT NULL,
                updated_at INTEGER NOT NULL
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

    pub fn save_home_mixes(&mut self, mixes: &[HomeMix], updated_at: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM home_mixes", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO home_mixes
                 (sort_order, playlist_id, playlist_uri, title, subtitle, seed_badge, tag_label, monogram, track_count, cover_url, source, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for (idx, m) in mixes.iter().enumerate() {
                stmt.execute(params![
                    idx as i64,
                    m.playlist_id,
                    m.playlist_uri,
                    m.title,
                    m.subtitle,
                    m.seed_badge,
                    m.tag_label,
                    m.monogram,
                    m.track_count,
                    m.cover_url,
                    m.source.as_str(),
                    updated_at
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_home_mixes(&self) -> Result<(Vec<HomeMix>, Option<i64>)> {
        let mut stmt = self.conn.prepare(
            "SELECT playlist_id, playlist_uri, title, subtitle, seed_badge, tag_label, monogram, track_count, cover_url, source, updated_at
             FROM home_mixes
             ORDER BY sort_order ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let source_raw: String = row.get(9)?;
            let ts: i64 = row.get(10)?;
            Ok((
                HomeMix {
                    playlist_id: row.get(0)?,
                    playlist_uri: row.get(1)?,
                    title: row.get(2)?,
                    subtitle: row.get(3)?,
                    seed_badge: row.get(4)?,
                    tag_label: row.get(5)?,
                    monogram: row.get(6)?,
                    track_count: row.get(7)?,
                    cover_url: row.get(8)?,
                    source: HomeMixSource::from_str(&source_raw),
                },
                ts,
            ))
        })?;
        let mut out = Vec::new();
        let mut latest_ts = None;
        for r in rows {
            let (mix, ts) = r?;
            latest_ts = Some(ts);
            out.push(mix);
        }
        Ok((out, latest_ts))
    }
}

#[cfg(test)]
mod tests {
    use super::MetadataCache;
    use crate::models::{HomeMix, HomeMixSource, Playlist, Track};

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

        let mixes = vec![HomeMix {
            playlist_id: "37i9dQZF1E8abc".into(),
            playlist_uri: "spotify:playlist:37i9dQZF1E8abc".into(),
            title: "Midnight City Radio".into(),
            subtitle: "Seed: M83 · Kavinsky".into(),
            seed_badge: "◉ Top #1".into(),
            tag_label: "TOP MIX · 01".into(),
            monogram: "M83 · 01".into(),
            track_count: 50,
            cover_url: None,
            source: HomeMixSource::TopTrack,
        }];
        cache.save_home_mixes(&mixes, 1_700_000_000).unwrap();
        let (loaded_mixes, ts) = cache.load_home_mixes().unwrap();
        assert_eq!(loaded_mixes, mixes);
        assert_eq!(ts, Some(1_700_000_000));

        drop(cache);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
