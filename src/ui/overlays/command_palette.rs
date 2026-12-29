use super::filtered_command_hints;
use crate::ui::app::{format_with_cursor, SpotiflowApp};
use crate::ui::components::{kbd_badge, MONO_FONT};
use gpui::{div, prelude::*, px, rgba, Context, FontWeight, SharedString};

impl SpotiflowApp {
    /// Figma `Overlay — Command Palette (:)` (`14:1081`, 560px width)
    pub(super) fn render_command_palette_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let display_cmd = format_with_cursor(&self.command_input, self.command_cursor);

        let filtered_hints = filtered_command_hints(&self.command_input);
        let active_ix = if filtered_hints.is_empty() {
            0
        } else {
            self.overlay_cursor.min(filtered_hints.len() - 1)
        };

        let hint_rows = filtered_hints.into_iter().enumerate().map(|(ix, (syntax, desc, fill))| {
            let is_selected = ix == active_ix;
            let fill_str = fill.to_string();
            div()
                .id(("cmd-hint", ix))
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(6.0))
                .bg(if is_selected {
                    theme.surface_selected
                } else {
                    theme.surface_panel
                })
                .border_1()
                .border_color(if is_selected {
                    theme.accent_primary
                } else {
                    theme.surface_panel
                })
                .hover(|s| s.bg(theme.surface_selected))
                .flex()
                .items_center()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.command_input = fill_str.clone();
                    this.command_cursor = this.command_input.len();
                    this.command_history_index = None;
                    this.overlay_cursor = 0;
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(176.0))
                        .font_family(MONO_FONT)
                        .text_size(px(12.0))
                        .text_color(if is_selected {
                            theme.accent_primary
                        } else {
                            theme.text_primary
                        })
                        .child(syntax),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.0))
                        .text_color(if is_selected {
                            theme.text_bright
                        } else {
                            theme.text_muted
                        })
                        .child(desc),
                )
        });

        div()
            .id("overlay-backdrop-cmd")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x00000078))
            .flex()
            .items_start()
            .justify_center()
            .pt(px(110.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_overlays(cx);
            }))
            .child(
                div()
                    .id("cmd-palette-card")
                    .w(px(560.0))
                    .px(px(14.0))
                    .pt(px(14.0))
                    .pb(px(12.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_2()
                    .border_color(theme.accent_command)
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .w_full()
                            .pl(px(12.0))
                            .pr(px(10.0))
                            .py(px(10.0))
                            .rounded(px(6.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.border_default)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(13.0))
                                    .text_color(theme.accent_command)
                                    .child(":"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(13.0))
                                    .text_color(theme.text_bright)
                                    .child(SharedString::from(display_cmd)),
                            )
                            .child(kbd_badge("Enter", &theme)),
                    )
                    .children(hint_rows)
                    .child(
                        div()
                            .w_full()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(4.0))
                            .bg(theme.surface_chrome)
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child("↑/↓ Select  ·  Tab Autocomplete  ·  Enter Run  ·  Esc Close"),
                    ),
            )
    }
}
