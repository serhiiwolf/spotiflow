use crate::models::{ConnectionState, FeedbackKind, UiCommand};
use crate::ui::app::{format_with_cursor, InputMode, SpotiflowApp};
use crate::ui::components::MONO_FONT;
use crate::ui::theme::ThemeKind;
use crate::viz_sims::VizQuality;
use gpui::{div, prelude::*, px, Context, FontWeight, SharedString};

impl SpotiflowApp {
    pub(super) fn render_settings_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let scheme_cards = ThemeKind::ALL.into_iter().map(|kind| {
            let active = self.theme_kind == kind;
            let p = kind.palette();
            let swatches = [
                p.surface_canvas,
                p.surface_panel,
                p.text_primary,
                p.accent_primary,
                p.accent_secondary,
                p.accent_command,
            ];
            div()
                .id(kind.slug())
                .flex_1()
                .p(px(14.0))
                .rounded(px(8.0))
                .bg(if active {
                    theme.surface_selected
                } else {
                    theme.surface_elevated
                })
                .border_1()
                .border_color(if active {
                    theme.accent_primary
                } else {
                    theme.border_default
                })
                .flex()
                .flex_col()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(|s| s.border_color(theme.accent_primary))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_theme(kind, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_bright)
                                .child(kind.display_name()),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(11.0))
                                .text_color(if active {
                                    theme.accent_primary
                                } else {
                                    theme.text_muted
                                })
                                .child(if active { "ACTIVE" } else { "BASE" }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .children(swatches.into_iter().map(|c| {
                            div()
                                .flex_1()
                                .h(px(18.0))
                                .rounded(px(4.0))
                                .bg(c)
                                .border_1()
                                .border_color(theme.border_default)
                        })),
                )
        });

        let user_status = self
            .web_api_user
            .as_ref()
            .map(|u| format!("● OAuth Connected ({u})"))
            .unwrap_or_else(|| "○ Not Authorized".to_string());

        let player_status = match &self.player_connection {
            ConnectionState::Connected { username } => {
                format!("● Running ({username} · 320kbps)")
            }
            ConnectionState::Connecting => "◌ Connecting...".to_string(),
            ConnectionState::Error(e) => format!("✕ {e}"),
            ConnectionState::Disconnected => "○ Stopped".to_string(),
        };

        div()
            .id("settings-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .pb(px(12.0))
            .gap(px(18.0))
            .w_full()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(28.0))
                                    .line_height(px(34.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_bright)
                                    .child("Settings"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(theme.text_secondary)
                                    .child("Color schemes, Spotify OAuth PKCE & built-in librespot player"),
                            ),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .child(concat!("v", env!("CARGO_PKG_VERSION"), " · .env + SQLite")),
                    ),
            )
            // Appearance card (`10:413`)
            .child(
                div()
                    .p(px(18.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_secondary)
                                    .child("Appearance & color scheme"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(theme.text_muted)
                                    .child("Quick switch via ☰ or :theme <name>"),
                            ),
                    )
                    .child(div().flex().gap(px(12.0)).children(scheme_cards)),
            )
            // Auth & Player cards
            .child(
                div()
                    .flex()
                    .gap(px(16.0))
                    // Left: Spotify Account
                    .child(
                        div()
                            .flex_1()
                            .p(px(18.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_bright)
                                            .child("Spotify account"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_right()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.accent_connected)
                                            .child(SharedString::from(user_status)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child(if self.has_client_id {
                                        "SPOTIFY_CLIENT_ID loaded from .env · OAuth 2.0 PKCE active."
                                    } else {
                                        "Add SPOTIFY_CLIENT_ID to .env to enable Web API library & search."
                                    }),
                            )
                            // Inline SPOTIFY_CLIENT_ID onboarding row
                            .child({
                                let editing_cid = self.input_mode == InputMode::ClientId;
                                let cid_display = if editing_cid {
                                    format_with_cursor(&self.client_id_input, self.client_id_cursor)
                                } else if !self.client_id_input.is_empty() {
                                    self.client_id_input.clone()
                                } else if self.has_client_id {
                                    "SPOTIFY_CLIENT_ID  ••••••••".to_string()
                                } else {
                                    "Paste SPOTIFY_CLIENT_ID...".to_string()
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .id("settings-client-id-input")
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .px(px(10.0))
                                            .py(px(7.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_chrome)
                                            .border_1()
                                            .border_color(if editing_cid {
                                                theme.accent_primary
                                            } else {
                                                theme.border_default
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if editing_cid {
                                                theme.text_bright
                                            } else {
                                                theme.text_muted
                                            })
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .cursor_text()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                this.input_mode = InputMode::ClientId;
                                                cx.notify();
                                            }))
                                            .child(SharedString::from(cid_display)),
                                    )
                                    .child(
                                        div()
                                            .id("settings-save-client-id")
                                            .px(px(12.0))
                                            .py(px(7.0))
                                            .rounded(px(6.0))
                                            .bg(theme.text_bright)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_on_accent)
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let id = this.client_id_input.trim().to_string();
                                                if !id.is_empty() {
                                                    this.bridge.send(UiCommand::SaveClientId(id));
                                                } else {
                                                    this.status_banner = Some((
                                                        "Click the Client ID field and paste your Spotify Client ID first."
                                                            .to_string(),
                                                        false,
                                                    ));
                                                }
                                                this.input_mode = InputMode::Normal;
                                                cx.notify();
                                            }))
                                            .child("Save"),
                                    )
                                    .child(
                                        div()
                                            .id("settings-open-config-folder")
                                            .px(px(12.0))
                                            .py(px(7.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_primary))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::OpenConfigFolder);
                                            }))
                                            .child("Config folder"),
                                    )
                            })
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("settings-reauth-webapi")
                                            .px(px(14.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(theme.surface_selected)
                                                    .border_color(theme.accent_primary)
                                            })
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::ConnectWebApi);
                                            }))
                                            .child("Re-authorize Spotify"),
                                    )
                                    .child(
                                        div()
                                            .id("settings-logout-btn")
                                            .px(px(14.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_panel)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.border_color(theme.accent_liked)
                                                    .text_color(theme.accent_liked)
                                            })
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::Logout);
                                            }))
                                            .child("Log out"),
                                    ),
                            ),
                    )
                    // Right: Built-in librespot Player
                    .child(
                        div()
                            .flex_1()
                            .p(px(18.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_bright)
                                            .child("Player engine · librespot"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_right()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.accent_connected)
                                            .child(SharedString::from(player_status)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child("Native Rust WASAPI audio engine · 320kbps Vorbis · Spotify Connect receiver."),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("settings-auth-player")
                                            .px(px(14.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.accent_secondary)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.accent_secondary)
                                            .cursor_pointer()
                                            .hover(|s| s.bg(theme.surface_selected))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::ConnectPlayer);
                                            }))
                                            .child("Auth / Start Player"),
                                    )
                                    .child(
                                        div()
                                            .id("settings-stop-player")
                                            .px(px(14.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_liked))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::StopPlayer);
                                            }))
                                            .child("Stop"),
                                    ),
                            ),
                    ),
            )
            // Audio Output Device selector card (WASAPI)
            .child({
                let is_auto = self.selected_audio_output.is_none();
                let default_device_name = self
                    .audio_outputs
                    .iter()
                    .find(|d| d.is_default)
                    .map(|d| d.name.clone());
                let active_label = self
                    .active_audio_output
                    .clone()
                    .or_else(|| default_device_name.clone())
                    .unwrap_or_else(|| "No output device detected".to_string());

                let auto_subtitle = match &default_device_name {
                    Some(name) => format!("Follows Windows primary · {name}"),
                    None => "Follows Windows primary output automatically".to_string(),
                };

                let device_rows = self.audio_outputs.iter().enumerate().map(|(idx, dev)| {
                    let is_selected = self.selected_audio_output.as_deref() == Some(dev.name.as_str());
                    let is_active_now = self.active_audio_output.as_deref() == Some(dev.name.as_str());
                    let dev_name = dev.name.clone();
                    let is_default = dev.is_default;

                    div()
                        .id(("settings-audio-dev", idx))
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(6.0))
                        .bg(if is_selected {
                            theme.surface_selected
                        } else {
                            theme.surface_elevated
                        })
                        .border_1()
                        .border_color(if is_selected {
                            theme.accent_primary
                        } else if is_active_now {
                            theme.accent_connected
                        } else {
                            theme.border_default
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .hover(|s| s.border_color(theme.accent_primary))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_audio_output(Some(dev_name.clone()), cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .text_size(px(12.0))
                                        .text_color(if is_selected || is_active_now {
                                            theme.accent_connected
                                        } else {
                                            theme.text_muted
                                        })
                                        .child(if is_selected { "●" } else { "○" }),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(if is_selected {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if is_selected {
                                            theme.text_bright
                                        } else {
                                            theme.text_primary
                                        })
                                        .truncate()
                                        .child(SharedString::from(dev.name.clone())),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .flex_shrink_0()
                                .when(is_default, |el| {
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_panel)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(10.0))
                                            .text_color(theme.text_secondary)
                                            .child("WIN DEFAULT"),
                                    )
                                })
                                .when(is_active_now, |el| {
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_panel)
                                            .border_1()
                                            .border_color(theme.accent_connected)
                                            .font_family(MONO_FONT)
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.accent_connected)
                                            .child("PLAYING"),
                                    )
                                }),
                        )
                });

                div()
                    .p(px(18.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_info)
                                            .child("Audio output · WASAPI"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child("System Default automatically switches output when headphones disconnect or Windows changes primary audio."),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.accent_connected)
                                            .child(SharedString::from(format!("● {active_label}"))),
                                    )
                                    .child(
                                        div()
                                            .id("settings-audio-refresh")
                                            .px(px(10.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_primary))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::LoadAudioOutputs);
                                            }))
                                            .child("↻ Refresh"),
                                    ),
                            ),
                    )
                    // System Default (Auto-Follow) option
                    .child(
                        div()
                            .id("settings-audio-default")
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(6.0))
                            .bg(if is_auto {
                                theme.surface_selected
                            } else {
                                theme.surface_elevated
                            })
                            .border_1()
                            .border_color(if is_auto {
                                theme.accent_primary
                            } else {
                                theme.border_default
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(theme.accent_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_audio_output(None, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if is_auto {
                                                theme.accent_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child(if is_auto { "●" } else { "○" }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_bright)
                                                    .child("System Default (Auto-Follow)"),
                                            )
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child(SharedString::from(auto_subtitle)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(11.0))
                                    .text_color(if is_auto {
                                        theme.accent_primary
                                    } else {
                                        theme.text_muted
                                    })
                                    .child(if is_auto { "ACTIVE · AUTO" } else { "AUTO" }),
                            ),
                    )
                    // Enumerated Windows output devices
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .children(device_rows),
                    )
            })
            // Visualizer Quality, Audio Sync & Window card
            .child({
                let is_extra = self.viz.quality == VizQuality::Extra;
                let sync_ms = self.bridge.viz_tap().sync_delay_ms();
                div()
                    .p(px(18.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_radio)
                                    .child("VISUALIZER QUALITY & AUDIO SYNC"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("settings-viz-normal")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(if !is_extra {
                                                theme.surface_selected
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .border_1()
                                            .border_color(if !is_extra {
                                                theme.accent_primary
                                            } else {
                                                theme.border_default
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if !is_extra {
                                                theme.text_bright
                                            } else {
                                                theme.text_secondary
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_viz_quality(VizQuality::Normal, cx);
                                            }))
                                            .child("Normal"),
                                    )
                                    .child(
                                        div()
                                            .id("settings-viz-extra")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(if is_extra {
                                                theme.surface_selected
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .border_1()
                                            .border_color(if is_extra {
                                                theme.accent_radio
                                            } else {
                                                theme.border_default
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if is_extra {
                                                theme.text_bright
                                            } else {
                                                theme.text_secondary
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_viz_quality(VizQuality::Extra, cx);
                                            }))
                                            .child("Extra (HD)"),
                                    )
                                    .child(
                                        div()
                                            .ml(px(8.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .id("settings-sync-dec")
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .rounded(px(5.0))
                                                    .bg(theme.surface_elevated)
                                                    .border_1()
                                                    .border_color(theme.border_default)
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_primary)
                                                    .cursor_pointer()
                                                    .hover(|s| s.border_color(theme.accent_primary))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.adjust_viz_sync_ms(-20, cx);
                                                    }))
                                                    .child("-20ms"),
                                            )
                                            .child(
                                                div()
                                                    .px(px(8.0))
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_bright)
                                                    .child(format!("Sync: {sync_ms} ms")),
                                            )
                                            .child(
                                                div()
                                                    .id("settings-sync-inc")
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .rounded(px(5.0))
                                                    .bg(theme.surface_elevated)
                                                    .border_1()
                                                    .border_color(theme.border_default)
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_primary)
                                                    .cursor_pointer()
                                                    .hover(|s| s.border_color(theme.accent_primary))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.adjust_viz_sync_ms(20, cx);
                                                    }))
                                                    .child("+20ms"),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("settings-minimize-tray-btn")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(if self.minimize_to_tray {
                                        theme.surface_selected
                                    } else {
                                        theme.surface_elevated
                                    })
                                    .border_1()
                                    .border_color(if self.minimize_to_tray {
                                        theme.accent_primary
                                    } else {
                                        theme.border_default
                                    })
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(if self.minimize_to_tray {
                                        theme.accent_primary
                                    } else {
                                        theme.text_primary
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_minimize_to_tray(cx);
                                    }))
                                    .child(if self.minimize_to_tray {
                                        "● Minimize to tray: ON"
                                    } else {
                                        "Minimize to tray: OFF"
                                    }),
                            )
                            .child(
                                div()
                                    .id("settings-waveform-rec-btn")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(if self.waveform_recording {
                                        theme.surface_selected
                                    } else {
                                        theme.surface_elevated
                                    })
                                    .border_1()
                                    .border_color(if self.waveform_recording {
                                        theme.accent_primary
                                    } else {
                                        theme.border_default
                                    })
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(if self.waveform_recording {
                                        theme.accent_primary
                                    } else {
                                        theme.text_primary
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_waveform_recording(cx);
                                    }))
                                    .child(if self.waveform_recording {
                                        "● Waveform recording: ON (:waveform on|off)"
                                    } else {
                                        "Waveform recording: OFF (:waveform on|off)"
                                    }),
                            )
                            .child(
                                div()
                                    .id("settings-fullscreen-btn")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(theme.surface_elevated)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(theme.text_primary)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|_, _, window, _| {
                                        window.toggle_fullscreen();
                                    }))
                                    .child("⛶ Fullscreen (F11)"),
                            ),
                    )
            })
            .child({
                let disliked: Vec<_> = self
                    .feedback_entries
                    .iter()
                    .filter(|e| e.kind == FeedbackKind::Dislike)
                    .cloned()
                    .collect();
                let muted: Vec<_> = self
                    .feedback_entries
                    .iter()
                    .filter(|e| e.kind == FeedbackKind::MuteArtist)
                    .cloned()
                    .collect();
                let disliked_count = disliked.len();
                let muted_count = muted.len();
                let is_empty = disliked_count == 0 && muted_count == 0;

                div()
                    .w_full()
                    .p(px(20.0))
                    .rounded(px(12.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child("Taste manager"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child("Hidden tracks and muted artists excluded from local mixes and Smart Queue"),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child(format!("{disliked_count} disliked · {muted_count} muted")),
                            ),
                    )
                    .when(is_empty, |d| {
                        d.child(
                            div()
                                .w_full()
                                .p(px(16.0))
                                .rounded(px(8.0))
                                .bg(theme.surface_canvas)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_secondary)
                                        .child("No hidden tracks or muted artists"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(theme.text_muted)
                                        .child("Press x on any track to hide it from recommendations, or run :mute-artist in Command Palette"),
                                ),
                        )
                    })
                    .when(!is_empty, |d| {
                        d.child(
                            div()
                                .w_full()
                                .flex()
                                .items_start()
                                .gap(px(16.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.text_secondary)
                                                        .child("Disliked tracks"),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(MONO_FONT)
                                                        .text_size(px(11.0))
                                                        .text_color(theme.text_muted)
                                                        .child(format!("{disliked_count} items")),
                                                ),
                                        )
                                        .when(disliked.is_empty(), |col| {
                                            col.child(
                                                div()
                                                    .p(px(12.0))
                                                    .rounded(px(8.0))
                                                    .bg(theme.surface_canvas)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_muted)
                                                    .child("No disliked tracks"),
                                            )
                                        })
                                        .children(disliked.into_iter().enumerate().map(|(ix, entry)| {
                                            let uri = entry.target_uri.clone();
                                            div()
                                                .w_full()
                                                .px(px(12.0))
                                                .py(px(10.0))
                                                .rounded(px(8.0))
                                                .bg(theme.surface_canvas)
                                                .border_1()
                                                .border_color(theme.border_subtle)
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(12.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(2.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(13.0))
                                                                .text_color(theme.text_primary)
                                                                .whitespace_nowrap()
                                                                .overflow_hidden()
                                                                .child(SharedString::from(entry.label)),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(theme.text_muted)
                                                                .child("Hidden from recommendations"),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id(("taste-unblock-track", ix))
                                                        .px(px(12.0))
                                                        .py(px(4.0))
                                                        .rounded(px(6.0))
                                                        .bg(theme.surface_elevated)
                                                        .border_1()
                                                        .border_color(theme.border_subtle)
                                                        .text_size(px(11.0))
                                                        .text_color(theme.text_secondary)
                                                        .cursor_pointer()
                                                        .hover(|s| {
                                                            s.border_color(theme.accent_primary)
                                                                .text_color(theme.text_primary)
                                                        })
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            this.focus_handle.focus(window);
                                                            this.remove_feedback_entry(uri.clone(), cx);
                                                        }))
                                                        .child("Unblock"),
                                                )
                                        })),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.text_secondary)
                                                        .child("Muted artists"),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(MONO_FONT)
                                                        .text_size(px(11.0))
                                                        .text_color(theme.text_muted)
                                                        .child(format!("{muted_count} items")),
                                                ),
                                        )
                                        .when(muted.is_empty(), |col| {
                                            col.child(
                                                div()
                                                    .p(px(12.0))
                                                    .rounded(px(8.0))
                                                    .bg(theme.surface_canvas)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_muted)
                                                    .child("No muted artists"),
                                            )
                                        })
                                        .children(muted.into_iter().enumerate().map(|(ix, entry)| {
                                            let uri = entry.target_uri.clone();
                                            div()
                                                .w_full()
                                                .px(px(12.0))
                                                .py(px(10.0))
                                                .rounded(px(8.0))
                                                .bg(theme.surface_canvas)
                                                .border_1()
                                                .border_color(theme.border_subtle)
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(12.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(2.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(13.0))
                                                                .text_color(theme.text_primary)
                                                                .whitespace_nowrap()
                                                                .overflow_hidden()
                                                                .child(SharedString::from(entry.label)),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(theme.text_muted)
                                                                .child("Muted in mixes, radio and Smart Queue"),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id(("taste-unmute-artist", ix))
                                                        .px(px(12.0))
                                                        .py(px(4.0))
                                                        .rounded(px(6.0))
                                                        .bg(theme.surface_elevated)
                                                        .border_1()
                                                        .border_color(theme.border_subtle)
                                                        .text_size(px(11.0))
                                                        .text_color(theme.text_secondary)
                                                        .cursor_pointer()
                                                        .hover(|s| {
                                                            s.border_color(theme.accent_primary)
                                                                .text_color(theme.text_primary)
                                                        })
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            this.focus_handle.focus(window);
                                                            this.remove_feedback_entry(uri.clone(), cx);
                                                        }))
                                                        .child("Unmute"),
                                                )
                                        })),
                                ),
                        )
                    })
            })
    }
}
