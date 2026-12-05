use gpui::{rgb, Rgba};

/// Crisp dark Spotify-inspired palette tuned for low visual noise and high legibility.
pub struct Theme;

impl Theme {
    pub fn bg_base() -> Rgba {
        rgb(0x0F0F12)
    }

    pub fn bg_sidebar() -> Rgba {
        rgb(0x141418)
    }

    pub fn bg_surface() -> Rgba {
        rgb(0x1B1B22)
    }

    pub fn bg_surface_hover() -> Rgba {
        rgb(0x25252F)
    }

    pub fn bg_active_row() -> Rgba {
        rgb(0x222D27)
    }

    pub fn bg_player_bar() -> Rgba {
        rgb(0x121216)
    }

    pub fn border() -> Rgba {
        rgb(0x262630)
    }

    pub fn accent() -> Rgba {
        rgb(0x1DB954)
    }

    pub fn accent_hover() -> Rgba {
        rgb(0x1ED760)
    }

    pub fn text_primary() -> Rgba {
        rgb(0xF4F4F5)
    }

    pub fn text_secondary() -> Rgba {
        rgb(0xA1A1AA)
    }

    pub fn text_muted() -> Rgba {
        rgb(0x71717A)
    }

    pub fn danger() -> Rgba {
        rgb(0xEF4444)
    }

    pub fn warning() -> Rgba {
        rgb(0xF59E0B)
    }
}
