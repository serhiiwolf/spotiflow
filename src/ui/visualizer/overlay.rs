use super::{paint_visualizer_canvas, with_alpha, VizRenderSnapshot};
use crate::audio_viz::VizMode;
use crate::models::{format_ms, NavSection, RepeatMode, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, play_circle_icon, MONO_FONT};
use crate::viz_sims::VizQuality;
use gpui::{
    canvas, div, prelude::*, px, relative, svg, Context, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ScrollWheelEvent, SharedString, WindowControlArea,
};

impl SpotiflowApp {
    /// Fullscreen Now Playing + Real-Time Audio Visualizer Overlay (`Spotiflow — 11 Visualizer Overlay`, `50:1010`).
    /// The visualization fills 100% of the window; all HUD chrome (top bar, floating dock,
    /// and status strip) automatically hides when the cursor is idle and reappears on mouse movement.
    pub fn render_visualizer_overlay(
        &self,
        is_fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let pb = &self.playback;
        let viz = &self.viz;
        let show_hud = self.viz_hud_visible;
        let show_status_bar = show_hud && !is_fullscreen;

        let snapshot = VizRenderSnapshot {
            mode: viz.mode,
            quality: viz.quality,
            bars: viz.bars,
            peaks: viz.peaks,
            waveform: viz.waveform,
            particles: viz.particles,
            fluid: if viz.mode == VizMode::Fluid {
                let mut guard = self.viz_fluid_snap.borrow_mut();
                viz.fluid.snapshot_into(std::sync::Arc::make_mut(&mut *guard));
                Some(std::sync::Arc::clone(&*guard))
            } else {
                None
            },
            reaction: if viz.mode == VizMode::Reaction {
                let mut guard = self.viz_reaction_snap.borrow_mut();
                viz.reaction.snapshot_into(std::sync::Arc::make_mut(&mut *guard));
                Some(std::sync::Arc::clone(&*guard))
            } else {
                None
            },
            bass: viz.bass,
            mid: viz.mid,
            treble: viz.treble,
            beat_pulse: viz.beat_pulse,
            plasma_wave_r: viz.plasma_wave_r,
            plasma_wave_strength: viz.plasma_wave_strength,
            phase: viz.phase,
            track_seed: viz.track_seed,
            theme,
        };

        let bpm_label = if viz.estimated_bpm > 0 {
            format!("320k · {} BPM", viz.estimated_bpm)
        } else if pb.is_playing {
            "320k · Live".to_string()
        } else {
            "Paused".to_string()
        };

        let (title, subtitle, current_uri, mini_cover) = match &pb.current_track {
            Some(t) => {
                let sub = if t.album.is_empty() {
                    t.artists.clone()
                } else {
                    format!("{} · {}", t.artists, t.album)
                };
                let cov = t
                    .cover_url
                    .as_deref()
                    .and_then(|u| self.cover_paths.get(u).cloned());
                (
                    SharedString::from(t.name.clone()),
                    SharedString::from(sub),
                    Some(t.uri.clone()),
                    cov,
                )
            }
            None => (
                SharedString::from("Nothing playing"),
                SharedString::from("Press Space to start playback"),
                None,
                None,
            ),
        };

        let is_current_liked = current_uri
            .as_deref()
            .map(|u| self.liked_uris.contains(u))
            .unwrap_or(false);

        let progress_ratio = if pb.duration_ms > 0 {
            (pb.position_ms as f32 / pb.duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let duration_ms = pb.duration_ms;
        let display_ratio = self.scrubbing_seek.unwrap_or(progress_ratio);
        let display_pos_ms = self
            .scrubbing_seek
            .map(|r| (duration_ms as f32 * r).round() as u32)
            .unwrap_or(pb.position_ms);
        let hover_seek_ratio = self.hover_seek_ratio;
        let is_scrubbing = self.scrubbing_seek.is_some();
        let show_seek_thumb = is_scrubbing || hover_seek_ratio.is_some();
        let vol_clamped = pb.volume.clamp(0.0, 1.0);
        let vol_pct = (vol_clamped * 100.0).round() as u32;
        let show_vol_thumb = self.hover_volume || self.dragging_volume;
        let seek_bounds_cell = self.seek_bar_bounds.clone();
        let vol_bounds_cell = self.volume_bar_bounds.clone();

        let mode_pills = VizMode::ALL.iter().enumerate().map(|(ix, &mode)| {
            let active = viz.mode == mode;
            div()
                .id(("viz-mode-pill", ix))
                .px(px(7.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(with_alpha(theme.accent_primary, 0.16))
                        .border_1()
                        .border_color(with_alpha(theme.accent_primary, 0.6))
                })
                .when(!active, |d| d.hover(|s| s.bg(theme.surface_elevated)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_handle.focus(window);
                    this.viz.mode = mode;
                    this.last_command_hint = format!("viz {}", mode.label().to_lowercase());
                    cx.notify();
                }))
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(10.0))
                        .text_color(if active {
                            theme.accent_primary
                        } else {
                            theme.text_muted
                        })
                        .child(mode.key_hint()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            theme.text_bright
                        } else {
                            theme.text_secondary
                        })
                        .child(mode.short_label()),
                )
        });

        let freq_labels = [
            "32 Hz", "64 Hz", "125 Hz", "250 Hz", "500 Hz", "1 kHz", "2 kHz", "4 kHz", "8 kHz",
            "16 kHz",
        ];

        div()
            .id("visualizer-fullscreen-overlay")
            .occlude()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .bg(theme.surface_canvas)
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                this.notify_visualizer_mouse_move(cx);
            }))
            // === FULL-BLEED GPU VISUALIZER CANVAS (always 100% size, zero layout jump) ===
            .child(
                div().absolute().inset_0().size_full().child(
                    canvas(
                        move |_bounds, _window, _cx| snapshot,
                        move |bounds, snap, window, _cx| {
                            paint_visualizer_canvas(bounds, &snap, window);
                        },
                    )
                    .size_full(),
                ),
            )
            // === FLOATING TOP HUD BAR (auto-hides when cursor is still) ===
            .when(show_hud, |root| {
                root.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(64.0))
                        .px(px(28.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .id("viz-top-drag-region")
                                .window_control_area(WindowControlArea::Drag)
                                .absolute()
                                .top(px(6.0))
                                .left(px(6.0))
                                .right(px(6.0))
                                .bottom(px(0.0)),
                        )
                    // Left: Brand + Live PCM Telemetry
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        svg()
                                            .path("icons/logo_mark.svg")
                                            .size(px(16.0))
                                            .text_color(theme.accent_primary),
                                    )
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(13.0))
                                            .text_color(theme.text_primary)
                                            .child("spotiflow"),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded_full()
                                    .bg(theme.surface_panel)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .size(px(6.0))
                                            .rounded_full()
                                            .bg(if pb.is_playing {
                                                with_alpha(
                                                    theme.accent_primary,
                                                    0.6 + viz.beat_pulse * 0.4,
                                                )
                                            } else {
                                                theme.text_muted
                                            }),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_secondary)
                                            .child(bpm_label),
                                    ),
                            ),
                    )
                    // Center: Mode Selector Pills
                    .child(
                        div()
                            .id("viz-mode-bar")
                            .occlude()
                            .px(px(6.0))
                            .py(px(5.0))
                            .rounded(px(10.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_default)
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .children(mode_pills),
                    )
                    // Right: Quality Pill + Fullscreen Pill + Close Overlay Button
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child({
                                let is_extra = viz.quality == VizQuality::Extra;
                                div()
                                    .id("viz-quality-btn")
                                    .occlude()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .bg(if is_extra {
                                        theme.surface_selected
                                    } else {
                                        theme.surface_panel
                                    })
                                    .border_1()
                                    .border_color(if is_extra {
                                        theme.accent_radio
                                    } else {
                                        theme.border_default
                                    })
                                    .hover(|s| s.bg(theme.surface_elevated))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_viz_quality(cx);
                                    }))
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .font_weight(FontWeight::BOLD)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .child("q"),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if is_extra {
                                                theme.accent_radio
                                            } else {
                                                theme.text_primary
                                            })
                                            .child(if is_extra { "EXTRA" } else { "NORMAL" }),
                                    )
                            })
                            .child(
                                div()
                                    .id("viz-fullscreen-btn")
                                    .occlude()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .bg(theme.surface_panel)
                                    .border_1()
                                    .border_color(if is_fullscreen {
                                        theme.accent_primary
                                    } else {
                                        theme.border_default
                                    })
                                    .hover(|s| s.bg(theme.surface_elevated))
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_primary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, _| {
                                        this.focus_handle.focus(window);
                                        window.toggle_fullscreen();
                                    }))
                                    .child("⛶ F11"),
                            )
                            .child(
                                div()
                                    .id("viz-close-btn")
                                    .occlude()
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .bg(theme.surface_panel)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .hover(|s| s.bg(theme.surface_elevated))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.close_visualizer(cx);
                                    }))
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .font_weight(FontWeight::BOLD)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .child("Esc"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_primary)
                                            .child("Close ×"),
                                    ),
                            ),
                    ),
                )
            })
            // === FLOATING BOTTOM CHROME (Freq axis + Now Playing Dock + optional Status Bar) ===
            .when(show_hud, |root| {
                root.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .flex()
                        .flex_col()
                        .when(viz.mode == VizMode::Spectrum, |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .px(px(76.0))
                                    .pb(px(10.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .children(freq_labels.iter().map(|hz| {
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(10.0))
                                            .text_color(theme.text_subtle)
                                            .child(*hz)
                                    })),
                            )
                        })
                        // Floating Now Playing + Transport Dock
                        .child(
                            div()
                                .w_full()
                                .px(px(28.0))
                                .pb(if show_status_bar { px(18.0) } else { px(26.0) })
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .w_full()
                                        .max_w(px(920.0))
                                        .h(px(84.0))
                            .px(px(20.0))
                            .rounded(px(14.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_default)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(24.0))
                            // Dock Left: Cover + Meta + Like
                            .child(
                                div()
                                    .w(px(248.0))
                                    .min_w(px(160.0))
                                    .flex_shrink()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(if pb.current_track.is_some() {
                                        cover_thumbnail(mini_cover, 50.0, 8.0, theme.accent_command)
                                    } else {
                                        div()
                                            .size(px(50.0))
                                            .flex_none()
                                            .rounded(px(8.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(18.0))
                                            .text_color(theme.accent_primary)
                                            .child("♬")
                                            .into_any_element()
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .text_size(px(14.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_bright)
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .child(subtitle),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("viz-like-btn")
                                            .size(px(26.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                if let Some(ref uri) = current_uri {
                                                    this.toggle_like_uri(uri, cx);
                                                }
                                            }))
                                            .child(
                                                svg()
                                                    .path(if is_current_liked {
                                                        "icons/heart_filled.svg"
                                                    } else {
                                                        "icons/heart_outline.svg"
                                                    })
                                                    .size(px(16.0))
                                                    .text_color(if is_current_liked {
                                                        theme.accent_liked
                                                    } else {
                                                        theme.text_muted
                                                    }),
                                            ),
                                    ),
                            )
                            // Dock Center: Transport + Scrubber
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(220.0))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(14.0))
                                            .child(
                                                div()
                                                    .id("viz-shuffle-btn")
                                                    .p(px(4.0))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.focus_handle.focus(window);
                                                        let next = !this.playback.shuffle;
                                                        this.playback.shuffle = next;
                                                        this.bridge.send(UiCommand::SetShuffle(next));
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        svg()
                                                            .path("icons/shuffle.svg")
                                                            .size(px(15.0))
                                                            .text_color(if pb.shuffle {
                                                                theme.accent_primary
                                                            } else {
                                                                theme.text_secondary
                                                            }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("viz-prev-btn")
                                                    .p(px(4.0))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, window, _| {
                                                        this.focus_handle.focus(window);
                                                        this.bridge.send(UiCommand::PrevTrack);
                                                    }))
                                                    .child(
                                                        svg()
                                                            .path("icons/prev.svg")
                                                            .size(px(16.0))
                                                            .text_color(theme.text_secondary),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("viz-play-btn")
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, window, _| {
                                                        this.focus_handle.focus(window);
                                                        this.bridge.send(UiCommand::TogglePlayPause);
                                                    }))
                                                    .child(play_circle_icon(
                                                        pb.is_playing,
                                                        &theme,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id("viz-next-btn")
                                                    .p(px(4.0))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, window, _| {
                                                        this.focus_handle.focus(window);
                                                        this.bridge.send(UiCommand::NextTrack);
                                                    }))
                                                    .child(
                                                        svg()
                                                            .path("icons/next.svg")
                                                            .size(px(16.0))
                                                            .text_color(theme.text_secondary),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("viz-repeat-btn")
                                                    .p(px(4.0))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.focus_handle.focus(window);
                                                        let next = this.playback.repeat_mode.next();
                                                        this.playback.repeat_mode = next;
                                                        this.bridge.send(UiCommand::SetRepeat(next));
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        svg()
                                                            .path("icons/repeat.svg")
                                                            .size(px(15.0))
                                                            .text_color(
                                                                if pb.repeat_mode != RepeatMode::Off {
                                                                    theme.accent_primary
                                                                } else {
                                                                    theme.text_secondary
                                                                },
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(11.0))
                                                    .text_color(if is_scrubbing {
                                                        theme.text_primary
                                                    } else {
                                                        theme.text_muted
                                                    })
                                                    .child(format_ms(display_pos_ms)),
                                            )
                                            .child(
                                                div()
                                                    .id("viz-scrubber-hit")
                                                    .relative()
                                                    .flex_1()
                                                    .h(px(14.0))
                                                    .flex()
                                                    .items_center()
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            |this,
                                                             ev: &MouseDownEvent,
                                                             window,
                                                             cx| {
                                                                this.focus_handle.focus(window);
                                                                this.begin_seek_scrub(
                                                                    ev.position.x,
                                                                    cx,
                                                                );
                                                            },
                                                        ),
                                                    )
                                                    .on_mouse_up(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            |this,
                                                             ev: &MouseUpEvent,
                                                             _window,
                                                             cx| {
                                                                this.finish_seek_scrub(
                                                                    ev.position.x,
                                                                    cx,
                                                                );
                                                            },
                                                        ),
                                                    )
                                                    .on_mouse_up_out(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            |this,
                                                             ev: &MouseUpEvent,
                                                             _window,
                                                             cx| {
                                                                this.finish_seek_scrub(
                                                                    ev.position.x,
                                                                    cx,
                                                                );
                                                            },
                                                        ),
                                                    )
                                                    .on_mouse_move(cx.listener(
                                                        |this,
                                                         ev: &MouseMoveEvent,
                                                         _window,
                                                         cx| {
                                                            this.update_seek_hover(
                                                                ev.position.x,
                                                                ev.pressed_button
                                                                    == Some(MouseButton::Left),
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .on_hover(cx.listener(
                                                        |this, hovered, _window, cx| {
                                                            if !hovered
                                                                && this.scrubbing_seek.is_none()
                                                            {
                                                                this.hover_seek_ratio = None;
                                                                cx.notify();
                                                            }
                                                        },
                                                    ))
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .h(px(4.0))
                                                            .rounded_full()
                                                            .bg(theme.surface_track_bg)
                                                            .overflow_hidden()
                                                            .child(
                                                                div()
                                                                    .h_full()
                                                                    .w(relative(display_ratio))
                                                                    .bg(theme.accent_primary),
                                                            ),
                                                    )
                                                    .when(
                                                        show_seek_thumb && duration_ms > 0,
                                                        |d| {
                                                            d.child(
                                                                div()
                                                                    .absolute()
                                                                    .top(px(2.0))
                                                                    .left(relative(display_ratio))
                                                                    .ml(px(-5.0))
                                                                    .size(px(10.0))
                                                                    .rounded_full()
                                                                    .bg(theme.text_primary)
                                                                    .border_1()
                                                                    .border_color(
                                                                        theme.accent_primary,
                                                                    ),
                                                            )
                                                        },
                                                    )
                                                    .when_some(
                                                        hover_seek_ratio
                                                            .filter(|_| duration_ms > 0),
                                                        |d, hr| {
                                                            let hover_ms =
                                                                (duration_ms as f32 * hr).round()
                                                                    as u32;
                                                            d.child(
                                                                div()
                                                                    .absolute()
                                                                    .bottom(px(16.0))
                                                                    .left(relative(hr))
                                                                    .ml(px(-22.0))
                                                                    .px(px(6.0))
                                                                    .py(px(2.0))
                                                                    .rounded(px(4.0))
                                                                    .bg(theme.surface_elevated)
                                                                    .border_1()
                                                                    .border_color(
                                                                        theme.border_subtle,
                                                                    )
                                                                    .font_family(MONO_FONT)
                                                                    .text_size(px(10.0))
                                                                    .line_height(px(12.0))
                                                                    .text_color(theme.text_primary)
                                                                    .whitespace_nowrap()
                                                                    .child(format_ms(hover_ms)),
                                                            )
                                                        },
                                                    )
                                                    .child(
                                                        canvas(
                                                            move |bounds, _, _| {
                                                                seek_bounds_cell.set(bounds);
                                                            },
                                                            |_, _, _, _| {},
                                                        )
                                                        .absolute()
                                                        .inset_0(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child(format_ms(pb.duration_ms)),
                                            ),
                                    ),
                            )
                            // Dock Right: Active VisualizerBtn + Queue + Volume
                            .child(
                                div()
                                    .w(px(210.0))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .id("viz-dock-toggle-btn")
                                            .size(px(28.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_selected)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                this.close_visualizer(cx);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/visualizer.svg")
                                                    .size(px(16.0))
                                                    .text_color(theme.accent_primary),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("viz-dock-queue-btn")
                                            .p(px(4.0))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                this.close_visualizer(cx);
                                                this.select_section(NavSection::Queue, cx);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/queue.svg")
                                                    .size(px(16.0))
                                                    .text_color(theme.text_secondary),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("viz-mute-btn")
                                            .p(px(4.0))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                this.toggle_mute(cx);
                                            }))
                                            .on_scroll_wheel(cx.listener(
                                                |this, ev: &ScrollWheelEvent, _window, cx| {
                                                    this.handle_volume_scroll(ev, cx);
                                                },
                                            ))
                                            .child(
                                                svg()
                                                    .path("icons/volume.svg")
                                                    .size(px(15.0))
                                                    .text_color(if vol_clamped <= 0.005 {
                                                        theme.accent_liked
                                                    } else {
                                                        theme.text_secondary
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("viz-vol-hit")
                                            .relative()
                                            .w(px(68.0))
                                            .h(px(14.0))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    |this, ev: &MouseDownEvent, window, cx| {
                                                        this.focus_handle.focus(window);
                                                        this.begin_volume_drag(ev.position.x, cx);
                                                    },
                                                ),
                                            )
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(
                                                    |this, ev: &MouseUpEvent, _window, cx| {
                                                        this.finish_volume_drag(ev.position.x, cx);
                                                    },
                                                ),
                                            )
                                            .on_mouse_up_out(
                                                MouseButton::Left,
                                                cx.listener(
                                                    |this, ev: &MouseUpEvent, _window, cx| {
                                                        this.finish_volume_drag(ev.position.x, cx);
                                                    },
                                                ),
                                            )
                                            .on_mouse_move(cx.listener(
                                                |this, ev: &MouseMoveEvent, _window, cx| {
                                                    this.update_volume_drag(
                                                        ev.position.x,
                                                        ev.pressed_button
                                                            == Some(MouseButton::Left),
                                                        cx,
                                                    );
                                                },
                                            ))
                                            .on_scroll_wheel(cx.listener(
                                                |this, ev: &ScrollWheelEvent, _window, cx| {
                                                    this.handle_volume_scroll(ev, cx);
                                                },
                                            ))
                                            .on_hover(cx.listener(|this, hovered, _window, cx| {
                                                if this.hover_volume != *hovered {
                                                    this.hover_volume = *hovered;
                                                    cx.notify();
                                                }
                                            }))
                                            .child(
                                                div()
                                                    .w_full()
                                                    .h(px(4.0))
                                                    .rounded_full()
                                                    .bg(theme.surface_track_bg)
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .w(relative(vol_clamped))
                                                            .bg(theme.accent_primary),
                                                    ),
                                            )
                                            .when(show_vol_thumb, |d| {
                                                d.child(
                                                    div()
                                                        .absolute()
                                                        .top(px(2.0))
                                                        .left(relative(vol_clamped))
                                                        .ml(px(-5.0))
                                                        .size(px(10.0))
                                                        .rounded_full()
                                                        .bg(theme.text_primary)
                                                        .border_1()
                                                        .border_color(theme.accent_primary),
                                                )
                                            })
                                            .child(
                                                canvas(
                                                    move |bounds, _, _| {
                                                        vol_bounds_cell.set(bounds);
                                                    },
                                                    |_, _, _, _| {},
                                                )
                                                .absolute()
                                                .inset_0(),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(30.0))
                                            .flex()
                                            .justify_end()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(if show_vol_thumb {
                                                theme.text_primary
                                            } else {
                                                theme.text_secondary
                                            })
                                            .child(format!("{vol_pct}%")),
                                    ),
                            ),
                    ),
            )
                        // === BOTTOM TUI STATUS BAR (hidden in fullscreen and when cursor is idle) ===
                        .when(show_status_bar, |d| {
                            d.child(
                                div()
                                    .h(px(28.0))
                                    .w_full()
                                    .px(px(16.0))
                                    .bg(theme.surface_chrome)
                                    .border_t_1()
                                    .border_color(theme.border_subtle)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .px(px(8.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.accent_primary)
                                                    .font_family(MONO_FONT)
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_size(px(10.0))
                                                    .text_color(theme.text_on_accent)
                                                    .child("VISUALIZER"),
                                            )
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(11.0))
                                                    .text_color(theme.chrome_secondary)
                                                    .child(match viz.active_formula_label() {
                                                        Some(formula) => format!(
                                                            ":viz · {} ({}/{}) · {formula}",
                                                            viz.mode.label(),
                                                            viz.mode.index() + 1,
                                                            VizMode::ALL.len()
                                                        ),
                                                        None => format!(
                                                            ":viz · {} ({}/{})",
                                                            viz.mode.label(),
                                                            viz.mode.index() + 1,
                                                            VizMode::ALL.len()
                                                        ),
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.chrome_subtle)
                                            .child("1-9 Mode · q Quality · s/r Shuffle/Repeat · f Like · m Mute · Shift+←/→ Seek · v/Esc Close"),
                                    ),
                            )
                        }),
                )
            })
    }
}
