use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::*;
use crate::switcher::{self, SwitcherItem, disambiguated_name};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, StyledExt};
use gpui_kit::prelude::FluentBuilder;

impl Shelfmark {
    pub(super) fn open_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher_visible = true;
        self.switcher_selected = 0;
        self.switcher_scroll.scroll_to_item(0);
        self.query.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        self.query.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher_visible = false;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(super) fn switcher_items(&self, cx: &App) -> Vec<SwitcherItem> {
        let query = self.query.read(cx).value().to_string();
        let mut seen = HashSet::new();
        let mut items = Vec::new();

        let mut stem_counts: HashMap<&str, usize> = HashMap::new();
        for file in &self.store.library.files {
            if let Some(stem) = file.path.file_stem().and_then(|value| value.to_str()) {
                *stem_counts.entry(stem).or_default() += 1;
            }
        }
        let folder_names: HashMap<u64, &str> = self
            .store
            .library
            .folders
            .iter()
            .map(|folder| (folder.id, folder.name.as_str()))
            .collect();
        let files_by_path: HashMap<&Path, &crate::store::LibraryFile> = self
            .store
            .library
            .files
            .iter()
            .map(|file| (file.path.as_path(), file))
            .collect();

        let make_item = |path: &Path, title: &str, is_open: bool| {
            let duplicate = path
                .file_stem()
                .and_then(|value| value.to_str())
                .and_then(|stem| stem_counts.get(stem))
                .is_some_and(|count| *count > 1);
            let mut badges: Vec<String> = Vec::new();
            if let Some(file) = files_by_path.get(path) {
                badges.extend(
                    file.folders
                        .iter()
                        .filter_map(|id| folder_names.get(id))
                        .map(|name| name.to_string()),
                );
            }
            SwitcherItem {
                path: path.to_path_buf(),
                title: disambiguated_name(path, title, duplicate),
                detail: path.display().to_string(),
                badges,
                is_open,
            }
        };

        for doc in &self.docs {
            if doc.untitled {
                continue;
            }
            seen.insert(doc.path.clone());
            items.push(make_item(&doc.path, &doc.title, true));
        }

        for file in &self.store.library.files {
            if seen.contains(&file.path) {
                continue;
            }
            items.push(make_item(&file.path, &file.name, false));
        }

        switcher::rank_items(&query, items)
    }

