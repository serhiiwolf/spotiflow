use crate::models::{ConnectionState, UiCommand};
use crate::ui::app::{OverlayKind, SpotiflowApp};
use crate::ui::components::{kbd_badge, MONO_FONT};
use gpui::{div, prelude::*, px, svg, AnyElement, Context, FontWeight, SharedString};

impl SpotiflowApp {
    /// Figma `Overlay — Spotify Connect Devices (d)` (`16:1353`, 310px width anchored top-right)
    pub(super) fn render_devices_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let (local_status, local_color, local_connected) = match &self.player_connection {
            ConnectionState::Connected { .. } => (
                "Built-in engine · 320 kbps · Active",
                theme.accent_connected,
                true,
            ),
            ConnectionState::Connecting => (
                "Built-in engine · Connecting...",
                theme.accent_secondary,
                false,
            ),
            ConnectionState::Disconnected => (
                "Built-in engine · Click to connect",
                theme.text_muted,
                false,
            ),
            ConnectionState::Error(_) => (
                "Built-in engine · Reconnect",
                theme.accent_liked,
                false,
            ),
        };
        let local_name = SharedString::from(self.device_name.clone());

        let device_rows: Vec<AnyElement> = if self.is_loading_devices && self.devices.is_empty() {
            vec![div()
                .w_full()
                .px(px(10.0))
                .py(px(12.0))
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child("Scanning Spotify Connect devices...")
                .into_any_element()]
        } else if self.devices.is_empty() {
            vec![div()
                .w_full()
                .px(px(10.0))
                .py(px(10.0))
                .text_size(px(12.0))
                .line_height(px(17.0))
                .text_color(theme.text_muted)
                .child("No external Connect devices found. Open Spotify on another device or use Spotiflow above.")
                .into_any_element()]
        } else {
            self.devices
                .iter()
                .enumerate()
                .map(|(ix, dev)| {
                    let dev_id = dev.id.clone();
                    let dev_name = dev.name.clone();
                    let dev_name_label = SharedString::from(dev.name.clone());
                    let type_badge = match dev.device_type.to_lowercase().as_str() {
                        "computer" => "PC",
                        "smartphone" => "PHONE",
                        "speaker" => "SPK",
                        "tv" => "TV",
                        "tablet" => "TAB",
                        "automobile" => "CAR",
                        _ => "DEV",
                    };
                    let vol_txt = dev
                        .volume_percent
                        .map(|v| format!("{v}%"))
                        .unwrap_or_default();
                    let active = dev.is_active;
                    let cursor = self.overlay_cursor == ix + 1;

                    let base = div()
                        .id(("connect-device-row", ix))
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(9.0))
                        .cursor_pointer();

                    let styled = if cursor {
                        base.bg(theme.surface_selected)
                            .border_1()
                            .border_color(theme.accent_primary)
                    } else if active {
                        base.bg(theme.surface_selected)
                            .border_1()
                            .border_color(theme.accent_connected)
                    } else {
                        base.hover(|s| s.bg(theme.surface_elevated))
                    };

                    styled
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.overlay = OverlayKind::None;
                            this.status_banner = Some((
                                format!("Transferring playback to '{}'...", dev_name),
                                false,
                            ));
                            this.bridge.send(UiCommand::TransferPlayback {
                                device_id: dev_id.clone(),
                                device_name: dev_name.clone(),
                            });
                            cx.notify();
                        }))
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded_full()
                                .bg(if active {
                                    theme.accent_connected
                                } else {
                                    theme.border_strong
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .line_height(px(17.0))
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active {
                                            theme.text_bright
                                        } else {
                                            theme.text_primary
                                        })
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .child(dev_name_label),
                                )
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .text_size(px(10.0))
                                        .text_color(if active {
                                            theme.accent_connected
                                        } else {
                                            theme.text_muted
                                        })
                                        .child(if active {
                                            format!("{type_badge} · Active")
                                        } else {
                                            type_badge.to_string()
                                        }),
                                ),
                        )
                        .children((!vol_txt.is_empty()).then(|| {
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(11.0))
                                .text_color(theme.text_subtle)
                                .child(SharedString::from(vol_txt))
                        }))
                        .into_any_element()
                })
                .collect()
        };

        div()
            .id("overlay-backdrop-devices")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.overlay = OverlayKind::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("devices-picker-card")
                    .absolute()
                    .top(px(52.0))
                    .right(px(64.0))
                    .w(px(316.0))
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
                    // Header row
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
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        svg()
                                            .path("icons/speaker.svg")
                                            .size(px(13.0))
                                            .text_color(theme.accent_connected),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_connected)
                                            .child("SPOTIFY CONNECT"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("devices-refresh-btn")
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(theme.surface_selected)
                                                    .text_color(theme.text_bright)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.is_loading_devices = true;
                                                this.bridge.send(UiCommand::LoadDevices);
                                                cx.notify();
                                            }))
                                            .child(if self.is_loading_devices {
                                                "..."
                                            } else {
                                                "↻"
                                            }),
                                    )
                                    .child(kbd_badge("d", &theme)),
                            ),
                    )
                    // Built-in Spotiflow audio engine card
                    .child(
                        div()
                            .id("devices-local-engine")
                            .w_full()
                            .px(px(10.0))
                            .py(px(9.0))
                            .rounded(px(6.0))
                            .bg(if self.overlay_cursor == 0 {
                                theme.surface_selected
                            } else {
                                theme.surface_elevated
                            })
                            .border_1()
                            .border_color(if self.overlay_cursor == 0 {
                                theme.accent_primary
                            } else if local_connected {
                                theme.accent_connected
                            } else {
                                theme.border_default
                            })
                            .flex()
                            .items_center()
                            .gap(px(9.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.surface_selected))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if !local_connected {
                                    this.bridge.send(UiCommand::ConnectPlayer);
                                }
                                this.overlay = OverlayKind::None;
                                cx.notify();
                            }))
                            .child(div().size(px(8.0)).rounded_full().bg(local_color))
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
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_bright)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(local_name),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(10.0))
                                            .text_color(local_color)
                                            .child(local_status),
                                    ),
                            ),
                    )
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .w_full()
                            .px(px(6.0))
                            .font_family(MONO_FONT)
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_muted)
                            .child("AVAILABLE DEVICES"),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .children(device_rows),
                    )
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .w_full()
                            .px(px(6.0))
                            .pt(px(2.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child("Click device to transfer playback"),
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
}
