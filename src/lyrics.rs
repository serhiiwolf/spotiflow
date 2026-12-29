use crate::models::{LyricLine, LyricsKind, Track, TrackLyrics};
use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LRCLIB_USER_AGENT: &str = concat!(
    "Spotiflow/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/serhiiwolf/spotiflow)"
);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibRecord {
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Primary artist name (before the first comma) for cleaner LRCLIB matching.
pub fn primary_artist(artists: &str) -> String {
    artists
        .split(',')
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(artists.trim())
        .to_string()
}

/// Strips common Spotify title suffixes (`(Remastered 2011)`, `- Remastered`, `(feat. ...)`)
/// used as a fallback query when an exact LRCLIB lookup misses.
pub fn clean_track_title(title: &str) -> String {
    let mut cleaned = title.trim().to_string();

    // Strip trailing ` - Remaster...` / ` - Live...` / ` - Radio Edit...`
    if let Some(idx) = cleaned.rfind(" - ") {
        let tail = cleaned[idx + 3..].to_ascii_lowercase();
        let has_live_word = tail
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w == "live");
        if tail.contains("remaster")
            || tail.contains("radio edit")
            || tail.contains("single version")
            || tail.contains("album version")
            || tail.contains("bonus track")
            || has_live_word
        {
            cleaned.truncate(idx);
        }
    }

    // Strip parenthesized `(feat. ...)`, `(with ...)`, `(Remastered ...)`
    while let (Some(open), Some(close)) = (cleaned.rfind('('), cleaned.rfind(')')) {
        if close > open {
            let inner = cleaned[open + 1..close].to_ascii_lowercase();
            if inner.starts_with("feat")
                || inner.starts_with("ft.")
                || inner.starts_with("with ")
                || inner.contains("remaster")
                || inner.contains("radio edit")
                || inner.contains("version")
            {
                cleaned.replace_range(open..=close, "");
                cleaned = cleaned.trim().to_string();
                continue;
            }
        }
        break;
    }

    cleaned.trim().to_string()
}

/// Parses an LRC timestamp body (`mm:ss`, `mm:ss.xx`, `mm:ss.xxx`, `mm:ss:xx`) into milliseconds.
fn parse_lrc_timestamp(tag: &str) -> Option<u32> {
    let (mins_str, rest) = tag.split_once(':')?;
    let mins: u32 = mins_str.trim().parse().ok()?;
    let (secs_str, frac_ms) = match rest.split_once('.').or_else(|| rest.split_once(':')) {
        Some((s, f)) => {
            let digits: String = f.chars().take_while(|c| c.is_ascii_digit()).collect();
            let ms = match digits.len() {
                0 => 0,
                1 => digits.parse::<u32>().ok()? * 100,
                2 => digits.parse::<u32>().ok()? * 10,
                _ => digits[..3].parse::<u32>().ok()?,
            };
            (s, ms)
        }
        None => (rest, 0),
    };
    let secs: u32 = secs_str.trim().parse().ok()?;
    Some(
        mins.saturating_mul(60_000)
            .saturating_add(secs.saturating_mul(1_000))
            .saturating_add(frac_ms),
    )
}

/// Parses LRC-formatted synced lyrics into sorted `LyricLine` entries.
pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut lines: Vec<LyricLine> = Vec::new();
    let mut offset_ms: i64 = 0;

    for raw_line in raw.strip_prefix('\u{feff}').unwrap_or(raw).lines() {
        let mut cursor = raw_line.trim();
        if cursor.is_empty() {
            continue;
        }

        let mut timestamps: Vec<u32> = Vec::new();
        while cursor.starts_with('[') {
            if let Some(end) = cursor.find(']') {
                let tag = &cursor[1..end];
                if let Some(off) = tag.strip_prefix("offset:") {
                    if let Ok(parsed) = off.trim().parse::<i64>() {
                        offset_ms = parsed;
                    }
                    cursor = &cursor[end + 1..];
                    continue;
                }
                if let Some(ms) = parse_lrc_timestamp(tag) {
                    timestamps.push(ms);
                    cursor = &cursor[end + 1..];
                    continue;
                }
            }
            break;
        }

        if timestamps.is_empty() {
            continue;
        }

        let text = cursor.trim().to_string();
        if text.is_empty() {
            continue;
        }

        for time_ms in timestamps {
            let shifted = (time_ms as i64 - offset_ms).clamp(0, u32::MAX as i64) as u32;
            lines.push(LyricLine {
                time_ms: shifted,
                text: text.clone(),
            });
        }
    }

    lines.sort_by_key(|l| l.time_ms);
    lines
}

