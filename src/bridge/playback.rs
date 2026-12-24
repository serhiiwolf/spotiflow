use crate::audio_output::AudioOutputControl;
use crate::audio_viz::AudioVizTap;
use crate::config::AppConfig;
use crate::models::{CoreEvent, PlaybackSnapshot, RepeatMode, Track};
use crate::spotify::api::SpotifyWebApi;
use crate::spotify::auth;
use crate::spotify::player::{NativePlayer, PlayerInternalEvent};
use async_channel::Sender as EventSender;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};

pub(super) async fn ensure_fresh_token(
    config: &AppConfig,
    web_api: &mut Option<SpotifyWebApi>,
    event_tx: &EventSender<CoreEvent>,
) -> bool {
    let Some(api) = web_api.as_mut() else {
        return false;
    };
    if let Some(ref client_id) = config.client_id {
        match auth::get_or_refresh_token(client_id, &config.web_api_token_path()).await {
            Ok(Some(token)) => {
                if token != api.token() {
                    api.set_token(token);
                }
            }
            Ok(None) => {
                warn!("Web API token missing or expired without refresh token");
                *web_api = None;
                let _ = event_tx
                    .send(CoreEvent::WebApiAuthRequired {
                        has_client_id: true,
                    })
                    .await;
                return false;
            }
            Err(e) => {
                warn!("Web API token refresh failed: {e}");
                let _ = event_tx
                    .send(CoreEvent::ErrorMessage(format!(
                        "Spotify session refresh failed ({e}) — re-authorize in Settings (:auth)"
                    )))
                    .await;
                return false;
            }
        }
    }
    true
}

pub(super) struct PlaybackResumeState {
    pub(super) tracks: Vec<Track>,
    pub(super) start_index: usize,
    pub(super) context_uri: Option<String>,
    pub(super) last_uri: Option<String>,
    pub(super) last_snapshot: Option<PlaybackSnapshot>,
    pub(super) position_ms: u32,
    pub(super) volume: f32,
    pub(super) shuffle: bool,
    pub(super) repeat_mode: RepeatMode,
    pub(super) was_playing: bool,
    pub(super) needs_reload_on_play: bool,
}

impl Default for PlaybackResumeState {
    fn default() -> Self {
        Self {
            tracks: Vec::new(),
            start_index: 0,
            context_uri: None,
            last_uri: None,
            last_snapshot: None,
            position_ms: 0,
            volume: 0.78,
            shuffle: false,
            repeat_mode: RepeatMode::Off,
            was_playing: false,
            needs_reload_on_play: false,
        }
    }
}

impl PlaybackResumeState {
    pub(super) fn has_playable_state(&self) -> bool {
        !self.tracks.is_empty() || self.last_uri.is_some()
    }

    pub(super) fn record_play_tracks(
        &mut self,
        tracks: &[Track],
        start_index: usize,
        context_uri: Option<String>,
        shuffle: bool,
    ) {
        self.tracks = tracks.to_vec();
        self.start_index = start_index.min(tracks.len().saturating_sub(1));
        self.context_uri = context_uri;
        self.last_uri = tracks.get(self.start_index).map(|t| t.uri.clone());
        self.shuffle = shuffle;
        self.position_ms = 0;
        self.was_playing = true;
        self.needs_reload_on_play = false;
    }

    pub(super) fn record_play_uri(&mut self, uri: &str) {
        self.tracks.clear();
        self.start_index = 0;
        self.context_uri = None;
        self.last_uri = Some(uri.to_string());
        self.position_ms = 0;
        self.was_playing = true;
        self.needs_reload_on_play = false;
    }

    pub(super) async fn sync_from_player(&mut self, p: &NativePlayer) {
        let snap = p.snapshot().await;
        self.volume = snap.volume.clamp(0.0, 1.0);
        self.shuffle = snap.shuffle;
        self.repeat_mode = snap.repeat_mode;
        self.position_ms = snap.position_ms;
        self.was_playing = snap.is_playing;
        if let Some(ref tr) = snap.current_track {
            self.last_uri = Some(tr.uri.clone());
            if let Some(pos) = self.tracks.iter().position(|t| t.uri == tr.uri) {
                self.start_index = pos;
            }
        }
        if snap.current_track.is_some() || self.last_snapshot.is_none() {
            self.last_snapshot = Some(snap);
        }
    }

