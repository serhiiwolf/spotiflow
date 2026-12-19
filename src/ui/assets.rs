use anyhow::Result;
use gpui::{AssetSource, SharedString};
use std::borrow::Cow;
use std::path::PathBuf;

/// Serves all Figma-exported SVG icons embedded directly in the binary (with disk fallback),
/// so `spotiflow.exe` runs standalone from any working directory with zero missing icons.
pub struct SpotiflowAssets {
    fallback_dir: PathBuf,
}

impl SpotiflowAssets {
    pub fn new() -> Self {
        Self {
            fallback_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets"),
        }
    }
}

macro_rules! embedded_icons {
    ($path:expr, $( $key:literal => $file:literal ),* $(,)?) => {
        match $path {
            $(
                $key => return Ok(Some(Cow::Borrowed(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/",
                    $file
                ))))),
            )*
            _ => {}
        }
    };
}

impl AssetSource for SpotiflowAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        embedded_icons!(
            path,
            "icons/burger.svg" => "icons/burger.svg",
            "icons/chevron_down.svg" => "icons/chevron_down.svg",
            "icons/clock.svg" => "icons/clock.svg",
            "icons/gear.svg" => "icons/gear.svg",
            "icons/heart_bar.svg" => "icons/heart_bar.svg",
            "icons/heart_filled.svg" => "icons/heart_filled.svg",
            "icons/heart_outline.svg" => "icons/heart_outline.svg",
            "icons/logo_mark.svg" => "icons/logo_mark.svg",
            "icons/nav_home.svg" => "icons/nav_home.svg",
            "icons/nav_liked.svg" => "icons/nav_liked.svg",
            "icons/nav_note.svg" => "icons/nav_note.svg",
            "icons/nav_note_active.svg" => "icons/nav_note_active.svg",
            "icons/nav_playlists.svg" => "icons/nav_playlists.svg",
            "icons/next.svg" => "icons/next.svg",
            "icons/pause.svg" => "icons/pause.svg",
            "icons/play.svg" => "icons/play.svg",
            "icons/plus.svg" => "icons/plus.svg",
            "icons/prev.svg" => "icons/prev.svg",
            "icons/queue.svg" => "icons/queue.svg",
            "icons/radio.svg" => "icons/radio.svg",
            "icons/refresh.svg" => "icons/refresh.svg",
            "icons/repeat.svg" => "icons/repeat.svg",
            "icons/search.svg" => "icons/search.svg",
            "icons/shuffle.svg" => "icons/shuffle.svg",
            "icons/shuffle_hero.svg" => "icons/shuffle_hero.svg",
            "icons/speaker.svg" => "icons/speaker.svg",
            "icons/star.svg" => "icons/star.svg",
            "icons/sun.svg" => "icons/sun.svg",
            "icons/visualizer.svg" => "icons/visualizer.svg",
            "icons/volume.svg" => "icons/volume.svg",
            "icons/window_controls.svg" => "icons/window_controls.svg",
        );

        let full = self.fallback_dir.join(path);
        if full.exists() {
            let bytes = std::fs::read(full)?;
            return Ok(Some(Cow::Owned(bytes)));
        }
        Ok(None)
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![
            "icons/burger.svg".into(),
            "icons/chevron_down.svg".into(),
            "icons/clock.svg".into(),
            "icons/gear.svg".into(),
            "icons/heart_bar.svg".into(),
            "icons/heart_filled.svg".into(),
            "icons/heart_outline.svg".into(),
            "icons/logo_mark.svg".into(),
            "icons/nav_home.svg".into(),
            "icons/nav_liked.svg".into(),
            "icons/nav_note.svg".into(),
            "icons/nav_note_active.svg".into(),
            "icons/nav_playlists.svg".into(),
            "icons/next.svg".into(),
            "icons/pause.svg".into(),
            "icons/play.svg".into(),
            "icons/plus.svg".into(),
            "icons/prev.svg".into(),
            "icons/queue.svg".into(),
            "icons/radio.svg".into(),
            "icons/refresh.svg".into(),
            "icons/repeat.svg".into(),
            "icons/search.svg".into(),
            "icons/shuffle.svg".into(),
            "icons/shuffle_hero.svg".into(),
            "icons/speaker.svg".into(),
            "icons/star.svg".into(),
            "icons/sun.svg".into(),
            "icons/visualizer.svg".into(),
            "icons/volume.svg".into(),
            "icons/window_controls.svg".into(),
        ])
    }
}
