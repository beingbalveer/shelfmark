use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{
    ActiveTheme, Icon, IconName, InteractiveElementExt, Selectable, Sizable, StyledExt,
};
use gpui_kit::prelude::FluentBuilder;

use super::*;
use crate::store::ViewMode;
use crate::switcher::disambiguated_name;

const HEADER_HEIGHT: f32 = 38.0;
const HEADER_LEFT_COMPACT: f32 = 220.0;

pub(super) struct HeaderDragState {
    pub(super) should_move: bool,
}

impl Shelfmark {
    pub(super) fn render_header(
        &self,
        drag_state: &Entity<HeaderDragState>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);
        let left_width = if self.sidebar_visible {
            self.sidebar_width
        } else {
            HEADER_LEFT_COMPACT
        };

        let mut tabs: Vec<AnyElement> = Vec::new();
        for (index, doc) in self.docs.iter().enumerate() {
            let active = index == self.active;
            let dirty = doc.is_dirty();
            let loading = doc.loading;
            let untitled = doc.untitled;
            let pinned = doc.pinned;
            let tab_theme = theme;
            let tab_group = format!("doc-tab-{index}");
            let label = self.tab_label(doc);
            let drag_label = label.clone();
            let drag_path = doc.path.clone();
            let aria_label = tab_accessibility_label(&label, dirty);
            let close_label = format!("Close {label}");
            let focus_handle = doc.focus_handle.clone();

            tabs.push(
                div()
                    .id(("tab", index))
                    .group(tab_group.clone())
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h_full()
                    .px(px(if pinned { 8. } else { 12. }))
                    .flex_shrink_0()
                    .max_w(px(if pinned { 170. } else { 300. }))
                    .border_r_1()
                    .border_color(tab_theme.border)
                    .shadow_none()
                    .bg(if active {
                        tab_theme.tab_active
                    } else {
                        tab_theme.tab_bar
                    })
                    .text_color(if active {
                        tab_theme.tab_active_foreground
                    } else {
                        tab_theme.tab_foreground
                    })
                    .cursor_pointer()
                    .track_focus(&focus_handle)
                    .tab_index(0)
                    .role(Role::Tab)
                    .aria_selected(active)
                    .aria_label(aria_label)
                    .focus_visible(move |style| style.shadow(focus_ring_shadow(tab_theme.ring)))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        this.handle_tab_key(index, event, window, cx)
                    }))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.prevent_default();
                    })
                    .when(!active, |this| {
                        this.hover(|style| style.bg(tab_theme.list_hover))
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.activate(index, window, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| {
                            this.request_close(index, window, cx)
                        }),
                    )
                    .on_drag(
                        DragTab { path: drag_path },
                        move |_: &DragTab, offset, _, cx| {
                            cx.new(|_| super::sidebar::DragPreview {
                                name: drag_label.clone().into(),
                                offset,
                            })
                        },
                    )
                    .on_drop(cx.listener(move |this, drag: &DragTab, _, cx| {
                        this.reorder_tab(&drag.path, index, cx)
                    }))
                    .context_menu(move |menu, _, _| {
                        menu.menu(
                            if pinned { "Unpin Tab" } else { "Pin Tab" },
                            Box::new(TogglePinTab { index }),
                        )
                        .menu(
                            "Close Other Tabs",
                            Box::new(CloseOtherTabs { index: Some(index) }),
                        )
                        .menu(
                            "Close Tabs to the Right",
                            Box::new(CloseTabsToTheRight { index: Some(index) }),
                        )
                        .separator()
                        .menu_with_disabled(
                            "Reveal in Finder",
                            Box::new(RevealTab { index }),
                            untitled,
                        )
                    })
                    .child(
                        Icon::new(IconName::FileText)
                            .with_size(px(13.))
                            .text_color(if active {
                                extra.tab_icon_active
                            } else {
                                extra.tab_icon
                            }),
                    )
                    .when(pinned, |this| {
                        this.child(
                            Icon::new(IconName::StarFill)
                                .with_size(px(10.))
                                .text_color(tab_theme.muted_foreground),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_medium()
                            .truncate()
                            .child(self.tab_label(doc)),
                    )
                    .when(loading, |this| {
                        this.child(
                            div()
                                .size(px(5.))
                                .rounded_full()
                                .bg(tab_theme.muted_foreground.opacity(0.5)),
                        )
                    })
                    .when(dirty && !loading, |this| {
                        this.child(
                            div()
                                .size(px(5.))
                                .rounded_full()
                                .bg(tab_theme.muted_foreground),
                        )
                    })
                    .child(
                        icon_button(
                            cx,
                            ("close-tab", index),
                            IconName::Close,
                            "Close Tab",
                            14.,
                            18.,
                            (tab_theme.muted_foreground, tab_theme.foreground),
                        )
                        .accessibility_label(close_label)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.request_close(index, window, cx);
                                cx.stop_propagation();
                            },
                        )),
                    )
                    .into_any_element(),
            );
        }

        let left_controls = div()
            .w(px(left_width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_start()
            .gap(px(3.))
            .pl(px(90.))
            .pr(px(8.))
            .border_r_1()
            .border_color(theme.border)
            .child(
                icon_button(
                    cx,
                    "toggle-sidebar",
                    IconName::PanelLeft,
                    "Toggle Sidebar (⌘\\)",
                    15.,
                    26.,
                    (extra.toolbar_icon, extra.toolbar_icon_hover),
                )
                .selected(self.sidebar_visible)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.action_toggle_sidebar(&ToggleSidebar, window, cx)
                })),
            )
            .child(
                icon_button(
                    cx,
                    "new-folder",
                    IconName::Plus,
                    "New Folder",
                    15.,
                    26.,
                    (extra.toolbar_icon, extra.toolbar_icon_hover),
                )
                .on_click(cx.listener(|this, _, window, cx| this.create_folder(None, window, cx))),
            )
            .child(
                icon_button(
                    cx,
                    "open",
                    IconName::FolderOpen,
                    "Open Markdown (⌘O)",
                    15.,
                    26.,
                    (extra.toolbar_icon, extra.toolbar_icon_hover),
                )
                .on_click(
                    cx.listener(|this, _, window, cx| this.action_open(&OpenFile, window, cx)),
                ),
            )
            .child(
                icon_button(
                    cx,
                    "search",
                    IconName::Search,
                    "Quick Switcher (⌘K)",
                    15.,
                    26.,
                    (extra.toolbar_icon, extra.toolbar_icon_hover),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.action_switcher(&ShowSwitcher, window, cx)
                })),
            );

        let right_actions = div()
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(3.))
            .pl(px(8.))
            .pr(px(12.))
            .when_some(
                self.active_doc()
                    .filter(|doc| !doc.loading)
                    .map(|doc| doc.mode),
                |this, mode| {
                    let (icon, label) = match mode {
                        ViewMode::Preview => (IconName::Eye, "Switch to Edit (⌘E)"),
                        ViewMode::Edit => (IconName::SquareTerminal, "Switch to Preview (⌘E)"),
                    };
                    this.child(
                        icon_button(
                            cx,
                            "toggle-mode",
                            icon,
                            label,
                            15.,
                            26.,
                            (extra.toolbar_icon, extra.toolbar_icon_hover),
                        )
                        .accessibility_label(label)
                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                            window.prevent_default();
                        })
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_mode(window, cx))),
                    )
                    .when(
                        self.active_doc().map(|doc| doc.is_dirty()).unwrap_or(false),
                        |this| {
                            this.child(
                                Button::new("save")
                                    .ghost()
                                    .small()
                                    .label("Save")
                                    .text_size(px(12.))
                                    .tooltip("Save (⌘S)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.action_save(&SaveFile, window, cx)
                                    })),
                            )
                        },
                    )
                },
            )
            .child(
                icon_button(
                    cx,
                    "settings",
                    IconName::Settings,
                    "Settings (⌘,)",
                    15.,
                    26.,
                    (extra.toolbar_icon, extra.toolbar_icon_hover),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.action_show_settings(&ShowSettings, window, cx)
                })),
            );

        div()
            .id("app-header")
            .flex()
            .items_center()
            .h(px(HEADER_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.border)
            .shadow_none()
            .on_mouse_down(
                MouseButton::Left,
                window.listener_for(drag_state, |state, _, window, _| {
                    state.should_move = !window.default_prevented();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                window.listener_for(drag_state, |state, _, _, _| {
                    state.should_move = false;
                }),
            )
            .on_mouse_move(window.listener_for(
                drag_state,
                |state, event: &MouseMoveEvent, window, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        state.should_move = false;
                        return;
                    }
                    if state.should_move {
                        state.should_move = false;
                        cx.stop_active_drag(window);
                        window.start_window_move();
                    }
                },
            ))
            .on_double_click(|_, window, _| window.titlebar_double_click())
            .child(left_controls)
            .child(
                div()
                    .id("tabs-scroll")
                    .role(Role::TabList)
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_stretch()
                    .overflow_x_scroll()
                    .shadow_none()
                    .children(tabs)
                    .child(
                        div()
                            .id("tab-strip-tail")
                            .flex_1()
                            .min_w(px(48.))
                            .h_full()
                            .on_drop(cx.listener(|this, drag: &DragTab, _, cx| {
                                this.reorder_tab_to_end(&drag.path, cx)
                            })),
                    ),
            )
            .child(right_actions)
    }

    fn focus_tab(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.docs.get(index) {
            doc.focus_handle.focus(window, cx);
        }
    }

    fn handle_tab_key(
        &mut self,
        index: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.docs.len() {
            return;
        }
        match event.keystroke.key.as_str() {
            "left" if index > 0 => self.focus_tab(index - 1, window, cx),
            "right" if index + 1 < self.docs.len() => self.focus_tab(index + 1, window, cx),
            "left" | "right" => return,
            "enter" | "space" => {
                // The close button owns its own activation; only activate the
                // tab when the tab itself has focus.
                let tab_owns_focus = window.focused(cx).as_ref()
                    == self.docs.get(index).map(|doc| &doc.focus_handle);
                if !tab_owns_focus {
                    return;
                }
                self.activate(index, window, cx);
            }
            "delete" | "backspace" => self.request_close(index, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tab_label(&self, doc: &Document) -> String {
        if doc.untitled {
            return doc.title.to_string();
        }
        let path = &doc.path;
        let stem = path.file_stem().and_then(|value| value.to_str());
        let duplicates = stem
            .map(|stem| {
                self.store
                    .library
                    .files
                    .iter()
                    .filter(|file| {
                        file.path.file_stem().and_then(|value| value.to_str()) == Some(stem)
                    })
                    .count()
            })
            .unwrap_or(0);
        let file_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("Untitled");
        disambiguated_name(path, file_name, duplicates > 1)
    }
}
