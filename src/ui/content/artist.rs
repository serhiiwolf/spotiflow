use super::camelot_key_badge;
use crate::models::{format_followers, ArtistAlbumFilter, GenreCluster, NavSection, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, kbd_badge, MONO_FONT};
use gpui::{div, img, prelude::*, px, Context, FontWeight, ObjectFit, SharedString};

impl SpotiflowApp {
    /// Studio Artist View (`NavSection::Artist`):
    /// Breadcrumb Back bar + Hero Header (`Play Top`, `Shuffle`, `Artist Radio`, `Mute`) +
    /// Popular Top Tracks + Discography (`All`/`Albums`/`Singles`) + Fans Also Like.
    pub(super) fn render_artist_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let profile = self.active_artist_profile.clone();
        let playing_key = self
            .playback
            .current_track
            .as_ref()
            .and_then(|c| self.track_keys.get(&c.uri).copied());

        let back_label = match self.nav_history.last() {
            Some(NavSection::Artist { name, .. }) => format!("← Back to {name}"),
            Some(NavSection::Home) => "← Back to Home".to_string(),
            _ => "← Back to Search".to_string(),
        };

        let Some(profile) = profile else {
            return div()
                .id("artist-screen-scroll")
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(theme.text_muted)
                .child("Loading artist profile...");
        };

        let artist = profile.artist.clone();
        let artist_avatar_path = artist
            .image_url
            .as_deref()
            .and_then(|u| self.cover_paths.get(u).cloned());
        let has_avatar = artist_avatar_path.is_some();
        let initials = artist.initials();
        let cluster = GenreCluster::classify(&artist.genres);
        let followers_chunk = artist
            .followers
            .map(|f| format!(" · {} followers", format_followers(f)))
            .unwrap_or_default();
        let hero_eyebrow = if !cluster.label().is_empty() {
            format!("Artist · {}{followers_chunk}", cluster.display_name())
        } else {
            format!("Artist{followers_chunk}")
        };
        let is_muted = self
            .muted_artists
            .iter()
            .any(|m| m.eq_ignore_ascii_case(&artist.name));

        let top_tracks = &profile.top_tracks;
        let radio_artist = artist.to_top_artist();
        let mute_artist_name = artist.name.clone();

        let filtered_albums: Vec<_> = profile
            .albums
            .iter()
            .filter(|al| match self.artist_album_filter {
                ArtistAlbumFilter::All => true,
                ArtistAlbumFilter::Albums => al.album_type == "ALBUM",
                ArtistAlbumFilter::Singles => al.album_type == "SINGLE",
            })
            .cloned()
            .collect();

