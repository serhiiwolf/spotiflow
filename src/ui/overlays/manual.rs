use crate::ui::app::{OverlayKind, SpotiflowApp};
use crate::ui::components::MONO_FONT;
use gpui::{div, prelude::*, px, rgba, Context, FontWeight};

impl SpotiflowApp {
    /// Figma `Overlay — Keybindings & Manual (? / :man)` (`59:1337`, 820px centered 2-column modal)
    pub(super) fn render_manual_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let render_section = |title: &'static str,
                              title_color: gpui::Rgba,
                              rows: &[(&'static str, &'static str)]| {
            let items = rows.iter().map(|(keys, desc)| {
                div()
                    .w_full()
                    .py(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.border_default)
                            .font_family(MONO_FONT)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(11.0))
                            .line_height(px(15.0))
                            .text_color(theme.accent_primary)
                            .whitespace_nowrap()
                            .child(*keys),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(theme.text_primary)
                            .child(*desc),
                    )
            });

            div()
                .w_full()
                .p(px(12.0))
                .rounded(px(6.0))
                .bg(theme.surface_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .pb(px(4.0))
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(11.0))
                        .text_color(title_color)
                        .child(title),
                )
                .children(items)
        };

        const PLAYBACK_KEYS: [(&str, &str); 12] = [
            ("Space", "Play / Pause current track (:play)"),
            ("n/> · p/<", "Next / Previous track (:next / :prev)"),
            ("h/l · ←/→", "Seek ±10s · Drag scrubber w/ hover time (:seek)"),
            ("+ / - · Wheel", "Volume ±5% · Drag or scroll over volume (:v)"),
            ("m", "Mute / Unmute audio (:mute / :unmute)"),
            ("f · x", "Like (:like) / Dislike track (:dislike)"),
            ("L · W", "Synced Lyrics (:lyrics) · Waveform view (:wave)"),
            ("a", "Toggle endless Smart Queue (:autoplay)"),
            ("s · r", "Shuffle / Repeat (in Lyrics: r refetches LRCLIB)"),
            ("d", "Spotify Connect Devices (j/k+Enter, :devices)"),
            ("F · g", "Instant Flow (:flow) / Seed Radio (Lyrics: g sync)"),
            ("Ctrl+P", "Start / Stop built-in player (:player)"),
        ];

        const NAV_KEYS: [(&str, &str); 12] = [
            ("1 2 3 4 5", "Home · Liked · Playlists · Queue · Recent"),
            (",  (б)", "Open Settings, Tray & Taste Manager (:settings)"),
            ("j / k  ↑↓", "Move cursor (Tracks, Playlists, Lyrics, Menus)"),
            ("P · RMB / ⋯", "Add to playlist (:pl-add) · Track context menu"),
            ("Q · Del", "Queue track (:queue-add) / Remove (Queue/Owned)"),
            ("Shift+J/K", "Reorder Queue (or drag ⋮⋮ handle with mouse)"),
            ("Backspace", "Navigate back (Artist / Album / Lyrics / Wave)"),
            ("h/l · Tab", "Home grid move / Cycle Home filters"),
            ("Enter", "Open / Play track / Seek selected lyric line"),
            ("Shift+Enter", "Play selected Home mix immediately"),
            ("/  Ctrl+K", "Focus Search (←/→, Home/End, Ctrl+Bksp, Ctrl+L)"),
            ("R · t/T · b", "Home refresh / Similar · Themes · Brand menu"),
        ];

        const VIZ_KEYS: [(&str, &str); 9] = [
            ("v", "Toggle fullscreen Audio Visualizer (:viz)"),
            ("1 – 9", "Switch visualizer mode (in Viz)"),
            ("[ / ] h/l ←→", "Prev/Next viz mode · Shift+←/→ seek ±10s"),
            ("q · { / }", "Toggle Normal/Extra · Sync delay ±20ms"),
            ("F11", "Toggle native fullscreen (:fs)"),
            (": · Tab", "Command Palette · Autocomplete command"),
            ("Alt+↑/↓", "Command history (or Ctrl+P/N, ↑ on empty)"),
            ("? · Esc", "Toggle Manual (:man) / Close overlay"),
            ("Ctrl+Q", "Quit Spotiflow (:quit) · Ctrl+Shift+A Auth"),
        ];

        const CMD_KEYS: [(&str, &str); 15] = [
            (":lyrics", "Toggle synced LRCLIB lyrics for active track (L)"),
            (":waveform [on|off]", "Open Waveform view (W) or toggle SQLite recording"),
            (":queue-add", "Add selected track to playback queue (Q)"),
            (":queue-clear", "Clear upcoming tracks from playback queue"),
            (":man", "Open Keybindings & Command Manual (?)"),
            (":discover · :daily", "Open Local Discover Weekly / Daily Mix 01"),
            (":mood <preset>", "focus | energy | chill | night | match"),
            (":autoplay [on|off]", "Toggle Smart Queue (:autoplay now to fill)"),
            (":dislike · :taste", "Hide track (:mute-artist, :undo) / Taste stats"),
            (":devices [name]", "Open Connect picker or transfer directly"),
            (":viz [1-9|extra]", "Launch visualizer, mode, or quality"),
            (":viz sync <ms>", "Adjust speaker-sync delay (default 480)"),
            (":theme <name|next>", "gruvbox-dark | gruvbox-light | redbull-suzuka"),
            (":pl <name|new|delete>", "Jump, :pl new <name>, :pl delete, or :pl-add"),
            (":logout · :auth", "Sign out & clear tokens · Re-auth Spotify"),
        ];

        div()
            .id("overlay-backdrop-manual")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x0000008C))
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.overlay = OverlayKind::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("manual-modal-card")
                    .w(px(820.0))
                    .max_w_full()
                    .p(px(18.0))
                    .rounded(px(10.0))
                    .bg(theme.surface_panel)
                    .border_2()
                    .border_color(theme.border_strong)
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Header
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_size(px(15.0))
                                                    .text_color(theme.accent_primary)
                                                    .child("SPOTIFLOW MANUAL"),
                                            )
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.surface_elevated)
                                                    .border_1()
                                                    .border_color(theme.border_default)
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(10.0))
                                                    .text_color(theme.accent_command)
                                                    .child(":man  ·  ?"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child("Keyboard-first navigation, playback shortcuts & Command Palette reference"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("manual-close-btn")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(theme.surface_elevated)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(theme.surface_selected)
                                            .text_color(theme.text_bright)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.overlay = OverlayKind::None;
                                        cx.notify();
                                    }))
                                    .child("Esc ×"),
                            ),
                    )
                    // 2-Column Cheat-Sheet Body
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.0))
                                    .child(render_section(
                                        "PLAYBACK & AUDIO",
                                        theme.accent_connected,
                                        &PLAYBACK_KEYS,
                                    ))
                                    .child(render_section(
                                        "NAVIGATION & LIBRARY",
                                        theme.accent_info,
                                        &NAV_KEYS,
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.0))
                                    .child(render_section(
                                        "VISUALIZER & OVERLAYS",
                                        theme.accent_radio,
                                        &VIZ_KEYS,
                                    ))
                                    .child(render_section(
                                        "COMMAND PALETTE (:)",
                                        theme.accent_command,
                                        &CMD_KEYS,
                                    )),
                            ),
                    )
                    // Footer
                    .child(
                        div()
                            .w_full()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child("EN & UK keyboard layouts supported (e.g. :рщьу, м, в, і, к, Ctrl+Q quit)"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_subtle)
                                    .child("Press ? or Esc to close"),
                            ),
                    ),
            )
    }

}
