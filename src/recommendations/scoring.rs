use super::primary_artist_key;
use crate::models::{GenreCluster, MoodPreset, Track};
use std::collections::HashMap;

pub(super) fn daily_cluster_bonus(
    cluster: GenreCluster,
    artist_key: &str,
    preferred: Option<GenreCluster>,
    other: Option<GenreCluster>,
    fallback_parity: u64,
) -> f32 {
    if let (Some(pref), Some(oth)) = (preferred, other) {
        if cluster == pref {
            2.4
        } else if cluster == oth {
            -2.2
        } else if cluster != GenreCluster::Unknown {
            -0.35
        } else if fnv1a_hash(artist_key) % 2 == fallback_parity {
            0.35
        } else {
            -0.35
        }
    } else if fnv1a_hash(artist_key) % 2 == fallback_parity {
        1.25
    } else {
        -0.45
    }
}

pub(super) fn recency_fatigue_penalty(last_played: i64, play_count: u32, now_secs: i64) -> f32 {
    let recency = if last_played > 0 {
        let age = (now_secs - last_played).max(0);
        if age < 6 * 3600 {
            2.80
        } else if age < 24 * 3600 {
            1.80
        } else if age < 3 * 86_400 {
            1.10
        } else if age < 7 * 86_400 {
            0.55
        } else {
            0.0
        }
    } else {
        0.0
    };
    recency + (play_count as f32).ln_1p() * 0.45
}

pub(super) fn sort_scored_desc(scored: &mut [(Track, f32)]) {
    scored.sort_by(|a, b| {
        let sa = if a.1.is_finite() { a.1 } else { f32::NEG_INFINITY };
        let sb = if b.1.is_finite() { b.1 } else { f32::NEG_INFINITY };
        sb.total_cmp(&sa)
    });
}

/// Selects up to `count` tracks combining `discovery` (truly unplayed, non-liked tracks) and
/// `familiar` tracks so at least `target_discovery` slots go to fresh discoveries (falling back
/// gracefully if either bucket runs short), interleaving them evenly while enforcing
/// `max_per_artist` and avoiding back-to-back tracks by the same primary artist.
pub(super) fn interleave_with_quota(
    mut discovery: Vec<(Track, f32)>,
    mut familiar: Vec<(Track, f32)>,
    count: usize,
    target_discovery: usize,
    max_per_artist: usize,
) -> Vec<Track> {
    if count == 0 {
        return Vec::new();
    }
    sort_scored_desc(&mut discovery);
    sort_scored_desc(&mut familiar);

    let target_d = target_discovery.min(count);
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    let mut picked_d: Vec<Track> = Vec::with_capacity(target_d);
    let mut leftover_d: Vec<Track> = Vec::new();
    for (t, _) in discovery {
        let artist = primary_artist_key(&t.artists);
        let cur = artist_counts.get(&artist).copied().unwrap_or(0);
        if picked_d.len() < target_d && cur < max_per_artist {
            *artist_counts.entry(artist).or_insert(0) += 1;
            picked_d.push(t);
        } else {
            leftover_d.push(t);
        }
    }

    let target_f = count.saturating_sub(picked_d.len());
    let mut picked_f: Vec<Track> = Vec::with_capacity(target_f);
    let mut leftover_f: Vec<Track> = Vec::new();
    for (t, _) in familiar {
        let artist = primary_artist_key(&t.artists);
        let cur = artist_counts.get(&artist).copied().unwrap_or(0);
        if picked_f.len() < target_f && cur < max_per_artist {
            *artist_counts.entry(artist).or_insert(0) += 1;
            picked_f.push(t);
        } else {
            leftover_f.push(t);
        }
    }

    // Backfill remaining slots from discovery first, then familiar
    if picked_d.len() + picked_f.len() < count {
        for t in leftover_d {
            if picked_d.len() + picked_f.len() >= count {
                break;
            }
            let artist = primary_artist_key(&t.artists);
            let cur = artist_counts.get(&artist).copied().unwrap_or(0);
            if cur < max_per_artist {
                *artist_counts.entry(artist).or_insert(0) += 1;
                picked_d.push(t);
            }
        }
    }
    if picked_d.len() + picked_f.len() < count {
        for t in leftover_f {
            if picked_d.len() + picked_f.len() >= count {
                break;
            }
            let artist = primary_artist_key(&t.artists);
            let cur = artist_counts.get(&artist).copied().unwrap_or(0);
            if cur < max_per_artist {
                *artist_counts.entry(artist).or_insert(0) += 1;
                picked_f.push(t);
            }
        }
    }

    // Evenly interleave discovery & familiar while avoiding back-to-back same primary artist
    let mut out: Vec<Track> = Vec::with_capacity(picked_d.len() + picked_f.len());
    let mut d_iter = std::collections::VecDeque::from(picked_d);
    let mut f_iter = std::collections::VecDeque::from(picked_f);
    let mut last_artist = String::new();
    let total_d = d_iter.len();
    let total_f = f_iter.len();
    let mut used_d = 0usize;
    let mut used_f = 0usize;

    let pop_avoiding_artist =
        |q: &mut std::collections::VecDeque<Track>, avoid: &str| -> Option<Track> {
            if !avoid.is_empty() {
                if let Some(pos) = q
                    .iter()
                    .position(|t| primary_artist_key(&t.artists) != avoid)
                {
                    return q.remove(pos);
                }
            }
            q.pop_front()
        };

    while !d_iter.is_empty() || !f_iter.is_empty() {
        let prefer_discovery = if f_iter.is_empty() {
            true
        } else if d_iter.is_empty() {
            false
        } else {
            // Bresenham-style proportional interleaving
            used_d * total_f <= used_f * total_d
        };

        let next = if prefer_discovery {
            if let Some(t) = pop_avoiding_artist(&mut d_iter, &last_artist) {
                used_d += 1;
                Some(t)
            } else {
                used_f += 1;
                pop_avoiding_artist(&mut f_iter, &last_artist)
            }
        } else if let Some(t) = pop_avoiding_artist(&mut f_iter, &last_artist) {
            used_f += 1;
            Some(t)
        } else {
            used_d += 1;
            pop_avoiding_artist(&mut d_iter, &last_artist)
        };

        if let Some(track) = next {
            last_artist = primary_artist_key(&track.artists);
            out.push(track);
        }
    }

    out
}