/// Splits plain unsynced lyrics into trimmed display lines (preserving stanza breaks).
pub fn parse_plain_lyrics(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut prev_empty = true;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !prev_empty {
                out.push(String::new());
                prev_empty = true;
            }
        } else {
            out.push(trimmed.to_string());
            prev_empty = false;
        }
    }
    while out.last().map(|s| s.is_empty()).unwrap_or(false) {
        out.pop();
    }
    out
}

/// Returns the index of the currently active synced lyric line for `position_ms` + `offset_ms`.
pub fn active_lyric_index(lines: &[LyricLine], position_ms: u32, offset_ms: i32) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let effective_ms = (position_ms as i64 + offset_ms as i64).max(0) as u32;
    let next_idx = lines.partition_point(|line| line.time_ms <= effective_ms);
    next_idx.checked_sub(1)
}

fn record_to_kind(rec: &LrclibRecord) -> Option<LyricsKind> {
    if let Some(synced) = rec.synced_lyrics.as_deref() {
        let parsed = parse_lrc(synced);
        if !parsed.is_empty() {
            return Some(LyricsKind::Synced(parsed));
        }
    }
    if let Some(plain) = rec.plain_lyrics.as_deref() {
        let parsed = parse_plain_lyrics(plain);
        if !parsed.is_empty() {
            return Some(LyricsKind::Plain(parsed));
        }
    }
    if rec.instrumental {
        return Some(LyricsKind::Instrumental);
    }
    None
}

fn lrclib_client() -> Result<&'static Client> {
    static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let built = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(10))
        .user_agent(LRCLIB_USER_AGENT)
        .build()
        .context("Failed to build HTTP client for LRCLIB")?;
    let _ = CLIENT.set(built);
    CLIENT.get().context("LRCLIB client was not initialized")
}