    pub(super) async fn resume_on(&mut self, p: &NativePlayer, start_playing: bool) -> anyhow::Result<bool> {
        if !self.tracks.is_empty() {
            p.play_tracks_with_options(
                self.tracks.clone(),
                self.start_index,
                self.context_uri.clone(),
                self.shuffle,
                self.position_ms,
                start_playing,
            )
            .await?;
            self.needs_reload_on_play = false;
            return Ok(true);
        }
        if let Some(ref uri) = self.last_uri {
            p.play_uri_with_options(uri, self.position_ms, start_playing)?;
            self.needs_reload_on_play = false;
            return Ok(true);
        }
        Ok(false)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn reconnect_player(
    config: &AppConfig,
    event_tx: &EventSender<CoreEvent>,
    viz_tap: &Arc<AudioVizTap>,
    audio_output: &Arc<AudioOutputControl>,
    player: &mut Option<NativePlayer>,
    resume: &mut PlaybackResumeState,
    conn_id: u64,
    disconnected_tx: &UnboundedSender<PlayerInternalEvent>,
    sync_before_reconnect: bool,
) -> anyhow::Result<()> {
    if let Some(old) = player.take() {
        if sync_before_reconnect {
            resume.sync_from_player(&old).await;
        }
        old.shutdown();
    }
    let new_p = NativePlayer::connect(
        config,
        event_tx.clone(),
        viz_tap.clone(),
        audio_output.clone(),
        resume.volume,
        resume.last_snapshot.clone(),
        conn_id,
        disconnected_tx.clone(),
    )
    .await?;
    if resume.shuffle {
        let _ = new_p.set_shuffle(true).await;
    }
    if resume.repeat_mode != RepeatMode::Off {
        let _ = new_p.set_repeat(resume.repeat_mode).await;
    }
    if resume.has_playable_state() {
        resume.needs_reload_on_play = true;
    }
    *player = Some(new_p);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn ensure_player_ready(
    config: &AppConfig,
    event_tx: &EventSender<CoreEvent>,
    viz_tap: &Arc<AudioVizTap>,
    audio_output: &Arc<AudioOutputControl>,
    player: &mut Option<NativePlayer>,
    resume: &mut PlaybackResumeState,
    conn_seq: &mut u64,
    disconnected_tx: &UnboundedSender<PlayerInternalEvent>,
    pending_reconnect_at: &mut Option<tokio::time::Instant>,
    user_stopped: bool,
) {
    if user_stopped {
        return;
    }
    let needs_reconnect = match player.as_ref() {
        Some(p) => !p.is_alive(),
        None => crate::secrets::has_librespot_credentials(config),
    };
    if !needs_reconnect {
        return;
    }
    *pending_reconnect_at = None;
    *conn_seq += 1;
    match reconnect_player(
        config,
        event_tx,
        viz_tap,
        audio_output,
        player,
        resume,
        *conn_seq,
        disconnected_tx,
        true,
    )
    .await
    {
        Ok(()) => {
            info!("On-demand reconnected librespot session #{}", *conn_seq);
        }
        Err(e) => {
            warn!("On-demand librespot reconnect failed: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_play_tracks_and_uri_reset_needs_reload_on_play() {
        let mut resume = PlaybackResumeState {
            needs_reload_on_play: true,
            ..Default::default()
        };
        let track = Track {
            id: "test".to_string(),
            uri: "spotify:track:test".to_string(),
            name: "Test".to_string(),
            artists: "Artist".to_string(),
            album: "Album".to_string(),
            duration_ms: 180_000,
            cover_url: None,
        };
        resume.record_play_tracks(&[track], 0, None, false);
        assert!(!resume.needs_reload_on_play);
        resume.needs_reload_on_play = true;
        resume.record_play_uri("spotify:track:other");
        assert!(!resume.needs_reload_on_play);
    }
}
