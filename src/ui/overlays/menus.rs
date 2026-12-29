use crate::models::{NavSection, UiCommand};
use crate::ui::app::{OverlayKind, SpotiflowApp};
use crate::ui::components::MONO_FONT;
use crate::ui::theme::ThemeKind;
use gpui::{div, prelude::*, px, rgba, svg, Context, FontWeight, Pixels, SharedString, Size};

impl SpotiflowApp {
    /// Figma `Overlay — Spotiflow Title Menu` (`43:1147`, 256px width anchored top-left under `♬ spotiflow ▾`)
    pub(super) fn render_brand_menu_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let recent_active = self.overlay_cursor == 0;
        let top_active = self.overlay_cursor == 1;

        let menu_row = |id: &'static str,
                        icon_path: &'static str,
                        icon_color: gpui::Rgba,
                        label: &'static str,
                        cmd_hint: &'static str,
                        active: bool,
                        target: NavSection,
                        cx: &mut Context<Self>| {
            let base = div()
                .id(id)
                .w_full()
                .px(px(10.0))
                .py(px(9.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer();

            let styled = if active {
                base.bg(theme.surface_selected)
                    .border_1()
                    .border_color(theme.accent_primary)
            } else {
                base.hover(|s| s.bg(theme.surface_elevated))
            };

            styled
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.focus_handle.focus(window);
                    this.select_section(target.clone(), cx);
                }))
                .child(svg().path(icon_path).size(px(15.0)).text_color(icon_color))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            theme.text_bright
                        } else {
                            theme.text_primary
                        })
                        .child(label),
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
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(11.0))
                        .line_height(px(14.0))
                        .text_color(theme.accent_command)
                        .child(cmd_hint),
                )
        };

        div()
            .id("overlay-backdrop-brand")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.overlay = OverlayKind::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("spotiflow-brand-menu-card")
                    .absolute()
                    .top(px(52.0))
                    .left(px(68.0))
                    .w(px(256.0))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_strong)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .w_full()
                            .px(px(6.0))
                            .pb(px(4.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_secondary)
                                    .child("SPOTIFLOW MENU"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_subtle)
                                    .child("♬ title ▾"),
                            ),
                    )
                    .child(menu_row(
                        "brand-menu-recent",
                        "icons/clock.svg",
                        theme.accent_connected,
                        "Recently Played",
                        ":recently",
                        recent_active,
                        NavSection::Recent,
                        cx,
                    ))
                    .child(menu_row(
                        "brand-menu-top",
                        "icons/star.svg",
                        theme.accent_secondary,
                        "Top Tracks",
                        ":top",
                        top_active,
                        NavSection::TopTracks,
                        cx,
                    ))
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .w_full()
                            .px(px(8.0))
                            .pt(px(4.0))
                            .pb(px(2.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child("Click ♬ spotiflow ▾ anytime"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_subtle)
                                    .child("Esc"),
                            ),
                    ),
            )
    }

    /// Figma `Overlay — Theme Burger Menu` (`14:1037`, 280px width anchored top-right)
    pub(super) fn render_theme_burger_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let options = ThemeKind::ALL.into_iter().enumerate().map(|(ix, kind)| {
            let active = self.theme_kind == kind;
            let cursor = self.overlay_cursor == ix;
            let dots = kind.preview_dots();

            let row = div()
                .id(("burger-theme", ix))
                .w_full()
                .px(px(10.0))
                .py(px(9.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer();

            let styled = if cursor || active {
                row.bg(theme.surface_selected)
                    .border_1()
                    .border_color(if cursor {
                        theme.accent_primary
                    } else {
                        theme.border_strong
                    })
            } else {
                row.hover(|s| s.bg(theme.surface_elevated))
            };

            styled
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.set_theme(kind, cx);
                    this.overlay = OverlayKind::None;
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .children(
                            dots.into_iter()
                                .map(|c| div().size(px(8.0)).rounded_full().bg(c)),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(if active { 14.0 } else { 13.0 }))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            theme.text_bright
                        } else {
                            theme.text_primary
                        })
                        .child(kind.display_name()),
                )
                .children(active.then(|| {
                    div()
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(11.0))
                        .text_color(theme.accent_primary)
                        .child("✓")
                }))
        });

        div()
            .id("overlay-backdrop-theme")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.overlay = OverlayKind::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("theme-burger-card")
                    .absolute()
                    .top(px(52.0))
                    .right(px(16.0))
                    .w(px(280.0))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_strong)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .w_full()
                            .px(px(6.0))
                            .pb(px(4.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_secondary)
                                    .child("COLOR SCHEME"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_subtle)
                                    .child(":theme"),
                            ),
                    )
                    .children(options)
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .id("burger-open-settings")
                            .w_full()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.surface_elevated))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.overlay = OverlayKind::None;
                                this.select_section(NavSection::Settings, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child("Customize in Settings..."),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(theme.text_muted)
                                    .child("→"),
                            ),
                    ),
            )
    }

    pub(super) fn render_track_context_menu_overlay(
        &self,
        window_size: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let Some(track) = self.target_track_for_menu.clone() else {
            return div().into_any_element();
        };
        let is_liked = self.liked_uris.contains(&track.uri);
        let owned_playlist_id = match &self.active_section {
            NavSection::Playlist { id, .. } if self.is_owned_playlist(id) => Some(id.clone()),
            _ => None,
        };
        let is_queue_removable = self.active_section == NavSection::Queue
            && self.target_track_row_index.map(|i| i >= 1).unwrap_or(false);
        let queue_row_ix = self.target_track_row_index;

        let menu_item = |id: &'static str,
                         label: &'static str,
                         hint: &'static str,
                         danger: bool,
                         on_click: Box<dyn Fn(&mut SpotiflowApp, &mut Context<SpotiflowApp>)>| {
            div()
                .id(id)
                .w_full()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .hover(|s| s.bg(theme.surface_elevated))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    on_click(this, cx);
                }))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(if danger {
                            theme.accent_liked
                        } else {
                            theme.text_primary
                        })
                        .child(label),
                )
                .when(!hint.is_empty(), |d| {
                    d.child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(10.0))
                            .text_color(if danger {
                                theme.accent_liked
                            } else {
                                theme.text_muted
                            })
                            .child(hint),
                    )
                })
        };

        let t_next = track.clone();
        let t_queue = track.clone();
        let t_pl = track.clone();
        let t_radio = track.clone();
        let t_artist = track
            .artists
            .split(',')
            .next()
            .unwrap_or(&track.artists)
            .trim()
            .to_string();
        let t_like_uri = track.uri.clone();
        let t_dislike = track.clone();
        let t_rem_uri = track.uri.clone();
        let t_rem_name = track.name.clone();

        let mut card = div()
            .id("track-context-menu-card")
            .w(px(272.0))
            .p(px(8.0))
            .rounded(px(8.0))
            .bg(theme.surface_panel)
            .border_1()
            .border_color(theme.border_default)
            .shadow_xl()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .on_click(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .mb(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(SharedString::from(track.name.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(SharedString::from(track.artists.clone())),
                    ),
            )
            .child(menu_item(
                "ctx-play-next",
                "Play next",
                "Queue top",
                false,
                Box::new(move |this, cx| {
                    this.bridge.send(UiCommand::PlayNext(t_next.clone()));
                    this.close_overlays(cx);
                }),
            ))
            .child(menu_item(
                "ctx-add-queue",
                "Add to queue",
                "Q",
                false,
                Box::new(move |this, cx| {
                    this.bridge
                        .send(UiCommand::AddToQueue(vec![t_queue.clone()]));
                    this.close_overlays(cx);
                }),
            ))
            .child(div().w_full().h(px(1.0)).my(px(4.0)).bg(theme.border_subtle))
            .child(menu_item(
                "ctx-add-playlist",
                "Add to playlist...",
                "P",
                false,
                Box::new(move |this, cx| {
                    this.open_add_to_playlist(t_pl.clone(), cx);
                }),
            ))
            .child(menu_item(
                "ctx-start-radio",
                "Start track radio",
                "g",
                false,
                Box::new(move |this, cx| {
                    this.bridge
                        .send(UiCommand::SeedRadioFromTrack(t_radio.clone()));
                    this.close_overlays(cx);
                }),
            ))
            .child(menu_item(
                "ctx-go-artist",
                "Go to artist",
                "",
                false,
                Box::new(move |this, cx| {
                    this.close_overlays(cx);
                    if !t_artist.is_empty() {
                        this.pending_artist_lookup = true;
                        this.bridge
                            .send(UiCommand::OpenArtistByName(t_artist.clone()));
                        cx.notify();
                    }
                }),
            ))
            .child(div().w_full().h(px(1.0)).my(px(4.0)).bg(theme.border_subtle))
            .child(menu_item(
                "ctx-toggle-like",
                if is_liked {
                    "Remove from Liked"
                } else {
                    "Save to Liked"
                },
                "f",
                false,
                Box::new(move |this, cx| {
                    let save = !is_liked;
                    if save {
                        this.liked_uris.insert(t_like_uri.clone());
                    } else {
                        this.liked_uris.remove(&t_like_uri);
                    }
                    this.bridge.send(UiCommand::ToggleLikeTrack {
                        uri: t_like_uri.clone(),
                        save,
                    });
                    this.close_overlays(cx);
                }),
            ))
            .child(menu_item(
                "ctx-dislike",
                "Hide from recommendations",
                "x",
                false,
                Box::new(move |this, cx| {
                    this.dislike_track(t_dislike.clone(), cx);
                    this.close_overlays(cx);
                }),
            ));

        if is_queue_removable {
            if let Some(ix) = queue_row_ix {
                card = card.child(menu_item(
                    "ctx-remove-queue",
                    "Remove from queue",
                    "Del",
                    true,
                    Box::new(move |this, cx| {
                        this.remove_from_queue(ix, cx);
                        this.close_overlays(cx);
                    }),
                ));
            }
        }

        if let Some(pl_id) = owned_playlist_id {
            card = card.child(menu_item(
                "ctx-remove-playlist",
                "Remove from playlist",
                "Del",
                true,
                Box::new(move |this, cx| {
                    this.bridge.send(UiCommand::RemoveTrackFromPlaylist {
                        playlist_id: pl_id.clone(),
                        track_uri: t_rem_uri.clone(),
                        track_name: t_rem_name.clone(),
                    });
                    this.close_overlays(cx);
                }),
            ));
        }

        let backdrop = div()
            .id("overlay-backdrop-track-ctx")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_overlays(cx);
            }));

        if let Some((mx, my)) = self.context_menu_pos {
            let max_left = (f32::from(window_size.width) - 288.0).max(16.0);
            let max_top = (f32::from(window_size.height) - 340.0).max(56.0);
            let left_px = (mx - 240.0).clamp(16.0, max_left);
            let top_px = (my - 20.0).clamp(56.0, max_top);
            backdrop
                .child(div().absolute().left(px(left_px)).top(px(top_px)).child(card))
                .into_any_element()
        } else {
            backdrop
                .bg(rgba(0x00000050))
                .flex()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element()
        }
    }
}
