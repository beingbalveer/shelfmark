use std::path::PathBuf;
use std::time::SystemTime;

use super::*;
use crate::platform;
use crate::store::{LibraryLoad, ViewMode};
use gpui_kit::base::text::{TextView, TextViewStyle};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Editor;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, StyledExt};
use gpui_kit::prelude::FluentBuilder;

const ARTICLE_MAX_WIDTH: f32 = 900.0;
const ARTICLE_PADDING: f32 = 80.0;

impl Shelfmark {
    /// Persistent banner shown while `library.json` is unreadable. It stays up
    /// until the user restores the backup or explicitly starts fresh; the
    /// unreadable file is never rewritten from this path.
    pub(super) fn render_recovery_banner(&self, cx: &mut Context<Self>) -> AnyElement {
        let LibraryLoad::Corrupt { path, error } = &self.store.library_load else {
            return div().into_any_element();
        };
        let extra = crate::theme::extra(self.dark_mode);
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(8.))
            .bg(extra.warning_container)
            .border_b_1()
            .border_color(extra.outline_variant)
            .text_size(px(12.))
            .text_color(extra.on_warning_container)
            .child(
                Icon::new(IconName::CircleAlert)
                    .with_size(px(14.))
                    .text_color(extra.error),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().font_semibold().child("The library could not be read"))
                    .child(
                        div()
                            .truncate()
                            .child(format!("{} · {error}", path.display())),
                    ),
            )
            .child(div().flex_1())
            .child(
                Button::new("recovery-restore")
                    .label("Restore Backup")
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.restore_library_from_backup(cx))),
            )
            .child(
                Button::new("recovery-start-fresh")
                    .label("Start Fresh…")
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pending_start_fresh = true;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("recovery-open-folder")
                    .label("Open Data Folder")
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.open_data_folder(cx))),
            )
            .into_any_element()
    }

    fn empty_state_focus_handle(&self, key: String, cx: &Context<Self>) -> FocusHandle {
        self.empty_state_focus
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    pub(super) fn render_external_banner(&self, cx: &mut Context<Self>) -> AnyElement {
        let extra = crate::theme::extra(self.dark_mode);
        let Some(doc) = self.active_doc() else {
            return div().into_any_element();
        };
        if !doc.external_change {
            return div().into_any_element();
        }
        let path = doc.path.clone();
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(8.))
            .bg(extra.warning_container)
            .border_b_1()
            .border_color(extra.outline_variant)
            .text_size(px(12.))
            .text_color(extra.on_warning_container)
            .child(
                Icon::new(IconName::CircleAlert)
                    .with_size(px(14.))
                    .text_color(extra.warning),
            )
            .child("This file changed on disk.")
            .child(div().flex_1())
            .child(
                Button::new("external-reload")
                    .label("Reload")
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.reload_external(&path, window, cx)
                    })),
            )
            .child(
                Button::new("external-keep")
                    .label("Keep Mine")
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(doc) = this.docs.get_mut(this.active) {
                            doc.external_change = false;
                        }
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_content(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);
        let Some(doc) = self.active_doc() else {
            let recent: Vec<PathBuf> = self
                .store
                .library
                .files
                .iter()
                .rev()
                .filter(|file| file.path.exists())
                .take(5)
                .map(|file| file.path.clone())
                .collect();
            {
                let recent_keys: std::collections::HashSet<String> = recent
                    .iter()
                    .map(|path| format!("recent-{}", path.display()))
                    .collect();
                self.empty_state_focus.borrow_mut().retain(|key, _| {
                    matches!(key.as_str(), "empty-open" | "empty-switcher")
                        || recent_keys.contains(key)
                });
            }
            let open_focus = self.empty_state_focus_handle("empty-open".to_string(), cx);
            let switcher_focus = self.empty_state_focus_handle("empty-switcher".to_string(), cx);
            let open_ring = theme.ring;
            let switcher_ring = theme.ring;
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.tab_active)
                .text_color(theme.foreground)
                .child(
                    div()
                        .w(px(460.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(crate::logo::logo_img(68.))
                        .child(div().text_size(px(30.)).font_semibold().child("Shelfmark"))
                        .child(
                            div()
                                .text_size(px(14.))
                                .text_color(extra.on_surface_variant)
                                .child("A native Markdown reader with a reference-only library."),
                        )
                        .child(
                            div()
                                .id("empty-open")
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .h(px(34.))
                                .px(px(8.))
                                .mt(px(12.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .track_focus(&open_focus)
                                .tab_index(0)
                                .role(Role::Button)
                                .aria_label("Open Markdown…")
                                .border_1()
                                .border_color(hsla(0., 0., 0., 0.))
                                .focus_visible(move |style| style.border_color(open_ring))
                                .hover(|style| style.bg(extra.surface_container))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.action_open(&OpenFile, window, cx)
                                }))
                                .on_key_down(cx.listener(
                                    |this, event: &KeyDownEvent, window, cx| {
                                        if is_activation_key(event) {
                                            this.action_open(&OpenFile, window, cx);
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                                .child(
                                    Icon::new(IconName::FolderOpen)
                                        .with_size(px(16.))
                                        .text_color(extra.on_surface_variant),
                                )
                                .child(div().flex_1().text_size(px(13.)).child("Open Markdown…"))
                                .child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(extra.outline_variant)
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .text_size(crate::theme::chrome_text(10.5))
                                        .text_color(extra.on_surface_variant)
                                        .child("⌘O"),
                                ),
                        )
                        .child(
                            div()
                                .id("empty-switcher")
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .h(px(34.))
                                .px(px(8.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .track_focus(&switcher_focus)
                                .tab_index(0)
                                .role(Role::Button)
                                .aria_label("Quick Switcher")
                                .border_1()
                                .border_color(hsla(0., 0., 0., 0.))
                                .focus_visible(move |style| style.border_color(switcher_ring))
                                .hover(|style| style.bg(extra.surface_container))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.action_switcher(&ShowSwitcher, window, cx)
                                }))
                                .on_key_down(cx.listener(
                                    |this, event: &KeyDownEvent, window, cx| {
                                        if is_activation_key(event) {
                                            this.action_switcher(&ShowSwitcher, window, cx);
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                                .child(
                                    Icon::new(IconName::Search)
                                        .with_size(px(16.))
                                        .text_color(extra.on_surface_variant),
                                )
                                .child(div().flex_1().text_size(px(13.)).child("Quick Switcher"))
                                .child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(extra.outline_variant)
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .text_size(crate::theme::chrome_text(10.5))
                                        .text_color(extra.on_surface_variant)
                                        .child("⌘K"),
                                ),
                        )
                        .when(!recent.is_empty(), |this| {
                            this.child(
                                div()
                                    .mt(px(18.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .px(px(8.))
                                            .pb(px(4.))
                                            .text_size(crate::theme::chrome_text(10.5))
                                            .font_semibold()
                                            .text_color(extra.on_surface_variant)
                                            .child("RECENT"),
                                    )
                                    .children(recent.into_iter().map(|path| {
                                        let name = path
                                            .file_name()
                                            .and_then(|value| value.to_str())
                                            .unwrap_or("Untitled")
                                            .to_string();
                                        let parent = path
                                            .parent()
                                            .and_then(|value| value.file_name())
                                            .and_then(|value| value.to_str())
                                            .unwrap_or("")
                                            .to_string();
                                        let tint = file_tint(&path, &extra);
                                        let click_path = path.clone();
                                        let key_path = path.clone();
                                        let focus = self.empty_state_focus_handle(
                                            format!("recent-{}", path.display()),
                                            cx,
                                        );
                                        let ring = theme.ring;
                                        let aria_label = format!("Open {name}");
                                        div()
                                            .id(format!("recent-{}", path.display()))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .h(px(28.))
                                            .px(px(8.))
                                            .rounded(px(4.))
                                            .cursor_pointer()
                                            .text_size(px(12.5))
                                            .text_color(theme.foreground)
                                            .track_focus(&focus)
                                            .tab_index(0)
                                            .role(Role::Button)
                                            .aria_label(aria_label)
                                            .border_1()
                                            .border_color(hsla(0., 0., 0., 0.))
                                            .focus_visible(move |style| style.border_color(ring))
                                            .hover(|style| style.bg(extra.surface_container))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_path(click_path.clone(), window, cx)
                                            }))
                                            .on_key_down(cx.listener(
                                                move |this, event: &KeyDownEvent, window, cx| {
                                                    if is_activation_key(event) {
                                                        this.open_path(
                                                            key_path.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                        cx.stop_propagation();
                                                    }
                                                },
                                            ))
                                            .child(
                                                Icon::new(IconName::FileText)
                                                    .with_size(px(15.))
                                                    .text_color(tint),
                                            )
                                            .child(div().truncate().child(name))
                                            .child(div().flex_1())
                                            .child(
                                                div()
                                                    .text_size(crate::theme::chrome_text(11.))
                                                    .text_color(extra.on_surface_variant)
                                                    .truncate()
                                                    .child(parent),
                                            )
                                    })),
                            )
                        })
                        .child(
                            div()
                                .mt(px(10.))
                                .px(px(8.))
                                .text_size(crate::theme::chrome_text(11.5))
                                .text_color(extra.on_surface_variant)
                                .child("Or drop a .md file anywhere in this window."),
                        ),
                )
                .into_any_element();
        };

        if doc.missing {
            let path = display_path(&doc.path);
            return div()
                .id("missing-document")
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .bg(theme.tab_active)
                .text_color(theme.foreground)
                .child(
                    Icon::new(IconName::CircleAlert)
                        .with_size(px(24.))
                        .text_color(extra.warning),
                )
                .child(
                    div()
                        .text_size(px(18.))
                        .font_semibold()
                        .child("File not found"),
                )
                .child(
                    div()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(crate::theme::chrome_text(11.5))
                        .text_color(extra.on_surface_variant)
                        .child(path),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(extra.on_surface_variant)
                        .child("The original file may have been moved or deleted."),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .mt(px(6.))
                        .child(
                            Button::new("locate-missing")
                                .primary()
                                .label("Locate…")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.locate_missing(window, cx)
                                })),
                        )
                        .child(Button::new("close-missing").label("Close Tab").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.request_close(this.active, window, cx)
                            }),
                        )),
                )
                .into_any_element();
        }

        if doc.loading {
            let title = doc.title.clone();
            return div()
                .id("loading-document")
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .bg(theme.tab_active)
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(extra.on_surface_variant)
                        .child(format!("Loading {title}…")),
                )
                .into_any_element();
        }

        match doc.mode {
            ViewMode::Preview => {
                let mut code_block = StyleRefinement::default();
                code_block = code_block
                    .bg(extra.surface_container)
                    .border_1()
                    .border_color(extra.outline_variant)
                    .rounded(px(4.))
                    .p(px(12.))
                    .text_size(px(13.));

                let mut table = StyleRefinement::default();
                table = table
                    .border_1()
                    .border_color(extra.outline_variant)
                    .rounded(px(4.));

                let mut table_head = StyleRefinement::default();
                table_head = table_head
                    .bg(extra.surface_container)
                    .text_color(extra.on_surface_variant);

                let mut table_cell = StyleRefinement::default();
                table_cell = table_cell.px(px(12.)).py(px(8.)).text_size(px(14.));

                let mut blockquote = StyleRefinement::default();
                blockquote = blockquote
                    .bg(extra.quote_bg)
                    .border_1()
                    .border_color(extra.outline_variant.opacity(0.7))
                    .rounded(px(4.))
                    .text_color(extra.quote_fg);

                let base_theme = gpui_kit::base::Theme::global(cx);
                let text_style = TextViewStyle::from_theme(&base_theme)
                    .with_foreground(theme.foreground)
                    .with_muted_foreground(extra.on_surface_variant)
                    .with_link(theme.link)
                    .with_link_hover(theme.link_hover)
                    .with_selection(theme.selection)
                    .with_code_background(extra.code_bg)
                    .with_border(extra.outline_variant)
                    .with_paragraph_gap(rems(1.2))
                    .with_heading(|level| match level {
                        1 => StyleRefinement::default()
                            .text_size(px(27.))
                            .font_weight(FontWeight::BOLD)
                            .line_height(relative(1.22))
                            .pb(px(22.)),
                        2 => StyleRefinement::default().text_size(px(21.)),
                        3 => StyleRefinement::default().text_size(px(18.)),
                        4 => StyleRefinement::default().text_size(px(16.)),
                        5 => StyleRefinement::default().text_size(px(15.)),
                        _ => StyleRefinement::default().text_size(px(14.)),
                    })
                    .with_code_block(code_block)
                    .with_inline_code(HighlightStyle {
                        color: Some(extra.code_fg),
                        background_color: Some(extra.code_bg),
                        ..Default::default()
                    })
                    .with_table(table)
                    .with_table_head(table_head)
                    .with_table_cell(table_cell)
                    .with_blockquote_style(blockquote)
                    .with_dark(self.dark_mode);

                // The preview lives in an ordinary scrolling div, so
                // `TextViewState::reveal_range` has no scroll container of its
                // own to move; forward the revealed line's bounds to the
                // article's scroll handle. Find and outline jumps rely on it.
                let reveal_scroll = doc.preview_scroll.clone();

                let preview_state = doc.preview_state.clone();
                let body: AnyElement = match doc.preview_state.as_ref() {
                    // The active Preview tab owns the only parsed state; it is
                    // dropped when the tab goes inactive or switches to Edit.
                    Some(state) => {
                        let action_bg = extra.surface_low;
                        let action_fg = extra.on_surface_variant;
                        let action_hover = theme.foreground;
                        let action_mono = cx.theme().mono_font_family.clone();
                        let action_border = extra.outline_variant;
                        TextView::new(state)
                            .on_reveal(move |line, _window, _cx| {
                                let viewport = reveal_scroll.bounds();
                                let mut offset = reveal_scroll.offset();
                                if line.bottom() > viewport.bottom() {
                                    offset.y -= line.bottom() - viewport.bottom();
                                } else if line.top() < viewport.top() {
                                    offset.y += viewport.top() - line.top();
                                }
                                reveal_scroll.set_offset(offset);
                            })
                            .style(text_style)
                            .text_size(px(self.font_size))
                            .line_height(relative(1.65))
                            .w_full()
                            .selectable(true)
                            .code_block_actions(move |code_block, _, _cx| {
                                let lang = code_block
                                    .lang()
                                    .map(|value| value.to_string())
                                    .unwrap_or_else(|| "code".to_string());
                                let span = code_block.span.map(|span| span.start).unwrap_or(0);
                                let code = code_block.code().to_string();
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(action_bg)
                                    .border_1()
                                    .border_color(action_border)
                                    .text_size(px(11.))
                                    .child(
                                        div()
                                            .font_family(action_mono.clone())
                                            .text_color(action_fg)
                                            .child(lang),
                                    )
                                    .child(
                                        div()
                                            .id(("copy-code", span))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .cursor_pointer()
                                            .text_color(action_fg)
                                            .hover(|style| style.text_color(action_hover))
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    code.clone(),
                                                ));
                                            })
                                            .child(Icon::new(IconName::Copy).with_size(px(12.)))
                                            .child("Copy"),
                                    )
                            })
                            .on_link_click(|url, _event, _window, cx| {
                                let value = url.to_string();
                                let scheme = value
                                    .split_once(':')
                                    .map(|(scheme, _)| scheme)
                                    .unwrap_or("");
                                if matches!(scheme, "http" | "https" | "mailto") {
                                    cx.open_url(&value);
                                } else if !value.starts_with('#') {
                                    platform::enqueue_link(value);
                                }
                            })
                            .into_any_element()
                    }
                    None => {
                        let message = if doc.preview_capped {
                            "Preview is disabled for files larger than 10 MB."
                        } else {
                            "Rendering preview…"
                        };
                        div()
                            .py(px(24.))
                            .text_size(px(12.5))
                            .text_color(extra.on_surface_variant)
                            .child(message)
                            .into_any_element()
                    }
                };
                let scroll = div()
                    .id(("preview-scroll", self.active))
                    .size_full()
                    .bg(theme.tab_active)
                    .overflow_y_scroll()
                    .track_scroll(&doc.preview_scroll)
                    .child(
                        div()
                            .w_full()
                            .max_w(px(ARTICLE_MAX_WIDTH))
                            .mx_auto()
                            .px(px(ARTICLE_PADDING))
                            .py(px(32.))
                            .flex()
                            .flex_col()
                            .gap(px(20.))
                            .text_size(px(self.font_size))
                            .line_height(relative(1.65))
                            .child(self.render_article_header(doc, cx))
                            .child(body),
                    );

                match preview_state {
                    Some(state) => scroll
                        .context_menu(move |menu, _, cx| {
                            let has_selection = !state.read(cx).selected_text().trim().is_empty();
                            menu.menu_with_disabled(
                                "Copy",
                                Box::new(CopyPreviewSelection),
                                !has_selection,
                            )
                            .separator()
                            .menu("Select All", Box::new(SelectAllPreview))
                        })
                        .into_any_element(),
                    None => scroll.into_any_element(),
                }
            }
            ViewMode::Edit => {
                if let Some(editor) = &doc.editor {
                    div()
                        .size_full()
                        .bg(theme.tab_active)
                        .child(
                            Editor::new(editor)
                                .bordered(false)
                                .appearance(false)
                                .text_size(px((self.font_size - 1.0).max(12.)))
                                .size_full(),
                        )
                        .into_any_element()
                } else {
                    div().size_full().bg(theme.tab_active).into_any_element()
                }
            }
        }
    }

    fn render_article_header(&self, doc: &Document, cx: &mut Context<Self>) -> AnyElement {
        let extra = crate::theme::extra(self.dark_mode);
        let category = self
            .store
            .library
            .file_by_path(&doc.path)
            .map(|file| {
                let mut names = file.folders.iter().filter_map(|id| {
                    self.store
                        .library
                        .folders
                        .iter()
                        .find(|folder| folder.id == *id)
                        .map(|folder| folder.name.as_str())
                });
                match names.next() {
                    Some(first) => {
                        let remaining = names.count();
                        if remaining == 0 {
                            first.to_string()
                        } else {
                            format!("{first} +{remaining}")
                        }
                    }
                    None => "Library".to_string(),
                }
            })
            .unwrap_or_else(|| "Library".to_string());
        let updated = relative_updated(doc.modified);

        let badge = |text: String, background: Hsla, foreground: Hsla| {
            div()
                .px(px(6.))
                .py(px(2.))
                .rounded(px(4.))
                .bg(background)
                .text_color(foreground)
                .text_size(px(12.))
                .font_medium()
                .child(text)
        };

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pb(px(16.))
            .border_b_1()
            .border_color(extra.outline_variant.opacity(0.7))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(badge(category, extra.tag_bg, extra.tag_fg))
                    .child(badge(
                        "Original untouched".to_string(),
                        extra.success_container,
                        extra.on_success_container,
                    ))
                    .when(doc.external_change, |this| {
                        this.child(badge(
                            "Changed on disk".to_string(),
                            extra.warning_container,
                            extra.on_warning_container,
                        ))
                    })
                    .when_some(updated, |this, updated| {
                        this.child(
                            div()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(px(12.))
                                .text_color(extra.on_surface_variant)
                                .child(format!("Updated {updated}")),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// Renders the document for preview exactly as written.
///
/// Kept as an entry point so the preview pipeline is unit-testable; the
/// Markdown is passed through unchanged and the file on disk is never
/// modified.
pub(super) fn preview_markdown(raw: &str) -> SharedString {
    raw.into()
}

fn relative_updated(modified: Option<SystemTime>) -> Option<String> {
    let modified = modified?;
    let elapsed = SystemTime::now().duration_since(modified).ok()?;
    let minutes = elapsed.as_secs() / 60;
    Some(if minutes < 1 {
        "just now".to_string()
    } else if minutes < 60 {
        format!("{minutes}m ago")
    } else if minutes < 24 * 60 {
        format!("{}h ago", minutes / 60)
    } else {
        format!("{}d ago", minutes / (24 * 60))
    })
}
