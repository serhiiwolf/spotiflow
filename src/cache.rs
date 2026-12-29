use crate::models::{
    FeedbackEntry, FeedbackKind, HomeMix, HomeMixSource, LyricsKind, MusicalKey, PlayHistoryEntry,
    Playlist, Track, TrackAudioProfile, TrackLyrics,
};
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
            PRAGMA busy_timeout = 5000;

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

            CREATE TABLE IF NOT EXISTS play_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id TEXT NOT NULL,
                track_uri TEXT NOT NULL,
                name TEXT NOT NULL,
                artists TEXT NOT NULL,
                album TEXT NOT NULL,
                duration_ms INTEGER NOT NULL,
                cover_url TEXT,
                started_at INTEGER NOT NULL,
                listened_ms INTEGER NOT NULL,
                completed INTEGER NOT NULL,
                skipped_early INTEGER NOT NULL,
                source_context TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_play_history_started
                ON play_history (started_at DESC);

            CREATE TABLE IF NOT EXISTS track_feedback (
                target_uri TEXT PRIMARY KEY,
                target_type TEXT NOT NULL,
                kind TEXT NOT NULL,
                label TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_track_feedback_created_at
                ON track_feedback (created_at DESC);

            CREATE TABLE IF NOT EXISTS track_audio_profile (
                track_uri TEXT PRIMARY KEY,
                bpm REAL NOT NULL,
                energy REAL NOT NULL,
                bass REAL NOT NULL,
                mid REAL NOT NULL,
                treble REAL NOT NULL,
                sample_count INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                musical_key INTEGER,
                musical_mode INTEGER
            );

            CREATE TABLE IF NOT EXISTS track_waveforms (
                track_uri TEXT PRIMARY KEY,
                duration_ms INTEGER NOT NULL,
                bins BLOB NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS rec_candidates (
                track_uri TEXT PRIMARY KEY,
                track_id TEXT NOT NULL,
                name TEXT NOT NULL,
                artists TEXT NOT NULL,
                album TEXT NOT NULL,
                duration_ms INTEGER NOT NULL,
                cover_url TEXT,
                seed_uri TEXT NOT NULL,
                source_kind TEXT NOT NULL,
                fetched_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_rec_candidates_fetched
                ON rec_candidates (fetched_at DESC);

            CREATE TABLE IF NOT EXISTS artist_genres (
                artist_key TEXT PRIMARY KEY,
                genres_csv TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS rec_playlist_meta (
                playlist_id TEXT PRIMARY KEY,
                day_bucket INTEGER NOT NULL,
                seed_uri TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS track_lyrics (
                track_uri TEXT PRIMARY KEY,
                track_name TEXT NOT NULL,
                artist_name TEXT NOT NULL,
                kind_json TEXT NOT NULL,
                fetched_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS playback_session (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                track_uri TEXT,
                context_uri TEXT,
                position_ms INTEGER NOT NULL,
                queue_json TEXT NOT NULL,
                queue_index INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            ",
        )?;

        // Backwards-compatible migration for existing SQLite databases without musical key columns
        let mut has_musical_key = false;
        let mut has_musical_mode = false;
        {
            let mut stmt = conn.prepare("PRAGMA table_info(track_audio_profile)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            for col in cols.flatten() {
                if col == "musical_key" {
                    has_musical_key = true;
                } else if col == "musical_mode" {
                    has_musical_mode = true;
                }
            }
        }
        if !has_musical_key {
            conn.execute(
                "ALTER TABLE track_audio_profile ADD COLUMN musical_key INTEGER",
                [],
            )?;
        }
        if !has_musical_mode {
            conn.execute(
                "ALTER TABLE track_audio_profile ADD COLUMN musical_mode INTEGER",
                [],
            )?;
        }

        Ok(Self { conn })
    }

    pub fn save_playlists(&mut self, playlists: &[Playlist]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM playlists", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO playlists (id, name, owner, track_count, cover_url, sort_order)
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

    const MAX_PLAY_HISTORY_ROWS: i64 = 5_000;

    pub fn record_play(&mut self, entry: &PlayHistoryEntry) -> Result<()> {
        self.conn.execute(
            "INSERT INTO play_history
             (track_id, track_uri, name, artists, album, duration_ms, cover_url, started_at, listened_ms, completed, skipped_early, source_context)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                entry.track.id,
                entry.track.uri,
                entry.track.name,
                entry.track.artists,
                entry.track.album,
                entry.track.duration_ms,
                entry.track.cover_url,
                entry.started_at,
                entry.listened_ms,
                if entry.completed { 1i64 } else { 0i64 },
                if entry.skipped_early { 1i64 } else { 0i64 },
                entry.source_context,
            ],
        )?;
        self.conn.execute(
            "DELETE FROM play_history
             WHERE id NOT IN (
                 SELECT id FROM play_history
                 ORDER BY started_at DESC, id DESC
                 LIMIT ?1
             )",
            params![Self::MAX_PLAY_HISTORY_ROWS],
        )?;
        Ok(())
    }

    pub fn load_play_history(&self, limit: usize) -> Result<Vec<PlayHistoryEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT track_id, track_uri, name, artists, album, duration_ms, cover_url,
                    started_at, listened_ms, completed, skipped_early, source_context
             FROM play_history
             ORDER BY started_at DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(PlayHistoryEntry {
                track: Track {
                    id: row.get(0)?,
                    uri: row.get(1)?,
                    name: row.get(2)?,
                    artists: row.get(3)?,
                    album: row.get(4)?,
                    duration_ms: row.get(5)?,
                    cover_url: row.get(6)?,
                },
                started_at: row.get(7)?,
                listened_ms: row.get(8)?,
                completed: row.get::<_, i64>(9)? != 0,
                skipped_early: row.get::<_, i64>(10)? != 0,
                source_context: row.get(11)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn save_feedback(&mut self, entry: &FeedbackEntry) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO track_feedback (target_uri, target_type, kind, label, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                entry.target_uri,
                entry.target_type,
                entry.kind.as_str(),
                entry.label,
                entry.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn pop_latest_feedback(&mut self) -> Result<Option<FeedbackEntry>> {
        let tx = self.conn.transaction()?;
        let latest: Option<FeedbackEntry> = {
            let mut stmt = tx.prepare(
                "SELECT target_uri, target_type, kind, label, created_at
                 FROM track_feedback
                 ORDER BY created_at DESC
                 LIMIT 1",
            )?;
            let mut rows = stmt.query_map([], |row| {
                let kind_raw: String = row.get(2)?;
                Ok(FeedbackEntry {
                    target_uri: row.get(0)?,
                    target_type: row.get(1)?,
                    kind: FeedbackKind::from_str(&kind_raw),
                    label: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })?;
            match rows.next() {
                Some(r) => Some(r?),
                None => None,
            }
        };
        if let Some(ref entry) = latest {
            tx.execute(
                "DELETE FROM track_feedback WHERE target_uri = ?1",
                params![entry.target_uri],
            )?;
        }
        tx.commit()?;
        Ok(latest)
    }

    pub fn load_feedback(&self) -> Result<Vec<FeedbackEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT target_uri, target_type, kind, label, created_at
             FROM track_feedback
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let kind_raw: String = row.get(2)?;
            Ok(FeedbackEntry {
                target_uri: row.get(0)?,
                target_type: row.get(1)?,
                kind: FeedbackKind::from_str(&kind_raw),
                label: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn remove_feedback(&mut self, target_uri: &str) -> Result<Option<FeedbackEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT target_uri, target_type, kind, label, created_at
             FROM track_feedback
             WHERE target_uri = ?1",
        )?;
        let mut rows = stmt.query(params![target_uri])?;
        let found = if let Some(row) = rows.next()? {
            let kind_raw: String = row.get(2)?;
            Some(FeedbackEntry {
                target_uri: row.get(0)?,
                target_type: row.get(1)?,
                kind: FeedbackKind::from_str(&kind_raw),
                label: row.get(3)?,
                created_at: row.get(4)?,
            })
        } else {
            None
        };
        drop(rows);
        drop(stmt);
        if found.is_some() {
            self.conn.execute(
                "DELETE FROM track_feedback WHERE target_uri = ?1",
                params![target_uri],
            )?;
        }
        Ok(found)
    }

    /// Marker `sample_count` threshold indicating an authoritative API-sourced BPM
    /// (ReccoBeats / Deezer) that passive PCM estimation must never overwrite.
    pub const API_PROFILE_SAMPLE_COUNT: u32 = 10_000;

    pub fn upsert_audio_profile(&mut self, profile: &TrackAudioProfile) -> Result<()> {
        self.conn.execute(
            "INSERT INTO track_audio_profile (track_uri, bpm, energy, bass, mid, treble, sample_count, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(track_uri) DO UPDATE SET
                bpm = CASE
                    WHEN track_audio_profile.sample_count >= 10000 AND track_audio_profile.bpm >= 40.0
                        THEN track_audio_profile.bpm
                    WHEN excluded.bpm > 0.0 AND track_audio_profile.bpm > 0.0
                        THEN (track_audio_profile.bpm * 0.65 + excluded.bpm * 0.35)
                    WHEN excluded.bpm > 0.0 THEN excluded.bpm
                    ELSE track_audio_profile.bpm
                END,
                energy = CASE
                    WHEN track_audio_profile.sample_count >= 10000
                        THEN track_audio_profile.energy
                    ELSE track_audio_profile.energy * 0.65 + excluded.energy * 0.35
                END,
                bass = track_audio_profile.bass * 0.65 + excluded.bass * 0.35,
                mid = track_audio_profile.mid * 0.65 + excluded.mid * 0.35,
                treble = track_audio_profile.treble * 0.65 + excluded.treble * 0.35,
                sample_count = CASE
                    WHEN track_audio_profile.sample_count >= 10000
                        THEN track_audio_profile.sample_count
                    WHEN excluded.sample_count >= 10000
                        THEN excluded.sample_count
                    ELSE MIN(9999, track_audio_profile.sample_count + excluded.sample_count)
                END,
                updated_at = excluded.updated_at",
            params![
                profile.track_uri,
                profile.bpm,
                profile.energy,
                profile.bass,
                profile.mid,
                profile.treble,
                profile.sample_count,
                profile.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_track_waveform(&self, track_uri: &str) -> Result<Option<[u8; 240]>> {
        let mut stmt = self
            .conn
            .prepare("SELECT bins FROM track_waveforms WHERE track_uri = ?1")?;
        let mut rows = stmt.query(params![track_uri])?;
        if let Some(row) = rows.next()? {
            let blob: Vec<u8> = row.get(0)?;
            if blob.len() == 240 {
                let mut arr = [0u8; 240];
                arr.copy_from_slice(&blob);
                return Ok(Some(arr));
            } else if blob.len() == 120 {
                // Backwards-compatible upsample of legacy 120-bin cached waveforms
                let mut arr = [0u8; 240];
                for i in 0..120 {
                    arr[i * 2] = blob[i];
                    arr[i * 2 + 1] = blob[i];
                }
                return Ok(Some(arr));
            }
        }
        Ok(None)
    }

    pub fn upsert_track_waveform(
        &mut self,
        track_uri: &str,
        duration_ms: u32,
        bins: &[u8; 240],
        updated_at: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO track_waveforms (track_uri, duration_ms, bins, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(track_uri) DO UPDATE SET
                duration_ms = excluded.duration_ms,
                bins = excluded.bins,
                updated_at = excluded.updated_at",
            params![track_uri, duration_ms, bins.as_slice(), updated_at],
        )?;
        Ok(())
    }

    /// Saves an authoritative external API BPM/energy/musical-key profile (ReccoBeats / Deezer).
    /// Overwrites any prior passive PCM estimate and marks `sample_count >= 10_000`.
    pub fn upsert_api_audio_profile(
        &mut self,
        track_uri: &str,
        bpm: f32,
        energy: Option<f32>,
        musical_key: Option<MusicalKey>,
        updated_at: i64,
    ) -> Result<()> {
        let finite_energy = energy.filter(|v| v.is_finite());
        let energy_val = finite_energy.unwrap_or(0.55).clamp(0.05, 1.0);
        let has_energy = if finite_energy.is_some() { 1 } else { 0 };
        let key_col: Option<i64> = musical_key.map(|k| k.key as i64);
        let mode_col: Option<i64> = musical_key.map(|k| k.mode as i64);
        self.conn.execute(
            "INSERT INTO track_audio_profile
             (track_uri, bpm, energy, bass, mid, treble, sample_count, updated_at, musical_key, musical_mode)
             VALUES (?1, ?2, ?3, 0.5, 0.5, 0.5, ?4, ?5, ?7, ?8)
             ON CONFLICT(track_uri) DO UPDATE SET
                bpm = CASE
                    WHEN excluded.bpm >= 40.0 THEN excluded.bpm
                    ELSE track_audio_profile.bpm
                END,
                energy = CASE
                    WHEN ?6 = 1 THEN excluded.energy
                    ELSE track_audio_profile.energy
                END,
                sample_count = MAX(track_audio_profile.sample_count, ?4),
                updated_at = excluded.updated_at,
                musical_key = COALESCE(excluded.musical_key, track_audio_profile.musical_key),
                musical_mode = COALESCE(excluded.musical_mode, track_audio_profile.musical_mode)",
            params![
                track_uri,
                bpm,
                energy_val,
                Self::API_PROFILE_SAMPLE_COUNT,
                updated_at,
                has_energy,
                key_col,
                mode_col,
            ],
        )?;
        Ok(())
    }

    pub fn save_rec_playlist_snapshot(
        &mut self,
        playlist_id: &str,
        day_bucket: i64,
        seed_uri: &str,
        tracks: &[Track],
        updated_at: i64,
    ) -> Result<()> {
        let key = format!("rec_snap:{playlist_id}");
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM collection_tracks WHERE collection_key = ?1",
            params![key],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO collection_tracks (collection_key, position, id, uri, name, artists, album, duration_ms, cover_url)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for (pos, t) in tracks.iter().enumerate() {
                stmt.execute(params![
                    key,
                    pos as i64,
                    t.id,
                    t.uri,
                    t.name,
                    t.artists,
                    t.album,
                    t.duration_ms as i64,
                    t.cover_url,
                ])?;
            }
        }
        tx.execute(
            "INSERT INTO rec_playlist_meta (playlist_id, day_bucket, seed_uri, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(playlist_id) DO UPDATE SET
                day_bucket = excluded.day_bucket,
                seed_uri = excluded.seed_uri,
                updated_at = excluded.updated_at",
            params![playlist_id, day_bucket, seed_uri, updated_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_rec_playlist_snapshot(
        &self,
        playlist_id: &str,
        expected_day_bucket: i64,
    ) -> Result<Option<(Vec<Track>, String)>> {
        let meta: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT day_bucket, seed_uri FROM rec_playlist_meta WHERE playlist_id = ?1",
                params![playlist_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok();
        let Some((day_bucket, seed_uri)) = meta else {
            return Ok(None);
        };
        if day_bucket != expected_day_bucket {
            return Ok(None);
        }
        let key = format!("rec_snap:{playlist_id}");
        let tracks = self.load_tracks(&key)?;
        if tracks.is_empty() {
            return Ok(None);
        }
        Ok(Some((tracks, seed_uri)))
    }

    pub fn clear_rec_playlist_snapshots(&mut self, playlist_id: Option<&str>) -> Result<()> {
        let tx = self.conn.transaction()?;
        match playlist_id {
            Some(id) => {
                let key = format!("rec_snap:{id}");
                tx.execute(
                    "DELETE FROM collection_tracks WHERE collection_key = ?1",
                    params![key],
                )?;
                tx.execute(
                    "DELETE FROM rec_playlist_meta WHERE playlist_id = ?1",
                    params![id],
                )?;
            }
            None => {
                tx.execute(
                    "DELETE FROM collection_tracks WHERE collection_key LIKE 'rec_snap:%'",
                    [],
                )?;
                tx.execute("DELETE FROM rec_playlist_meta", [])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_audio_profiles(&self) -> Result<Vec<TrackAudioProfile>> {
        let mut stmt = self.conn.prepare(
            "SELECT track_uri, bpm, energy, bass, mid, treble, sample_count, updated_at, musical_key, musical_mode
             FROM track_audio_profile",
        )?;
        let rows = stmt.query_map([], |row| {
            let key_opt: Option<i64> = row.get(8)?;
            let mode_opt: Option<i64> = row.get(9)?;
            let musical_key = match (key_opt, mode_opt) {
                (Some(k), Some(m)) => MusicalKey::from_reccobeats(k, m),
                _ => None,
            };
            Ok(TrackAudioProfile {
                track_uri: row.get(0)?,
                bpm: row.get(1)?,
                energy: row.get(2)?,
                bass: row.get(3)?,
                mid: row.get(4)?,
                treble: row.get(5)?,
                sample_count: row.get(6)?,
                updated_at: row.get(7)?,
                musical_key,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    const MAX_REC_CANDIDATES: i64 = 4_000;

    fn prune_rec_candidates_tx(tx: &rusqlite::Transaction<'_>, max_rows: i64) -> Result<()> {
        // Keep candidate pool bounded while prioritizing unplayed, non-liked discoveries
        // so repeated plays of known tracks never evict fresh discoveries.
        tx.execute(
            "DELETE FROM rec_candidates WHERE track_uri NOT IN (
                SELECT rc.track_uri FROM rec_candidates rc
                LEFT JOIN (SELECT DISTINCT track_uri FROM play_history) ph
                    ON ph.track_uri = rc.track_uri
                LEFT JOIN (
                    SELECT DISTINCT uri FROM collection_tracks WHERE collection_key = 'liked'
                ) lk ON lk.uri = rc.track_uri
                ORDER BY
                    (ph.track_uri IS NULL AND lk.uri IS NULL) DESC,
                    (ph.track_uri IS NULL) DESC,
                    rc.fetched_at DESC
                LIMIT ?1
            )",
            params![max_rows],
        )?;
        Ok(())
    }

    pub fn save_rec_candidates(
        &mut self,
        seed_uri: &str,
        source_kind: &str,
        tracks: &[Track],
        fetched_at: i64,
    ) -> Result<()> {
        self.save_rec_candidates_with_limit(
            seed_uri,
            source_kind,
            tracks,
            fetched_at,
            Self::MAX_REC_CANDIDATES,
        )
    }

    fn save_rec_candidates_with_limit(
        &mut self,
        seed_uri: &str,
        source_kind: &str,
        tracks: &[Track],
        fetched_at: i64,
        max_rows: i64,
    ) -> Result<()> {
        if tracks.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO rec_candidates
                 (track_uri, track_id, name, artists, album, duration_ms, cover_url, seed_uri, source_kind, fetched_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for t in tracks {
                if !t.uri.starts_with("spotify:track:") {
                    continue;
                }
                stmt.execute(params![
                    t.uri,
                    t.id,
                    t.name,
                    t.artists,
                    t.album,
                    t.duration_ms,
                    t.cover_url,
                    seed_uri,
                    source_kind,
                    fetched_at,
                ])?;
            }
        }
        Self::prune_rec_candidates_tx(&tx, max_rows)?;
        tx.commit()?;
        Ok(())
    }

    /// Backfills tracks from cached Spotify algorithmic/radio playlists (`playlist:37i9d...`)
    /// into `rec_candidates` without overwriting existing entries.
    pub fn backfill_radio_playlists_into_rec_candidates(&mut self, fetched_at: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO rec_candidates
             (track_uri, track_id, name, artists, album, duration_ms, cover_url, seed_uri, source_kind, fetched_at)
             SELECT uri, id, name, artists, album, duration_ms, cover_url,
                    'spotify:playlist:' || substr(collection_key, 10),
                    'spotify_radio_playlist',
                    ?1
             FROM collection_tracks
             WHERE collection_key LIKE 'playlist:37i9d%'
               AND uri LIKE 'spotify:track:%'",
            params![fetched_at],
        )?;
        if inserted > 0 {
            Self::prune_rec_candidates_tx(&tx, Self::MAX_REC_CANDIDATES)?;
        }
        tx.commit()?;
        Ok(inserted)
    }

    pub fn load_rec_candidates(&self, limit: usize) -> Result<Vec<(Track, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT track_id, track_uri, name, artists, album, duration_ms, cover_url, seed_uri, source_kind
             FROM rec_candidates
             ORDER BY fetched_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok((
                Track {
                    id: row.get(0)?,
                    uri: row.get(1)?,
                    name: row.get(2)?,
                    artists: row.get(3)?,
                    album: row.get(4)?,
                    duration_ms: row.get(5)?,
                    cover_url: row.get(6)?,
                },
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
    pub fn upsert_artist_genres(
        &mut self,
        items: &[(String, Vec<String>)],
        updated_at: i64,
    ) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO artist_genres (artist_key, genres_csv, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(artist_key) DO UPDATE SET
                    genres_csv = excluded.genres_csv,
                    updated_at = excluded.updated_at",
            )?;
            for (artist_key, genres) in items {
                let key = artist_key.trim().to_lowercase();
                if key.is_empty() || genres.is_empty() {
                    continue;
                }
                let csv = genres
                    .iter()
                    .map(|g| g.trim().to_lowercase())
                    .filter(|g| !g.is_empty())
                    .collect::<Vec<_>>()
                    .join("|");
                if !csv.is_empty() {
                    stmt.execute(params![key, csv, updated_at])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_artist_genres(&self) -> Result<std::collections::HashMap<String, Vec<String>>> {
        let mut stmt = self
            .conn
            .prepare("SELECT artist_key, genres_csv FROM artist_genres")?;
        let rows = stmt.query_map([], |row| {
            let key: String = row.get(0)?;
            let csv: String = row.get(1)?;
            Ok((key, csv))
        })?;
        let mut out = std::collections::HashMap::new();
        for r in rows {
            let (key, csv) = r?;
            let list: Vec<String> = csv
                .split('|')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            if !list.is_empty() {
                out.insert(key, list);
            }
        }
        Ok(out)
    }

    pub fn save_lyrics(&self, lyrics: &TrackLyrics) -> Result<()> {
        let kind_json = serde_json::to_string(&lyrics.kind)?;
        self.conn.execute(
            "INSERT INTO track_lyrics (track_uri, track_name, artist_name, kind_json, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(track_uri) DO UPDATE SET
                track_name = excluded.track_name,
                artist_name = excluded.artist_name,
                kind_json = excluded.kind_json,
                fetched_at = excluded.fetched_at",
            params![
                lyrics.track_uri,
                lyrics.track_name,
                lyrics.artist_name,
                kind_json,
                lyrics.fetched_at,
            ],
        )?;
        Ok(())
    }

    pub fn load_lyrics(&self, track_uri: &str) -> Result<Option<TrackLyrics>> {
        let mut stmt = self.conn.prepare(
            "SELECT track_name, artist_name, kind_json, fetched_at
             FROM track_lyrics
             WHERE track_uri = ?1",
        )?;
        let mut rows = stmt.query(params![track_uri])?;
        if let Some(row) = rows.next()? {
            let track_name: String = row.get(0)?;
            let artist_name: String = row.get(1)?;
            let kind_json: String = row.get(2)?;
            let fetched_at: i64 = row.get(3)?;
            let kind: LyricsKind = serde_json::from_str(&kind_json)?;
            return Ok(Some(TrackLyrics {
                track_uri: track_uri.to_string(),
                track_name,
                artist_name,
                kind,
                from_cache: true,
                fetched_at,
            }));
        }
        Ok(None)
    }

    pub fn save_playback_session(&mut self, session: &SavedPlaybackSession) -> Result<()> {
        const MAX_SAVED_QUEUE: usize = 200;
        let (sliced_queue, sliced_index) = if session.queue.len() > MAX_SAVED_QUEUE {
            let idx = session
                .queue_index
                .min(session.queue.len().saturating_sub(1));
            let start = idx
                .saturating_sub(MAX_SAVED_QUEUE / 4)
                .min(session.queue.len() - MAX_SAVED_QUEUE);
            (&session.queue[start..start + MAX_SAVED_QUEUE], idx - start)
        } else {
            (session.queue.as_slice(), session.queue_index)
        };
        let queue_json = serde_json::to_string(sliced_queue)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO playback_session
             (id, track_uri, context_uri, position_ms, queue_json, queue_index, updated_at)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                session.track_uri,
                session.context_uri,
                session.position_ms as i64,
                queue_json,
                sliced_index as i64,
                session.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn load_playback_session(&self) -> Result<Option<SavedPlaybackSession>> {
        let mut stmt = self.conn.prepare(
            "SELECT track_uri, context_uri, position_ms, queue_json, queue_index, updated_at
             FROM playback_session
             WHERE id = 1",
        )?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            let track_uri: Option<String> = row.get(0)?;
            let context_uri: Option<String> = row.get(1)?;
            let position_ms: i64 = row.get(2)?;
            let queue_json: String = row.get(3)?;
            let queue_index: i64 = row.get(4)?;
            let updated_at: i64 = row.get(5)?;
            let queue: Vec<Track> = serde_json::from_str(&queue_json).unwrap_or_default();
            let clamped_index = if queue.is_empty() {
                0
            } else {
                (queue_index.max(0) as usize).min(queue.len() - 1)
            };
            if track_uri.is_none() && queue.is_empty() {
                return Ok(None);
            }
            return Ok(Some(SavedPlaybackSession {
                track_uri,
                context_uri,
                position_ms: position_ms.max(0) as u32,
                queue,
                queue_index: clamped_index,
                updated_at,
            }));
        }
        Ok(None)
    }

    pub fn clear_playback_session(&mut self) -> Result<()> {
        self.conn
            .execute("DELETE FROM playback_session WHERE id = 1", [])?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPlaybackSession {
    pub track_uri: Option<String>,
    pub context_uri: Option<String>,
    pub position_ms: u32,
    pub queue: Vec<Track>,
    pub queue_index: usize,
    pub updated_at: i64,
}

#[cfg(test)]
mod tests {
    use super::MetadataCache;
    use crate::models::{HomeMix, HomeMixSource, LyricsKind, Playlist, Track, TrackLyrics};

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

        // Recommendation tables round-trip
        let hist = crate::models::PlayHistoryEntry {
            track: tracks[0].clone(),
            started_at: 1_700_000_100,
            listened_ms: 160_000,
            completed: true,
            skipped_early: false,
            source_context: "liked".into(),
        };
        cache.record_play(&hist).unwrap();
        let loaded_hist = cache.load_play_history(10).unwrap();
        assert_eq!(loaded_hist.len(), 1);
        assert!(loaded_hist[0].completed);

        let fb = crate::models::FeedbackEntry {
            target_uri: "spotify:track:t1".into(),
            target_type: "track".into(),
            kind: crate::models::FeedbackKind::Dislike,
            label: "Track 1".into(),
            created_at: 1_700_000_200,
        };
        cache.save_feedback(&fb).unwrap();
        assert_eq!(cache.load_feedback().unwrap().len(), 1);
        assert_eq!(cache.remove_feedback(&fb.target_uri).unwrap(), Some(fb.clone()));
        assert!(cache.load_feedback().unwrap().is_empty());
        cache.save_feedback(&fb).unwrap();
        assert_eq!(cache.pop_latest_feedback().unwrap(), Some(fb));
        assert!(cache.load_feedback().unwrap().is_empty());

        let prof = crate::models::TrackAudioProfile {
            track_uri: "spotify:track:t1".into(),
            bpm: 124.0,
            energy: 0.72,
            bass: 0.65,
            mid: 0.50,
            treble: 0.42,
            sample_count: 20,
            updated_at: 1_700_000_300,
            musical_key: None,
        };
        cache.upsert_audio_profile(&prof).unwrap();
        let loaded_profs = cache.load_audio_profiles().unwrap();
        assert_eq!(loaded_profs.len(), 1);
        assert!((loaded_profs[0].bpm - 124.0).abs() < 0.01);

        cache
            .save_rec_candidates("spotify:track:seed", "radio", &tracks, 1_700_000_400)
            .unwrap();
        assert_eq!(cache.load_rec_candidates(10).unwrap().len(), 1);

        // API BPM + musical key profile must upgrade passive PCM BPM and resist passive overwrites
        let expected_key = crate::models::MusicalKey::from_reccobeats(9, 0); // 8A / Am
        cache
            .upsert_api_audio_profile(
                "spotify:track:t1",
                128.5,
                Some(0.81),
                expected_key,
                1_700_000_500,
            )
            .unwrap();
        let after_api = cache.load_audio_profiles().unwrap();
        assert!((after_api[0].bpm - 128.5).abs() < 0.01);
        assert!(after_api[0].sample_count >= MetadataCache::API_PROFILE_SAMPLE_COUNT);
        assert_eq!(after_api[0].musical_key, expected_key);

        cache
            .upsert_audio_profile(&crate::models::TrackAudioProfile {
                track_uri: "spotify:track:t1".into(),
                bpm: 91.0,
                energy: 0.30,
                bass: 0.40,
                mid: 0.40,
                treble: 0.40,
                sample_count: 15,
                updated_at: 1_700_000_600,
                musical_key: None,
            })
            .unwrap();
        let after_passive = cache.load_audio_profiles().unwrap();
        assert!((after_passive[0].bpm - 128.5).abs() < 0.01);
        assert_eq!(after_passive[0].musical_key, expected_key);

        // Virtual playlist snapshot persists for the same day_bucket and invalidates on day change / clear
        cache
            .save_rec_playlist_snapshot("rec:daily-1", 20_000, "seed1", &tracks, 1_700_000_700)
            .unwrap();
        let snap = cache
            .load_rec_playlist_snapshot("rec:daily-1", 20_000)
            .unwrap()
            .unwrap();
        assert_eq!(snap.0, tracks);
        assert_eq!(snap.1, "seed1");
        assert!(cache
            .load_rec_playlist_snapshot("rec:daily-1", 20_001)
            .unwrap()
            .is_none());
        cache.clear_rec_playlist_snapshots(None).unwrap();
        assert!(cache
            .load_rec_playlist_snapshot("rec:daily-1", 20_000)
            .unwrap()
            .is_none());

        // Lyrics cache round-trip
        let lyrics = TrackLyrics {
            track_uri: "spotify:track:t1".into(),
            track_name: "Track 1".into(),
            artist_name: "Artist".into(),
            kind: LyricsKind::Synced(vec![crate::models::LyricLine {
                time_ms: 12_500,
                text: "Hello world".into(),
            }]),
            from_cache: false,
            fetched_at: 1_700_000_800,
        };
        cache.save_lyrics(&lyrics).unwrap();
        let loaded_lyrics = cache.load_lyrics("spotify:track:t1").unwrap().unwrap();
        assert!(loaded_lyrics.from_cache);
        assert_eq!(loaded_lyrics.kind, lyrics.kind);
        assert_eq!(loaded_lyrics.fetched_at, 1_700_000_800);

        // Feedback remove (Taste Manager Unblock / Unmute)
        cache
            .save_feedback(&crate::models::FeedbackEntry {
                target_uri: "spotify:track:bad1".into(),
                target_type: "track".into(),
                kind: crate::models::FeedbackKind::Dislike,
                label: "Bad Track".into(),
                created_at: 1_700_000_900,
            })
            .unwrap();
        cache
            .save_feedback(&crate::models::FeedbackEntry {
                target_uri: "artist:muted".into(),
                target_type: "artist".into(),
                kind: crate::models::FeedbackKind::MuteArtist,
                label: "Muted Artist".into(),
                created_at: 1_700_000_901,
            })
            .unwrap();
        let removed = cache.remove_feedback("spotify:track:bad1").unwrap().unwrap();
        assert_eq!(removed.label, "Bad Track");
        assert!(cache.remove_feedback("spotify:track:missing").unwrap().is_none());
        let remaining_fb = cache.load_feedback().unwrap();
        assert_eq!(remaining_fb.len(), 1);
        assert_eq!(remaining_fb[0].target_uri, "artist:muted");

        // Waveform BLOB round-trip (240 bytes)
        let mut wf = [0u8; 240];
        wf[10] = 180;
        wf[120] = 240;
        cache
            .upsert_track_waveform("spotify:track:t1", 215_000, &wf, 1_700_000_950)
            .unwrap();
        let loaded_wf = cache.get_track_waveform("spotify:track:t1").unwrap().unwrap();
        assert_eq!(loaded_wf, wf);
        assert!(cache.get_track_waveform("spotify:track:missing").unwrap().is_none());

        drop(cache);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn passive_audio_profile_sample_count_never_crosses_api_threshold() {
        use crate::models::TrackAudioProfile;
        let dir = std::env::temp_dir().join(format!(
            "spotiflow_profile_cap_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cache = MetadataCache::open(&dir.join("test.db")).unwrap();

        let uri = "spotify:track:passive";
        for _ in 0..10 {
            cache
                .upsert_audio_profile(&TrackAudioProfile {
                    track_uri: uri.to_string(),
                    bpm: 120.0,
                    energy: 0.7,
                    bass: 0.6,
                    mid: 0.5,
                    treble: 0.4,
                    sample_count: 2_500,
                    updated_at: 100,
                    musical_key: None,
                })
                .unwrap();
        }
        let prof = cache
            .load_audio_profiles()
            .unwrap()
            .into_iter()
            .find(|p| p.track_uri == uri)
            .unwrap();
        assert!(
            prof.sample_count < MetadataCache::API_PROFILE_SAMPLE_COUNT,
            "passive sample_count {} must stay below {}",
            prof.sample_count,
            MetadataCache::API_PROFILE_SAMPLE_COUNT
        );

        // An authoritative API profile (>= 10_000) still upgrades and locks the BPM.
        cache
            .upsert_audio_profile(&TrackAudioProfile {
                track_uri: uri.to_string(),
                bpm: 128.0,
                energy: 0.85,
                bass: 0.7,
                mid: 0.6,
                treble: 0.5,
                sample_count: MetadataCache::API_PROFILE_SAMPLE_COUNT,
                updated_at: 200,
                musical_key: None,
            })
            .unwrap();
        let locked = cache
            .load_audio_profiles()
            .unwrap()
            .into_iter()
            .find(|p| p.track_uri == uri)
            .unwrap();
        assert_eq!(locked.sample_count, MetadataCache::API_PROFILE_SAMPLE_COUNT);
        drop(cache);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rec_candidates_eviction_preserves_unplayed_discoveries_and_backfills_radio() {
        let dir = std::env::temp_dir().join(format!(
            "spotiflow_rec_evict_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cache = MetadataCache::open(&dir.join("test.db")).unwrap();

        let mk = |id: &str| Track {
            id: id.into(),
            uri: format!("spotify:track:{id}"),
            name: format!("Song {id}"),
            artists: format!("Artist {id}"),
            album: "Album".into(),
            duration_ms: 200_000,
            cover_url: None,
        };

        let old_unplayed = mk("unplayed_old");
        let recent_played = mk("played_recent");
        let newer_unplayed = mk("unplayed_new");

        cache
            .record_play(&crate::models::PlayHistoryEntry {
                track: recent_played.clone(),
                started_at: 2_000,
                listened_ms: 180_000,
                completed: true,
                skipped_early: false,
                source_context: "queue".into(),
            })
            .unwrap();

        // Save older unplayed candidate, then newer played + unplayed candidates with limit=2.
        // Played candidate must be evicted before the older unplayed discovery!
        cache
            .save_rec_candidates_with_limit("seed", "related_artist", &[old_unplayed.clone()], 100, 2)
            .unwrap();
        cache
            .save_rec_candidates_with_limit(
                "seed",
                "autoplay_radio",
                &[recent_played.clone(), newer_unplayed.clone()],
                500,
                2,
            )
            .unwrap();

        let kept: Vec<String> = cache
            .load_rec_candidates(10)
            .unwrap()
            .into_iter()
            .map(|(t, _, _)| t.uri)
            .collect();
        assert_eq!(kept.len(), 2);
        assert!(kept.contains(&old_unplayed.uri));
        assert!(kept.contains(&newer_unplayed.uri));
        assert!(!kept.contains(&recent_played.uri));

        // Backfill Spotify algorithmic playlist (`37i9d...`) but NOT user playlists
        let radio_track = mk("radio_gem");
        let user_track = mk("user_track");
        cache
            .save_tracks("playlist:37i9dQZF1E8TEST123", &[radio_track.clone()])
            .unwrap();
        cache
            .save_tracks("playlist:user_pl_123", &[user_track.clone()])
            .unwrap();

        let inserted = cache.backfill_radio_playlists_into_rec_candidates(900).unwrap();
        assert_eq!(inserted, 1);
        let all_uris: Vec<String> = cache
            .load_rec_candidates(10)
            .unwrap()
            .into_iter()
            .map(|(t, _, _)| t.uri)
            .collect();
        assert!(all_uris.contains(&radio_track.uri));
        assert!(!all_uris.contains(&user_track.uri));

        drop(cache);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trips_and_caps_playback_session() {
        let dir = std::env::temp_dir().join(format!(
            "spotiflow-session-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("cache.db");

        let mut cache = MetadataCache::open(&db).unwrap();
        assert!(cache.load_playback_session().unwrap().is_none());

        let mk = |i: usize| Track {
            id: format!("id_{i}"),
            uri: format!("spotify:track:id_{i}"),
            name: format!("Track {i}"),
            artists: "Artist".into(),
            album: "Album".into(),
            duration_ms: 180_000,
            cover_url: None,
        };
        let queue: Vec<Track> = (0..260).map(mk).collect();
        let active = queue[180].clone();
        let session = super::SavedPlaybackSession {
            track_uri: Some(active.uri.clone()),
            context_uri: Some("spotify:playlist:abc".into()),
            position_ms: 64_250,
            queue,
            queue_index: 180,
            updated_at: 1_700_000_000,
        };
        cache.save_playback_session(&session).unwrap();
        let loaded = cache.load_playback_session().unwrap().unwrap();
        assert_eq!(loaded.track_uri, Some(active.uri.clone()));
        assert_eq!(loaded.context_uri, Some("spotify:playlist:abc".into()));
        assert_eq!(loaded.position_ms, 64_250);
        assert_eq!(loaded.queue.len(), 200);
        assert_eq!(loaded.queue[loaded.queue_index].uri, active.uri);

        cache.clear_playback_session().unwrap();
        assert!(cache.load_playback_session().unwrap().is_none());

        drop(cache);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