        let album_chip = |id: &'static str,
                          label: &'static str,
                          kind: ArtistAlbumFilter,
                          cx: &mut Context<Self>| {
            let selected = self.artist_album_filter == kind;
            div()
                .id(id)
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .bg(if selected {
                    theme.accent_info
                } else {
                    theme.surface_panel
                })
                .border_1()
                .border_color(if selected {
                    theme.accent_info
                } else {
                    theme.border_default
                })
                .cursor_pointer()
                .font_family(MONO_FONT)
                .text_size(px(10.0))
                .font_weight(FontWeight::BOLD)
                .text_color(if selected {
                    theme.text_on_accent
                } else {
                    theme.text_secondary
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.artist_album_filter = kind;
                    cx.notify();
                }))
                .child(label)
        };

        div()
            .id(SharedString::from(format!(
                "artist-screen-scroll-{}",
                artist.id
            )))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_y_scroll()
            .gap(px(18.0))
            .pb(px(24.0))
            // 1. Breadcrumb row
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .id("artist-back-btn")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_default)
                            .hover(|s| {
                                s.bg(theme.surface_elevated)
                                    .border_color(theme.accent_info)
                            })
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.navigate_back(cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_bright)
                                    .child(back_label),
                            )
                            .child(kbd_badge("Backspace", &theme)),
                    ),
            )
            // 2. Hero Card
            .child(
                div()
                    .w_full()
                    .p(px(18.0))
                    .rounded(px(12.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .items_center()
                    .gap(px(20.0))
                    .child(
                        div()
                            .w(px(108.0))
                            .h(px(108.0))
                            .rounded_full()
                            .overflow_hidden()
                            .flex_shrink_0()
                            .bg(theme.accent_info)
                            .border_2()
                            .border_color(theme.border_strong)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(artist_avatar_path, |d, path| {
                                d.child(
                                    img(path)
                                        .w(px(108.0))
                                        .h(px(108.0))
                                        .rounded_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                            })
                            .when(!has_avatar, |d| {
                                d.child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .font_weight(FontWeight::BOLD)
                                        .text_size(px(34.0))
                                        .text_color(theme.text_on_accent)
                                        .child(initials),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(10.0))
                                    .text_color(theme.accent_info)
                                    .child(hero_eyebrow),
                            )
                            .child(
                                div()
                                    .text_size(px(28.0))
                                    .line_height(px(34.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_bright)
                                    .child(artist.name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .children(artist.genres.iter().take(4).map(|g| {
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_secondary)
                                            .child(g.to_uppercase())
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child(format!(
                                                "{} popular tracks · {} releases",
                                                top_tracks.len(),
                                                profile.albums.len()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("artist-play-top")
                                            .px(px(14.0))
                                            .py(px(7.0))
                                            .rounded(px(7.0))
                                            .bg(theme.accent_primary)
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_on_accent)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let tracks = this
                                                    .active_artist_profile
                                                    .as_ref()
                                                    .map(|p| p.top_tracks.clone())
                                                    .unwrap_or_default();
                                                if !tracks.is_empty() {
                                                    this.bridge.send(UiCommand::PlayTracks {
                                                        tracks,
                                                        start_index: 0,
                                                        context_uri: None,
                                                        shuffle: false,
                                                    });
                                                } else {
                                                    this.bridge
                                                        .send(UiCommand::PlayUri(artist.uri.clone()));
                                                }
                                                cx.notify();
                                            }))
                                            .child("▶ Play Top"),
                                    )
                                    .child(
                                        div()
                                            .id("artist-shuffle-top")
                                            .px(px(14.0))
                                            .py(px(7.0))
                                            .rounded(px(7.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .hover(|s| s.border_color(theme.border_strong))
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_primary)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let tracks = this
                                                    .active_artist_profile
                                                    .as_ref()
                                                    .map(|p| p.top_tracks.clone())
                                                    .unwrap_or_default();
                                                if !tracks.is_empty() {
                                                    this.bridge.send(UiCommand::PlayTracks {
                                                        tracks,
                                                        start_index: 0,
                                                        context_uri: None,
                                                        shuffle: true,
                                                    });
                                                }
                                                cx.notify();
                                            }))
                                            .child("⇄ Shuffle"),
                                    )
                                    .child(
                                        div()
                                            .id("artist-radio-btn")
                                            .px(px(14.0))
                                            .py(px(7.0))
                                            .rounded(px(7.0))
                                            .border_1()
                                            .border_color(theme.accent_radio)
                                            .hover(|s| s.bg(theme.surface_selected))
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.accent_radio)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.status_banner = Some((
                                                    format!(
                                                        "Generating {} Radio via spclient...",
                                                        radio_artist.name
                                                    ),
                                                    false,
                                                ));
                                                this.bridge.send(UiCommand::PlayArtistRadio {
                                                    artist: radio_artist.clone(),
                                                });
                                                cx.notify();
                                            }))
                                            .child("◎ Artist Radio"),
                                    )
                                    .child(
                                        div()
                                            .id("artist-mute-btn")
                                            .px(px(14.0))
                                            .py(px(7.0))
                                            .rounded(px(7.0))
                                            .bg(if is_muted {
                                                theme.surface_selected
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .border_1()
                                            .border_color(if is_muted {
                                                theme.accent_liked
                                            } else {
                                                theme.border_default
                                            })
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(if is_muted {
                                                theme.accent_liked
                                            } else {
                                                theme.text_primary
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if is_muted {
                                                    if this.can_undo_feedback {
                                                        this.bridge
                                                            .send(UiCommand::UndoLastFeedback);
                                                    } else {
                                                        this.status_banner = Some((
                                                            format!(
                                                                "'{}' is muted (manage in Settings).",
                                                                mute_artist_name
                                                            ),
                                                            false,
                                                        ));
                                                    }
                                                } else {
                                                    this.bridge.send(UiCommand::MuteArtist {
                                                        artist_name: mute_artist_name.clone(),
                                                    });
                                                }
                                                cx.notify();
                                            }))
                                            .child(if is_muted {
                                                "⊘ Muted"
                                            } else {
                                                "⊘ Mute Artist"
                                            }),
                                    ),
                            ),
                    ),
            )
            // 3. Popular Top Tracks
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(10.5))
                                    .text_color(theme.text_secondary)
                                    .child("Popular tracks"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child("j / k navigate · Enter play"),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .rounded(px(10.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .when(self.artist_loading && top_tracks.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p(px(16.0))
                                        .text_size(px(12.5))
                                        .text_color(theme.text_muted)
                                        .child("Loading top tracks..."),
                                )
                            })
                            .when(!self.artist_loading && top_tracks.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p(px(16.0))
                                        .text_size(px(12.5))
                                        .text_color(theme.text_muted)
                                        .child("No top tracks available for this artist."),
                                )
                            })
                            .children(top_tracks.iter().enumerate().map(|(ix, track)| {
                                let is_selected = self.selected_row == Some(ix);
                                let is_playing_row = self
                                    .playback
                                    .current_track
                                    .as_ref()
                                    .is_some_and(|c| c.matches_playback(track));
                                let is_liked = self.liked_uris.contains(&track.uri);
                                let cover = track
                                    .cover_url
                                    .as_deref()
                                    .and_then(|u| self.cover_paths.get(u).cloned());
                                let bpm_tag = self
                                    .track_bpms
                                    .get(&track.uri)
                                    .map(|b| format!("{b} BPM"));
                                let track_key = self.track_keys.get(&track.uri).copied();
                                let key_slot_id =
                                    SharedString::from(format!("art-key-{ix}-{}", track.id));
                                let is_key_hovered =
                                    self.hovered_key_slot.as_ref() == Some(&key_slot_id);
                                let like_uri = track.uri.clone();

                                div()
                                    .id(SharedString::from(format!("artist-track-{ix}")))
                                    .h(px(42.0))
                                    .w_full()
                                    .px(px(12.0))
                                    .border_b_1()
                                    .border_color(theme.border_subtle)
                                    .bg(if is_selected {
                                        theme.surface_selected
                                    } else {
                                        theme.surface_panel
                                    })
                                    .hover(|s| s.bg(theme.surface_elevated))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected_row = Some(ix);
                                        if let Some(ref prof) = this.active_artist_profile {
                                            this.bridge.send(UiCommand::PlayTracks {
                                                tracks: prof.top_tracks.clone(),
                                                start_index: ix,
                                                context_uri: None,
                                                shuffle: false,
                                            });
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .w(px(24.0))
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(if is_playing_row {
                                                theme.accent_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child(if is_playing_row {
                                                "▶".to_string()
                                            } else {
                                                format!("{:>2}", ix + 1)
                                            }),
                                    )
                                    .child(cover_thumbnail(
                                        cover,
                                        28.0,
                                        4.0,
                                        theme.swatch_for_index(ix),
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(13.0))
                                            .font_weight(if is_playing_row {
                                                FontWeight::BOLD
                                            } else {
                                                FontWeight::SEMIBOLD
                                            })
                                            .text_color(if is_playing_row {
                                                theme.accent_primary
                                            } else {
                                                theme.text_bright
                                            })
                                            .child(track.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(210.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child(track.album.clone()),
                                    )
                                    .child(match bpm_tag {
                                        Some(tag) => div()
                                            .w(px(64.0))
                                            .h(px(20.0))
                                            .flex_shrink_0()
                                            .rounded(px(4.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .font_family(MONO_FONT)
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_secondary)
                                            .child(tag)
                                            .into_any_element(),
                                        None => div()
                                            .w(px(64.0))
                                            .h(px(20.0))
                                            .flex_shrink_0()
                                            .into_any_element(),
                                    })
                                    .child(camelot_key_badge(
                                        key_slot_id,
                                        track_key,
                                        playing_key,
                                        is_key_hovered,
                                        theme,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("artist-like-{ix}")))
                                            .w(px(28.0))
                                            .cursor_pointer()
                                            .text_center()
                                            .text_size(px(14.0))
                                            .text_color(if is_liked {
                                                theme.accent_liked
                                            } else {
                                                theme.text_subtle
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.toggle_like_uri(&like_uri, cx);
                                            }))
                                            .child(if is_liked { "♥" } else { "♡" }),
                                    )
                                    .child(
                                        div()
                                            .w(px(46.0))
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .text_right()
                                            .child(track.formatted_duration()),
                                    )
                            })),
                    ),
            )
            // 4. Discography
            .when(!profile.albums.is_empty(), |d| {
                d.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .font_weight(FontWeight::BOLD)
                                        .text_size(px(10.5))
                                        .text_color(theme.text_secondary)
                                        .child(format!("Discography ({})", filtered_albums.len())),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(album_chip(
                                            "alb-all",
                                            "All",
                                            ArtistAlbumFilter::All,
                                            cx,
                                        ))
                                        .child(album_chip(
                                            "alb-albums",
                                            "Albums",
                                            ArtistAlbumFilter::Albums,
                                            cx,
                                        ))
                                        .child(album_chip(
                                            "alb-singles",
                                            "Singles",
                                            ArtistAlbumFilter::Singles,
                                            cx,
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .gap(px(12.0))
                                .children(filtered_albums.into_iter().enumerate().map(
                                    |(idx, al)| {
                                        let cover = al
                                            .cover_url
                                            .as_deref()
                                            .and_then(|u| self.cover_paths.get(u).cloned());
                                        let has_cover = cover.is_some();
                                        let swatch = theme.swatch_for_index(idx + 2);
                                        let album_for_open = al.clone();
                                        let artist_for_album = profile.artist.name.clone();

                                        div()
                                            .id(SharedString::from(format!(
                                                "artist-album-{}-{}",
                                                idx, al.id
                                            )))
                                            .w(px(156.0))
                                            .p(px(10.0))
                                            .rounded(px(10.0))
                                            .bg(theme.surface_panel)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(|s| {
                                                s.bg(theme.surface_elevated)
                                                    .border_color(theme.accent_secondary)
                                            })
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_album(
                                                    album_for_open.clone(),
                                                    artist_for_album.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .w(px(136.0))
                                                    .h(px(136.0))
                                                    .rounded(px(6.0))
                                                    .overflow_hidden()
                                                    .bg(swatch)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when_some(cover, |d, path| {
                                                        d.child(
                                                            img(path)
                                                                .w(px(136.0))
                                                                .h(px(136.0))
                                                                .object_fit(ObjectFit::Cover),
                                                        )
                                                    })
                                                    .when(!has_cover, |d| {
                                                        d.child(
                                                            div()
                                                                .font_family(MONO_FONT)
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_size(px(18.0))
                                                                .text_color(theme.text_on_accent)
                                                                .child(al.release_year.clone()),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_bright)
                                                    .child(al.name),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .font_family(MONO_FONT)
                                                            .text_size(px(10.0))
                                                            .text_color(theme.text_muted)
                                                            .child(al.release_year),
                                                    )
                                                    .child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.5))
                                                            .rounded(px(4.0))
                                                            .bg(theme.surface_elevated)
                                                            .font_family(MONO_FONT)
                                                            .text_size(px(9.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(theme.text_secondary)
                                                            .child(al.album_type),
                                                    ),
                                            )
                                    },
                                )),
                        ),
                )
            })
            // 5. Fans Also Like (Related Artists)
            .when(!profile.related_artists.is_empty(), |d| {
                d.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(10.5))
                                .text_color(theme.text_secondary)
                                .child("FANS ALSO LIKE · RELATED ARTISTS"),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .gap(px(10.0))
                                .children(profile.related_artists.into_iter().enumerate().map(
                                    |(idx, rel)| {
                                        let cover = rel
                                            .image_url
                                            .as_deref()
                                            .and_then(|u| self.cover_paths.get(u).cloned());
                                        let has_cover = cover.is_some();
                                        let initials = rel.initials();
                                        let swatch = theme.swatch_for_index(idx + 4);
                                        let click_rel = rel.clone();

                                        div()
                                            .id(SharedString::from(format!(
                                                "related-artist-{}-{}",
                                                idx, rel.id
                                            )))
                                            .w(px(150.0))
                                            .p(px(12.0))
                                            .rounded(px(10.0))
                                            .bg(theme.surface_panel)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(|s| {
                                                s.bg(theme.surface_elevated)
                                                    .border_color(theme.accent_command)
                                            })
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(px(8.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_artist(click_rel.clone(), cx);
                                            }))
                                            .child(
                                                div()
                                                    .w(px(64.0))
                                                    .h(px(64.0))
                                                    .rounded_full()
                                                    .overflow_hidden()
                                                    .bg(swatch)
                                                    .border_2()
                                                    .border_color(theme.border_default)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when_some(cover, |d, path| {
                                                        d.child(
                                                            img(path)
                                                                .w(px(64.0))
                                                                .h(px(64.0))
                                                                .object_fit(ObjectFit::Cover),
                                                        )
                                                    })
                                                    .when(!has_cover, |d| {
                                                        d.child(
                                                            div()
                                                                .font_family(MONO_FONT)
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_size(px(18.0))
                                                                .text_color(theme.text_on_accent)
                                                                .child(initials),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .text_center()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_bright)
                                                    .child(rel.name),
                                            )
                                    },
                                )),
                        ),
                )
            })
    }
}
