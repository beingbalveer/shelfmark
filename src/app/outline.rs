use std::time::Duration;

use gpui_kit::component::{ActiveTheme, Icon, IconName, StyledExt};

use super::*;

/// Delay before a heading rescan runs after an edit. Typing shouldn't rescan
/// the document on every keystroke, and the panel can show slightly stale
/// entries for a beat.
const OUTLINE_DEBOUNCE: Duration = Duration::from_millis(150);

/// Width of the overlay outline panel.
pub(super) const OUTLINE_WIDTH: f32 = 260.0;

impl Shelfmark {
    pub(super) fn open_outline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_doc().is_none() {
            return;
        }
        self.outline_visible = true;
        self.refresh_outline(cx);
        self.outline_selected = 0;
        self.outline_scroll.scroll_to_item(0);
        self.outline_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_outline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.outline_visible = false;
        self.focus_document(window, cx);
        cx.notify();
    }

    pub(super) fn toggle_outline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.outline_visible {
            self.close_outline(window, cx);
        } else {
            self.open_outline(window, cx);
        }
    }

    /// Recomputes the heading list from the active document.
    pub(super) fn refresh_outline(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.active_doc() else {
            self.outline_headings.clear();
            self.outline_selected = 0;
            return;
        };
        let source: SharedString = match doc.mode {
            ViewMode::Preview => super::content::preview_markdown(&doc.content),
            ViewMode::Edit => doc.content.clone().into(),
        };
        self.outline_headings = crate::markdown::headings(source.as_ref());
        self.outline_selected = self
            .outline_selected
            .min(self.outline_headings.len().saturating_sub(1));
        cx.notify();
    }

    /// Debounced rescan for edits while the panel is open.
    pub(super) fn schedule_outline_refresh(&mut self, cx: &mut Context<Self>) {
        if !self.outline_visible {
            return;
        }
        self.outline_task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(OUTLINE_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| this.refresh_outline(cx));
        });
    }

    /// Rebuilds both document-derived panels after the active document or its
    /// mode changes.
    pub(super) fn refresh_document_panels(&mut self, cx: &mut Context<Self>) {
        if self.find_visible {
            self.find_query_applied.clear();
            self.find_index = 0;
            self.refresh_find(cx);
        }
        if self.outline_visible {
            self.refresh_outline(cx);
            self.outline_scroll.scroll_to_item(self.outline_selected);
        }
    }

    pub(super) fn outline_next(&mut self, cx: &mut Context<Self>) {
        if !self.outline_visible || self.outline_headings.is_empty() {
            return;
        }
        self.outline_selected = (self.outline_selected + 1).min(self.outline_headings.len() - 1);
        self.outline_scroll.scroll_to_item(self.outline_selected);
        cx.notify();
    }

    pub(super) fn outline_previous(&mut self, cx: &mut Context<Self>) {
        if !self.outline_visible || self.outline_headings.is_empty() {
            return;
        }
        self.outline_selected = self.outline_selected.saturating_sub(1);
        self.outline_scroll.scroll_to_item(self.outline_selected);
        cx.notify();
    }

    pub(super) fn outline_activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.outline_visible {
            self.outline_jump(self.outline_selected, window, cx);
        }
    }

    /// Jumps the active view to the heading at `index`.
    pub(super) fn outline_jump(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(heading) = self.outline_headings.get(index).cloned() else {
            return;
        };
        let Some(doc) = self.active_doc() else {
            return;
        };

        match doc.mode {
            ViewMode::Preview => {
                let Some(state) = doc.preview_state.clone() else {
                    return;
                };
                // Preview text is the citation-rewritten Markdown, so its
                // offsets differ from the document source. Rebuild the
                // headings from the preview source at jump time instead of
                // reusing the editor/source offsets.
                let source = super::content::preview_markdown(&doc.content);
                let headings = crate::markdown::headings(source.as_ref());
                let Some(heading) = headings.get(index) else {
                    return;
                };
                let rendered = state.read(cx).rendered_text();
                let range = rendered.range_for_source(heading.text_range()).or_else(|| {
                    // Empty headings (or text with no recorded source
                    // positions) fall back to the rendered title.
                    if heading.title.is_empty() {
                        None
                    } else {
                        rendered
                            .as_str()
                            .find(&heading.title)
                            .map(|start| start..start + heading.title.len())
                    }
                });
                if let Some(range) = range {
                    state.update(cx, |state, cx| {
                        let _ = state.reveal_range(range, cx);
                    });
                }
            }
            ViewMode::Edit => {
                let Some(editor) = doc.editor.clone() else {
                    return;
                };
                editor.update(cx, |state, cx| {
                    state.set_selected_range(heading.text_range(), cx);
                });
                editor.read(cx).focus_handle(cx).focus(window, cx);
            }
        }
    }

    pub(super) fn render_outline_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.outline_visible {
            return div().into_any_element();
        }
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);

        let rows = self
            .outline_headings
            .iter()
            .enumerate()
            .map(|(index, heading)| {
                let selected = index == self.outline_selected;
                let indent = 12.0 + (heading.level.saturating_sub(1) as f32) * 14.0;
                div()
                    .id(("outline-row", index))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(26.))
                    .pl(px(indent))
                    .pr(px(10.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .bg(if selected {
                        theme.list_active
                    } else {
                        hsla(0., 0., 0., 0.)
                    })
                    .hover(|style| style.bg(theme.list_hover))
                    .text_size(px(12.5))
                    .text_color(theme.foreground)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(heading.title.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.5))
                            .text_color(extra.on_surface_variant)
                            .child(heading.line.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.outline_selected = index;
                        this.outline_jump(index, window, cx);
                    }))
            })
            .collect::<Vec<_>>();

        div()
            .id("outline-panel")
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(OUTLINE_WIDTH))
            .key_context("Outline")
            .track_focus(&self.outline_focus)
            .flex()
            .flex_col()
            .bg(theme.popover)
            .border_l_1()
            .border_color(theme.border)
            .shadow_lg()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.outline_focus.focus(window, cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(extra.outline_variant.opacity(0.7))
                    .child(
                        Icon::new(IconName::PanelRight)
                            .with_size(px(14.))
                            .text_color(extra.on_surface_variant),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child("Outline"),
                    )
                    .child(
                        icon_button(
                            cx,
                            "outline-close",
                            IconName::Close,
                            "Close outline (esc)",
                            13.,
                            22.,
                            (extra.on_surface_variant, theme.foreground),
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_outline(window, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .id("outline-list")
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .flex_1()
                    .min_h_0()
                    .p(px(6.))
                    .overflow_y_scroll()
                    .track_scroll(&self.outline_scroll)
                    .children(rows)
                    .when(self.outline_headings.is_empty(), |this| {
                        this.child(
                            div()
                                .p(px(16.))
                                .text_size(px(12.))
                                .text_color(extra.on_surface_variant)
                                .child("No headings"),
                        )
                    }),
            )
            .into_any_element()
    }
}
