use gpui_kit::base::text::RangeHighlight;
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Icon, IconName};

use super::*;

/// Width of the floating find bar. Kept narrow enough that it never covers the
/// whole article at the 900 px minimum window width.
const FIND_BAR_WIDTH: f32 = 380.0;

impl Shelfmark {
    /// Opens (or re-focuses) the find bar and selects the retained query.
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_doc().is_none() {
            return;
        }
        self.find_visible = true;
        // A fresh invocation starts from the first match, even when the query
        // was retained from the previous session.
        self.find_query_applied.clear();
        self.find_index = 0;
        self.refresh_find(cx);
        self.find_input.read(cx).focus_handle(cx).focus(window, cx);
        self.find_input.update(cx, |state, cx| {
            state.select_all(window, cx);
        });
        cx.notify();
    }

    /// Hides the find bar, clears highlights, and returns focus to the
    /// document.
    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_visible = false;
        self.find_matches.clear();
        self.find_index = 0;
        self.find_query_applied.clear();

        // A tab may have been searched in Edit mode and never closed, so clear
        // every backend rather than only the active tab.
        for doc in &self.docs {
            if let Some(state) = &doc.preview_state {
                state.update(cx, |state, cx| state.clear_range_highlights(cx));
            }
            if let Some(editor) = &doc.editor {
                editor.update(cx, |state, cx| state.close_search(cx));
            }
        }

        self.focus_document(window, cx);
        cx.notify();
    }

    /// Recomputes matches for the active document from its current search
    /// backend. Safe to call while find is closed.
    pub(super) fn refresh_find(&mut self, cx: &mut Context<Self>) {
        if !self.find_visible {
            return;
        }
        let query = self.find_input.read(cx).value().to_string();
        let Some(doc) = self.active_doc() else {
            self.find_matches.clear();
            self.find_index = 0;
            return;
        };
        if doc.missing {
            self.find_matches.clear();
            self.find_index = 0;
            return;
        }

        match doc.mode {
            ViewMode::Preview => {
                let Some(state) = doc.preview_state.clone() else {
                    self.find_matches.clear();
                    self.find_index = 0;
                    return;
                };
                let text = state.read(cx).rendered_text();
                let matches = crate::find::find_matches(text.as_str(), &query);
                let query_changed = query != self.find_query_applied;
                // Setting highlights notifies the view, which calls back here
                // through the preview observer; identical matches mean there
                // is nothing to redo.
                if !query_changed && matches == self.find_matches {
                    return;
                }
                self.find_query_applied = query;
                self.find_index = if query_changed {
                    0
                } else {
                    self.find_index.min(matches.len().saturating_sub(1))
                };
                self.find_matches = matches;
                self.apply_preview_find_highlights(&state, cx);
                if let Some(range) = self.find_matches.get(self.find_index).cloned() {
                    state.update(cx, |state, cx| {
                        let _ = state.reveal_range(range, cx);
                    });
                }
            }
            ViewMode::Edit => {
                let Some(editor) = doc.editor.clone() else {
                    return;
                };
                self.find_matches.clear();
                self.find_query_applied = query.clone();
                editor.update(cx, |state, cx| {
                    state.set_search_query(query.clone(), true, cx);
                });
                let session = editor.read(cx).search_session();
                let len = session.matcher.len();
                self.find_index = session
                    .matcher
                    .current()
                    .unwrap_or(0)
                    .min(len.saturating_sub(1));
            }
        }
    }

    /// Wraps to the next (`forward`) or previous match.
    pub(super) fn step_find(&mut self, forward: bool, cx: &mut Context<Self>) {
        if !self.find_visible {
            return;
        }
        let Some(doc) = self.active_doc() else {
            return;
        };

        match doc.mode {
            ViewMode::Preview => {
                let query = self.find_input.read(cx).value().to_string();
                if query != self.find_query_applied {
                    self.refresh_find(cx);
                }
                let Some(index) =
                    crate::find::step_index(self.find_matches.len(), self.find_index, forward)
                else {
                    return;
                };
                self.find_index = index;
                let Some(state) = self.active_doc().and_then(|doc| doc.preview_state.clone())
                else {
                    return;
                };
                self.apply_preview_find_highlights(&state, cx);
                if let Some(range) = self.find_matches.get(index).cloned() {
                    state.update(cx, |state, cx| {
                        let _ = state.reveal_range(range, cx);
                    });
                }
                cx.notify();
            }
            ViewMode::Edit => {
                let Some(editor) = doc.editor.clone() else {
                    return;
                };
                editor.update(cx, |state, cx| {
                    if forward {
                        state.next_search_match(cx);
                    } else {
                        state.previous_search_match(cx);
                    }
                });
                let session = editor.read(cx).search_session();
                let len = session.matcher.len();
                self.find_index = session
                    .matcher
                    .current()
                    .unwrap_or(0)
                    .min(len.saturating_sub(1));
                cx.notify();
            }
        }
    }

    fn apply_preview_find_highlights(&self, state: &Entity<TextViewState>, cx: &mut Context<Self>) {
        let extra = crate::theme::extra(self.dark_mode);
        let all = cx.theme().colors.selection;
        let current = extra.warning_container;
        let highlights: Vec<RangeHighlight> = self
            .find_matches
            .iter()
            .enumerate()
            .map(|(index, range)| {
                RangeHighlight::new(
                    range.clone(),
                    if index == self.find_index {
                        current
                    } else {
                        all
                    },
                )
            })
            .collect();
        state.update(cx, |state, cx| {
            if highlights.is_empty() {
                state.clear_range_highlights(cx);
            } else {
                let _ = state.set_range_highlights(highlights, cx);
            }
        });
    }

    fn find_progress(&self, cx: &App) -> (usize, usize) {
        let Some(doc) = self.active_doc() else {
            return (0, 0);
        };
        match doc.mode {
            ViewMode::Preview => (self.find_index, self.find_matches.len()),
            ViewMode::Edit => doc
                .editor
                .as_ref()
                .map(|editor| {
                    let session = editor.read(cx).search_session();
                    let len = session.matcher.len();
                    (session.matcher.current().unwrap_or(0), len)
                })
                .unwrap_or((0, 0)),
        }
    }

    /// Moves focus back to the active document: the editor in Edit mode and
    /// the window's root focus handle in Preview.
    pub(super) fn focus_document(&self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self
            .active_doc()
            .filter(|doc| doc.mode == ViewMode::Edit)
            .and_then(|doc| doc.editor.clone());
        if let Some(editor) = editor {
            editor.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            self.focus_handle.focus(window, cx);
        }
    }

    pub(super) fn render_find_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.find_visible {
            return div().into_any_element();
        }
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);
        let (current, total) = self.find_progress(cx);
        let query = self.find_input.read(cx).value();
        let label = if query.is_empty() {
            String::new()
        } else if total == 0 {
            "No matches".to_string()
        } else {
            format!("{} of {}", current + 1, total)
        };

        div()
            .id("find-bar")
            .absolute()
            .top(px(10.))
            .right(px(if self.outline_visible {
                super::outline::OUTLINE_WIDTH + 16.
            } else {
                16.
            }))
            .w(px(FIND_BAR_WIDTH))
            .flex()
            .items_center()
            .gap(px(6.))
            .p(px(6.))
            .rounded(px(8.))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.find_input)
                        .appearance(false)
                        .bordered(false)
                        .text_size(px(13.))
                        .prefix(
                            Icon::new(IconName::Search)
                                .with_size(px(14.))
                                .text_color(extra.on_surface_variant),
                        ),
                ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .min_w(px(58.))
                    .text_size(px(11.))
                    .text_color(extra.on_surface_variant)
                    .child(label),
            )
            .child(
                icon_button(
                    cx,
                    "find-previous",
                    IconName::ChevronUp,
                    "Previous match (⇧⌘G)",
                    13.,
                    22.,
                    (extra.on_surface_variant, theme.foreground),
                )
                .on_click(cx.listener(|this, _, _, cx| this.step_find(false, cx))),
            )
            .child(
                icon_button(
                    cx,
                    "find-next",
                    IconName::ChevronDown,
                    "Next match (⌘G)",
                    13.,
                    22.,
                    (extra.on_surface_variant, theme.foreground),
                )
                .on_click(cx.listener(|this, _, _, cx| this.step_find(true, cx))),
            )
            .child(
                icon_button(
                    cx,
                    "find-close",
                    IconName::Close,
                    "Close find (esc)",
                    13.,
                    22.,
                    (extra.on_surface_variant, theme.foreground),
                )
                .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            )
            .into_any_element()
    }
}