    pub(super) fn open_switcher_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.switcher_items(cx);
        let Some(item) = items.get(self.switcher_selected) else {
            return;
        };
        let path = item.path.clone();
        self.switcher_visible = false;
        self.open_path(path, window, cx);
        self.focus_handle.focus(window, cx);
    }

    pub(super) fn render_switcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);
        let items = self.switcher_items(cx);
        let mut rows = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let path = item.path.clone();
            let selected = index == self.switcher_selected;
            let tint = file_tint(&item.path, &extra);
            rows.push(
                div()
                    .id(("switcher-item", index))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .role(Role::ListItem)
                    .aria_label(item.title.clone())
                    .aria_selected(selected)
                    .bg(if selected {
                        theme.list_active
                    } else {
                        hsla(0., 0., 0., 0.)
                    })
                    .hover(|style| style.bg(theme.list_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.switcher_visible = false;
                        this.open_path(path.clone(), window, cx);
                        this.focus_handle.focus(window, cx);
                    }))
                    .child(
                        Icon::new(IconName::FileText)
                            .with_size(px(15.))
                            .text_color(tint),
                    )
                    .child(
                        div()
                            .text_size(crate::theme::chrome_text(12.5))
                            .text_color(theme.foreground)
                            .truncate()
                            .child(item.title.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(crate::theme::chrome_text(11.5))
                            .text_color(extra.on_surface_variant)
                            .truncate()
                            .child(item.detail.clone()),
                    )
                    .when(!item.badges.is_empty(), |this| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .flex_shrink_0()
                                .children(item.badges.iter().take(2).map(|badge| {
                                    div()
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded(px(3.))
                                        .bg(extra.tag_bg)
                                        .text_size(crate::theme::chrome_text(10.5))
                                        .text_color(extra.tag_fg)
                                        .child(badge.clone())
                                })),
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(extra.outline_variant)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(crate::theme::chrome_text(10.5))
                            .text_color(extra.on_surface_variant)
                            .child(if selected {
                                "↵".to_string()
                            } else if item.is_open {
                                "OPEN".to_string()
                            } else {
                                String::new()
                            }),
                    ),
            );
        }

        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(80.))
            .bg(theme.overlay)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.switcher_visible = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .key_context("QuickSwitcher")
                    .w(px(620.))
                    .max_h(px(460.))
                    .flex()
                    .flex_col()
                    .rounded(px(6.))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .p(px(10.))
                            .border_b_1()
                            .border_color(extra.outline_variant.opacity(0.7))
                            .child(
                                Input::new(&self.query)
                                    .appearance(false)
                                    .bordered(false)
                                    .text_size(px(14.))
                                    .prefix(
                                        Icon::new(IconName::Search)
                                            .with_size(px(15.))
                                            .text_color(extra.on_surface_variant),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("switcher-results")
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .max_h(px(340.))
                            .overflow_y_scroll()
                            .track_scroll(&self.switcher_scroll)
                            .p(px(6.))
                            .children(rows)
                            .when(items.is_empty(), |this| {
                                this.child(
                                    div()
                                        .p(px(16.))
                                        .text_size(px(12.))
                                        .text_color(theme.muted_foreground)
                                        .child("No matches"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(6.))
                            .border_t_1()
                            .border_color(extra.outline_variant.opacity(0.7))
                            .bg(extra.surface_low)
                            .text_size(crate::theme::chrome_text(10.5))
                            .text_color(extra.on_surface_variant)
                            .child("↑ / ↓ or ⌃N / ⌃P move  ·  ↵ open  ·  esc close"),
                    ),
            )
    }

    pub(super) fn render_rename_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.cancel_rename(window, cx)),
            )
            .child(
                div()
                    .w(px(420.))
                    .p(px(20.))
                    .rounded(px(6.))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child("Rename Folder"),
                    )
                    .child(Input::new(&self.rename_input))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(Button::new("rename-cancel").label("Cancel").on_click(
                                cx.listener(|this, _, window, cx| this.cancel_rename(window, cx)),
                            ))
                            .child(
                                Button::new("rename-commit")
                                    .primary()
                                    .label("Rename")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.commit_rename(window, cx)
                                    })),
                            ),
                    ),
            )
    }

    pub(super) fn render_delete_folder_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.pending_delete_folder = None;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(440.))
                    .p(px(20.))
                    .rounded(px(6.))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child("Delete folder?"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.muted_foreground)
                            .child("Only the virtual folder is removed. Markdown files stay on disk and return to the inbox if they have no other folder."),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("delete-cancel")
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pending_delete_folder = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("delete-confirm")
                                    .danger()
                                    .label("Delete")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(id) = this.pending_delete_folder.take() {
                                            this.delete_folder(id, cx);
                                        }
                                    })),
                            ),
                    ),
            )
    }

    pub(super) fn render_start_fresh_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.pending_start_fresh = false;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(460.))
                    .p(px(20.))
                    .rounded(px(6.))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child("Start a new library?"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.muted_foreground)
                            .child("Shelfmark could not read the library file. Starting fresh writes an empty library; the unreadable file is kept beside it so its contents can still be recovered by hand. Markdown files are not touched."),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("start-fresh-cancel")
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pending_start_fresh = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("start-fresh-confirm")
                                    .danger()
                                    .label("Start Fresh")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirm_start_fresh(cx);
                                    })),
                            ),
                    ),
            )
    }

    pub(super) fn render_about_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.show_about = false;
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(440.))
                    .p(px(24.))
                    .rounded(px(8.))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(14.))
                            .child(crate::logo::logo_img(56.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(22.))
                                            .font_semibold()
                                            .text_color(theme.foreground)
                                            .child("Shelfmark"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(extra.on_surface_variant)
                                            .child(format!("Version {}", env!("CARGO_PKG_VERSION"))),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(extra.on_surface_variant)
                            .child("A native macOS Markdown reader with a reference-only virtual library."),
                    )
                    .child(div().h(px(1.)).w_full().bg(extra.outline_variant))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .text_size(px(12.))
                            .text_color(extra.on_surface_variant)
                            .child("Copyright © 2026 Balveer Dhanoriya")
                            .child("MIT License"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(18.))
                            .child(
                                div()
                                    .id("about-repository")
                                    .cursor_pointer()
                                    .text_size(px(12.))
                                    .text_color(theme.link)
                                    .hover(|style| style.text_color(theme.link_hover))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.open_url(REPOSITORY_URL)
                                    }))
                                    .child("Repository"),
                            )
                            .child(
                                div()
                                    .id("about-issues")
                                    .cursor_pointer()
                                    .text_size(px(12.))
                                    .text_color(theme.link)
                                    .hover(|style| style.text_color(theme.link_hover))
                                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(ISSUES_URL)))
                                    .child("Report an Issue"),
                            ),
                    )
                    .child(
                        div().flex().justify_end().child(
                            Button::new("about-close")
                                .primary()
                                .label("Done")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.show_about = false;
                                    this.focus_handle.focus(window, cx);
                                    cx.notify();
                                })),
                        ),
                    ),
            )
    }

    pub(super) fn render_quit_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        let dirty = self.docs.iter().filter(|doc| doc.is_dirty()).count();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .child(
                div()
                    .w(px(460.))
                    .p(px(20.))
                    .rounded(px(6.))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child("Unsaved changes"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{dirty} open document{} {} edits that are not saved to disk.",
                                if dirty == 1 { "" } else { "s" },
                                if dirty == 1 { "has" } else { "have" }
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(Button::new("quit-cancel").label("Cancel").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.pending_quit = false;
                                    cx.notify();
                                }),
                            ))
                            .child(
                                Button::new("quit-discard")
                                    .label("Discard & Quit")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_quit(false, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("quit-save")
                                    .primary()
                                    .label("Save All & Quit")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_quit(true, window, cx);
                                    })),
                            ),
                    ),
            )
    }

    pub(super) fn render_close_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        let dirty = self.pending_close.is_some();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .child(
                div()
                    .w(px(420.))
                    .p(px(20.))
                    .rounded(px(6.))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child("Discard unsaved changes?"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.muted_foreground)
                            .child("This document has edits that have not been saved to disk."),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(Button::new("cancel-close").label("Cancel").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.pending_close = None;
                                    cx.notify();
                                }),
                            ))
                            .child(
                                Button::new("discard-close")
                                    .danger()
                                    .label("Discard")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_pending(false, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("save-close")
                                    .primary()
                                    .label("Save & Close")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_pending(true, window, cx);
                                    })),
                            ),
                    ),
            )
            .when(!dirty, |this| this)
    }
}