/// Fetches synced or plain lyrics for `track` from `lrclib.net` (no Spotify Dev Mode limits).
pub async fn fetch_lyrics(track: &Track) -> Result<TrackLyrics> {
    let client = lrclib_client()?;

    let artist = primary_artist(&track.artists);
    let duration_secs = (track.duration_ms / 1000).to_string();
    let mut last_err: Option<anyhow::Error> = None;

    // 1. Exact lookup via /api/get
    let mut exact_params: Vec<(&str, String)> = vec![
        ("track_name", track.name.clone()),
        ("artist_name", artist.clone()),
    ];
    if !track.album.is_empty() {
        exact_params.push(("album_name", track.album.clone()));
    }
    if track.duration_ms > 0 {
        exact_params.push(("duration", duration_secs));
    }

    match client
        .get("https://lrclib.net/api/get")
        .query(&exact_params)
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status();
            if status.is_success() {
                if let Ok(rec) = resp.json::<LrclibRecord>().await {
                    if let Some(kind) = record_to_kind(&rec) {
                        return Ok(TrackLyrics {
                            track_uri: track.uri.clone(),
                            track_name: track.name.clone(),
                            artist_name: artist,
                            kind,
                            from_cache: false,
                            fetched_at: now_unix_secs(),
                        });
                    }
                }
            } else if status != reqwest::StatusCode::NOT_FOUND {
                last_err = Some(anyhow::anyhow!("LRCLIB /api/get returned HTTP {status}"));
            }
        }
        Err(e) => {
            last_err = Some(anyhow::anyhow!("LRCLIB /api/get request failed: {e}"));
        }
    }

    // 2. Fallback search via /api/search with cleaned title
    let cleaned = clean_track_title(&track.name);
    let search_title = if cleaned.is_empty() {
        track.name.clone()
    } else {
        cleaned
    };

    let search_params = [
        ("track_name", search_title.as_str()),
        ("artist_name", artist.as_str()),
    ];

    match client
        .get("https://lrclib.net/api/search")
        .query(&search_params)
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status();
            if status.is_success() {
                match resp.json::<Vec<LrclibRecord>>().await {
                    Ok(records) => {
                        let target_secs = track.duration_ms as f64 / 1000.0;
                        // Prefer synced lyrics whose duration is closest to the Spotify track
                        let mut best: Option<(i32, LyricsKind)> = None;
                        for rec in &records {
                            let Some(kind) = record_to_kind(rec) else {
                                continue;
                            };
                            let mut score = match &kind {
                                LyricsKind::Synced(_) => 100,
                                LyricsKind::Plain(_) => 50,
                                LyricsKind::Instrumental => 20,
                                LyricsKind::NotFound => 0,
                            };
                            if let Some(d) = rec.duration {
                                if target_secs > 0.0 {
                                    let diff = (d - target_secs).abs();
                                    if diff <= 3.0 {
                                        score += 40;
                                    } else if diff <= 8.0 {
                                        score += 20;
                                    } else if diff > 20.0 {
                                        score -= 30;
                                    }
                                }
                            }
                            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                                best = Some((score, kind));
                            }
                        }
                        if let Some((_, kind)) = best {
                            return Ok(TrackLyrics {
                                track_uri: track.uri.clone(),
                                track_name: track.name.clone(),
                                artist_name: artist,
                                kind,
                                from_cache: false,
                                fetched_at: now_unix_secs(),
                            });
                        }
                    }
                    Err(e) => {
                        last_err = Some(anyhow::anyhow!("LRCLIB /api/search decode failed: {e}"));
                    }
                }
            } else if status != reqwest::StatusCode::NOT_FOUND {
                last_err = Some(anyhow::anyhow!("LRCLIB /api/search returned HTTP {status}"));
            }
        }
        Err(e) => {
            last_err = Some(anyhow::anyhow!("LRCLIB /api/search request failed: {e}"));
        }
    }

    if let Some(err) = last_err {
        return Err(err);
    }

    Ok(TrackLyrics {
        track_uri: track.uri.clone(),
        track_name: track.name.clone(),
        artist_name: artist,
        kind: LyricsKind::NotFound,
        from_cache: false,
        fetched_at: now_unix_secs(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lrc_handles_centiseconds_millis_and_multi_tags() {
        let raw = "\
[ar:Shinichi Osawa]
[ti:Star Guitar]
[00:12.34]First line
[00:18.500]Second line
[00:25][01:02.10]Chorus line
[00:30.00]
";
        let parsed = parse_lrc(raw);
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].time_ms, 12_340);
        assert_eq!(parsed[0].text, "First line");
        assert_eq!(parsed[1].time_ms, 18_500);
        assert_eq!(parsed[2].time_ms, 25_000);
        assert_eq!(parsed[2].text, "Chorus line");
        assert_eq!(parsed[3].time_ms, 62_100);
        assert_eq!(parsed[3].text, "Chorus line");
    }

    #[test]
    fn active_lyric_index_tracks_position_and_offset() {
        let lines = vec![
            LyricLine {
                time_ms: 10_000,
                text: "A".into(),
            },
            LyricLine {
                time_ms: 20_000,
                text: "B".into(),
            },
            LyricLine {
                time_ms: 30_000,
                text: "C".into(),
            },
        ];
        assert_eq!(active_lyric_index(&lines, 5_000, 0), None);
        assert_eq!(active_lyric_index(&lines, 10_000, 0), Some(0));
        assert_eq!(active_lyric_index(&lines, 24_500, 0), Some(1));
        assert_eq!(active_lyric_index(&lines, 19_800, 500), Some(1));
        assert_eq!(active_lyric_index(&lines, 10_200, -500), None);
        assert_eq!(active_lyric_index(&lines, 99_000, 0), Some(2));
    }

    #[test]
    fn clean_track_title_strips_remaster_and_feat() {
        assert_eq!(
            clean_track_title("Star Guitar (Remastered 2011)"),
            "Star Guitar"
        );
        assert_eq!(
            clean_track_title("D.A.N.C.E. - Radio Edit"),
            "D.A.N.C.E."
        );
        assert_eq!(
            clean_track_title("Midnight City (feat. Someone)"),
            "Midnight City"
        );
    }

    #[test]
    fn parse_plain_lyrics_preserves_single_stanza_breaks_and_trims() {
        let raw = "\n  Line one  \nLine two\n\n\n  Verse two  \n\n";
        assert_eq!(
            parse_plain_lyrics(raw),
            vec!["Line one", "Line two", "", "Verse two"]
        );
    }

    #[test]
    fn record_to_kind_prefers_synced_then_plain_then_instrumental() {
        let synced_and_plain = LrclibRecord {
            instrumental: false,
            duration: Some(200.0),
            plain_lyrics: Some("Plain line".into()),
            synced_lyrics: Some("[00:05.00]Synced line".into()),
        };
        assert!(matches!(
            record_to_kind(&synced_and_plain),
            Some(LyricsKind::Synced(_))
        ));

        let plain_only = LrclibRecord {
            instrumental: false,
            duration: Some(200.0),
            plain_lyrics: Some("Plain line".into()),
            synced_lyrics: Some("   ".into()),
        };
        assert!(matches!(
            record_to_kind(&plain_only),
            Some(LyricsKind::Plain(_))
        ));

        let instrumental = LrclibRecord {
            instrumental: true,
            duration: Some(200.0),
            plain_lyrics: None,
            synced_lyrics: None,
        };
        assert_eq!(record_to_kind(&instrumental), Some(LyricsKind::Instrumental));

        let empty = LrclibRecord {
            instrumental: false,
            duration: None,
            plain_lyrics: None,
            synced_lyrics: None,
        };
        assert_eq!(record_to_kind(&empty), None);
    }
}
