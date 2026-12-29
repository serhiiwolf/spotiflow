use crate::models::UiCommand;
use crate::ui::app::{format_with_cursor, SpotiflowApp};
use crate::ui::components::{kbd_badge, MONO_FONT};
use gpui::{div, prelude::*, px, rgba, Context, FontWeight, SharedString};

impl SpotiflowApp {
    pub(super) fn render_add_to_playlist_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let track = self.target_track_for_menu.clone();
        let track_sub = track
            .as_ref()
            .map(|t| format!("{} · {}", t.name, t.artists))
            .unwrap_or_else(|| "Select a playlist".to_string());
        let owned = self.owned_playlists_filtered(&self.playlist_modal_input);
        let active_ix = if owned.is_empty() {
            0
        } else {
            self.overlay_cursor.min(owned.len() - 1)
        };
        let input_display = if self.playlist_modal_input.is_empty() {
            "Filter or create playlist... |".to_string()
        } else {
            format_with_cursor(&self.playlist_modal_input, self.playlist_modal_cursor)
        };
        let input_is_empty = self.playlist_modal_input.is_empty();
        let create_label = if self.playlist_modal_input.trim().is_empty() {
            "+ Create new playlist and add track".to_string()
        } else {
            format!(
                "+ Create \"{}\" and add track",
                self.playlist_modal_input.trim()
            )
        };

        let rows = owned.into_iter().take(8).enumerate().map(|(ix, pl)| {
            let is_selected = ix == active_ix;
            let pl_id = pl.id.clone();
            let pl_name = pl.name.clone();
            let click_track = track.clone();
            div()
                .id(("add-pl-row", ix))
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(8.0))
                .bg(if is_selected {
                    theme.surface_elevated
                } else {
                    theme.surface_canvas
                })
                .border_1()
                .border_color(if is_selected {
                    theme.accent_primary
                } else {
                    theme.surface_canvas
                })
                .hover(|s| s.bg(theme.surface_elevated))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(ref t) = click_track {
                        this.bridge.send(UiCommand::AddTrackToPlaylist {
                            playlist_id: pl_id.clone(),
                            playlist_name: pl_name.clone(),
                            track: t.clone(),
                        });
                    }
                    this.close_overlays(cx);
                }))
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
                                .font_weight(if is_selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(theme.text_primary)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(SharedString::from(pl.name)),
                        )
                        .when(is_selected, |d| {
                            d.child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_secondary)
                                    .child(format!("Owned · {} tracks", pl.track_count)),
                            )
                        }),
                )
                .child(if is_selected {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(11.0))
                                .text_color(theme.accent_primary)
                                .child("Add"),
                        )
                        .child(kbd_badge("↵", &theme))
                        .into_any_element()
                } else {
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(11.0))
                        .text_color(theme.text_muted)
                        .child(format!("{} tracks", pl.track_count))
                        .into_any_element()
                })
        });

        let create_track = track.clone();
        let create_name_raw = self.playlist_modal_input.trim().to_string();

        div()
            .id("overlay-backdrop-add-playlist")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x0000008C))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_overlays(cx);
            }))
            .child(
                div()
                    .id("add-playlist-modal")
                    .w(px(480.0))
                    .p(px(20.0))
                    .rounded(px(12.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_default)
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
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
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child("Add to playlist"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(SharedString::from(track_sub)),
                                    ),
                            )
                            .child(kbd_badge("Esc", &theme)),
                    )
                    .child(
                        div()
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.border_default)
                            .font_family(MONO_FONT)
                            .text_size(px(12.0))
                            .text_color(if input_is_empty {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .child(SharedString::from(input_display)),
                    )
                    .child(div().flex().flex_col().gap(px(6.0)).children(rows))
                    .child(
                        div()
                            .id("add-pl-create-new")
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .hover(|s| s.border_color(theme.accent_primary))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if let Some(ref t) = create_track {
                                    let name = if create_name_raw.is_empty() {
                                        format!("{} Mix", t.name)
                                    } else {
                                        create_name_raw.clone()
                                    };
                                    this.bridge.send(UiCommand::CreatePlaylist {
                                        name,
                                        is_public: false,
                                        initial_track: Some(t.clone()),
                                    });
                                }
                                this.close_overlays(cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_primary)
                                    .child(SharedString::from(create_label)),
                            )
                            .child(kbd_badge("Ctrl+↵", &theme)),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child("↑/↓ move · Enter add · Type to filter · Esc close"),
                    ),
            )
    }

    pub(super) fn render_create_playlist_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let is_public = self.playlist_create_public;
        let input_empty = self.playlist_modal_input.is_empty();
        let display = if input_empty {
            "Playlist name... |".to_string()
        } else {
            format_with_cursor(&self.playlist_modal_input, self.playlist_modal_cursor)
        };
        let can_submit = !self.playlist_modal_input.trim().is_empty();

        div()
            .id("overlay-backdrop-create-playlist")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x0000008C))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_overlays(cx);
            }))
            .child(
                div()
                    .id("create-playlist-modal")
                    .w(px(460.0))
                    .p(px(20.0))
                    .rounded(px(12.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_default)
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("Create playlist"),
                            )
                            .child(kbd_badge("Esc", &theme)),
                    )
                    .child(
                        div()
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.accent_primary)
                            .font_family(MONO_FONT)
                            .text_size(px(13.0))
                            .text_color(if input_empty {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .child(SharedString::from(display)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .p(px(4.0))
                                    .rounded(px(8.0))
                                    .bg(theme.surface_canvas)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .id("create-pl-private")
                                            .px(px(12.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(if !is_public {
                                                theme.surface_elevated
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(if !is_public {
                                                theme.accent_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.playlist_create_public = false;
                                                cx.notify();
                                            }))
                                            .child("Private"),
                                    )
                                    .child(
                                        div()
                                            .id("create-pl-public")
                                            .px(px(12.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(if is_public {
                                                theme.surface_elevated
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(if is_public {
                                                theme.accent_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.playlist_create_public = true;
                                                cx.notify();
                                            }))
                                            .child("Public"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("create-pl-cancel")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_canvas)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_overlays(cx);
                                            }))
                                            .child("Cancel"),
                                    )
                                    .child(
                                        div()
                                            .id("create-pl-submit")
                                            .px(px(14.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(if can_submit {
                                                theme.accent_primary
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if can_submit {
                                                theme.text_on_accent
                                            } else {
                                                theme.text_muted
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                let name = this.playlist_modal_input.trim().to_string();
                                                if !name.is_empty() {
                                                    this.bridge.send(UiCommand::CreatePlaylist {
                                                        name,
                                                        is_public: this.playlist_create_public,
                                                        initial_track: None,
                                                    });
                                                    this.close_overlays(cx);
                                                }
                                            }))
                                            .child("Create playlist"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child("Tab toggle visibility · Enter create · Esc cancel"),
                    ),
            )
    }

}