/// Greedy MMR-lite diversity pass:
/// - Never places two tracks by the same primary artist back-to-back (when alternatives exist).
/// - Caps any single artist to `max_per_artist` tracks in the output list.
pub(super) fn apply_diversity_ranking(
    mut scored: Vec<(Track, f32)>,
    count: usize,
    max_per_artist: usize,
) -> Vec<Track> {
    sort_scored_desc(&mut scored);

    let mut out: Vec<Track> = Vec::with_capacity(count);
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    let mut last_artist = String::new();
    let mut deferred: Vec<Track> = Vec::new();

    for (track, _) in scored {
        if out.len() >= count {
            break;
        }
        let artist = primary_artist_key(&track.artists);
        let cur_count = artist_counts.get(&artist).copied().unwrap_or(0);
        if cur_count >= max_per_artist {
            continue;
        }
        if !last_artist.is_empty() && artist == last_artist {
            deferred.push(track);
            continue;
        }
        *artist_counts.entry(artist.clone()).or_insert(0) += 1;
        last_artist = artist;
        out.push(track);
    }

    // Fill remaining slots from deferred if pool was small
    for track in deferred {
        if out.len() >= count {
            break;
        }
        let artist = primary_artist_key(&track.artists);
        let cur_count = artist_counts.get(&artist).copied().unwrap_or(0);
        if cur_count < max_per_artist {
            *artist_counts.entry(artist).or_insert(0) += 1;
            out.push(track);
        }
    }

    out
}

pub(super) fn mood_bpm_range(mood: MoodPreset) -> Option<(f32, f32)> {
    match mood {
        MoodPreset::Focus => Some((65.0, 115.0)),
        MoodPreset::Energy => Some((118.0, 175.0)),
        MoodPreset::Chill => Some((60.0, 105.0)),
        MoodPreset::Night => Some((75.0, 125.0)),
        MoodPreset::MatchCurrent => None,
    }
}

pub(super) fn genre_mood_bonus(
    cluster: GenreCluster,
    energy: f32,
    mood: MoodPreset,
    current_cluster: Option<GenreCluster>,
) -> f32 {
    match mood {
        MoodPreset::Chill => match cluster {
            GenreCluster::Chill | GenreCluster::Folk | GenreCluster::Jazz => 1.8,
            GenreCluster::Classical | GenreCluster::RnbSoul => 1.2,
            GenreCluster::Indie => 0.85,
            GenreCluster::Electronic | GenreCluster::Synthwave if energy > 0.68 => -2.4,
            GenreCluster::Heavy | GenreCluster::Punk => -8.0,
            GenreCluster::Dnb | GenreCluster::Phonk => -4.5,
            GenreCluster::Rock if energy > 0.65 => -1.5,
            _ => 0.0,
        },
        MoodPreset::Focus => match cluster {
            GenreCluster::Chill | GenreCluster::Classical | GenreCluster::Jazz => 1.5,
            GenreCluster::Synthwave | GenreCluster::Electronic if energy <= 0.65 => 1.0,
            GenreCluster::Indie | GenreCluster::Folk => 0.65,
            GenreCluster::Heavy | GenreCluster::Punk => -6.0,
            GenreCluster::Phonk => -3.5,
            _ => 0.0,
        },
        MoodPreset::Energy => match cluster {
            GenreCluster::Heavy | GenreCluster::Punk | GenreCluster::Dnb => 1.6,
            GenreCluster::Electronic | GenreCluster::Phonk => 1.25,
            GenreCluster::Synthwave | GenreCluster::Latin => 0.8,
            GenreCluster::HipHop => 0.6,
            GenreCluster::Rock => 0.5,
            GenreCluster::Chill | GenreCluster::Classical | GenreCluster::Folk => -3.5,
            _ => 0.0,
        },
        MoodPreset::Night => match cluster {
            GenreCluster::Synthwave | GenreCluster::PostPunk | GenreCluster::Electronic => 1.25,
            GenreCluster::Indie | GenreCluster::RnbSoul | GenreCluster::Jazz => 0.95,
            GenreCluster::Chill | GenreCluster::Classical => 0.7,
            GenreCluster::HipHop | GenreCluster::Phonk => 0.5,
            GenreCluster::Heavy | GenreCluster::Punk => -2.8,
            _ => 0.0,
        },
        MoodPreset::MatchCurrent => match current_cluster {
            Some(cur) if cur != GenreCluster::Unknown && cluster == cur => 1.8,
            Some(GenreCluster::Chill | GenreCluster::Classical | GenreCluster::Folk)
                if cluster.is_heavy() =>
            {
                -3.2
            }
            Some(cur) if cur.is_heavy() && matches!(cluster, GenreCluster::Chill | GenreCluster::Classical) => {
                -3.2
            }
            _ => 0.0,
        },
    }
}

pub(super) fn fnv1a_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub(super) fn deterministic_jitter(uri: &str, salt: u64) -> f32 {
    let h = fnv1a_hash(uri) ^ salt.wrapping_mul(0x9e3779b97f4a7c15);
    ((h & 0xffff) as f32) / 65535.0
}

