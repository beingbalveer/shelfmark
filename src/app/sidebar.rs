use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use super::*;
use crate::switcher::disambiguated_name;
use gpui_kit::base::{HandleEdge, ResizeHandleContext, ResizeHandleState};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{
    ActiveTheme, Icon, IconName, InteractiveElementExt, Sizable, Size, StyledExt,
};
use gpui_kit::prelude::FluentBuilder;

const SIDEBAR_RESIZE_HANDLE_WIDTH: f32 = 5.0;
const TREE_ROW_BASE_HEIGHT: f32 = 28.0;
const FILE_ROW_BASE_HEIGHT: f32 = 28.0;

/// Stable identity for a row in the sidebar tree, used for focus and keyboard
/// navigation. A file appears once per scope (inbox or a folder).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum SidebarRowId {
    Folder(u64),
    File { path: PathBuf, folder: Option<u64> },
}

/// Keyboard action resolved against the current visible rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SidebarKeyAction {
    Focus(SidebarRowId),
    Expand(u64),
    Collapse(u64),
    Activate(SidebarRowId),
}

/// Flattens the rendered sidebar into pre-order row identities: inbox files,
/// then each root folder with its files and child folders when expanded.
pub(super) fn visible_sidebar_rows(
    library: &Library,
    expanded: &HashSet<u64>,
) -> Vec<SidebarRowId> {
    let mut rows = Vec::new();
    for file in library.inbox_files() {
        rows.push(SidebarRowId::File {
            path: file.path.clone(),
            folder: None,
        });
    }
    let mut visited = HashSet::new();
    for folder in library.root_folders() {
        push_folder_rows(library, expanded, folder.id, &mut visited, &mut rows);
    }
    rows
}

fn push_folder_rows(
    library: &Library,
    expanded: &HashSet<u64>,
    folder_id: u64,
    visited: &mut HashSet<u64>,
    rows: &mut Vec<SidebarRowId>,
) {
    // Defensive: a hand-edited library with a parent cycle must not hang the UI.
    if !visited.insert(folder_id) {
        return;
    }
    rows.push(SidebarRowId::Folder(folder_id));
    if !expanded.contains(&folder_id) {
        return;
    }
    for file in library.files_in_folder(folder_id) {
        rows.push(SidebarRowId::File {
            path: file.path.clone(),
            folder: Some(folder_id),
        });
    }
    for child in library.children(folder_id) {
        push_folder_rows(library, expanded, child.id, visited, rows);
    }
}

fn folder_parent(library: &Library, folder_id: u64) -> Option<u64> {
    library
        .folders
        .iter()
        .find(|folder| folder.id == folder_id)
        .and_then(|folder| folder.parent)
}

/// Resolves an arrow/activation key for the focused sidebar row. Arrow
/// movement clamps at the ends; Left/Right collapse and expand folders.
pub(super) fn sidebar_key_action(
    rows: &[SidebarRowId],
    library: &Library,
    expanded: &HashSet<u64>,
    current: &SidebarRowId,
    key: &str,
) -> Option<SidebarKeyAction> {
    let position = rows.iter().position(|row| row == current)?;
    match key {
        "up" if position > 0 => Some(SidebarKeyAction::Focus(rows[position - 1].clone())),
        "down" if position + 1 < rows.len() => {
            Some(SidebarKeyAction::Focus(rows[position + 1].clone()))
        }
        "up" | "down" => None,
        "left" => match current {
            SidebarRowId::Folder(id) if expanded.contains(id) => {
                Some(SidebarKeyAction::Collapse(*id))
            }
            SidebarRowId::Folder(id) => folder_parent(library, *id)
                .map(|parent| SidebarKeyAction::Focus(SidebarRowId::Folder(parent))),
            SidebarRowId::File {
                folder: Some(folder_id),
                ..
            } => Some(SidebarKeyAction::Focus(SidebarRowId::Folder(*folder_id))),
            SidebarRowId::File { folder: None, .. } => None,
        },
        "right" => match current {
            SidebarRowId::Folder(id) if !expanded.contains(id) => {
                Some(SidebarKeyAction::Expand(*id))
            }
            SidebarRowId::Folder(id) => {
                let next = rows.get(position + 1)?;
                let is_child = match next {
                    SidebarRowId::File { folder, .. } => folder == &Some(*id),
                    SidebarRowId::Folder(child) => folder_parent(library, *child) == Some(*id),
                };
                is_child.then(|| SidebarKeyAction::Focus(next.clone()))
            }
            SidebarRowId::File { .. } => None,
        },
        "enter" | "space" => Some(SidebarKeyAction::Activate(current.clone())),
        _ => None,
    }
}

#[derive(Clone)]
struct DragFile {
    path: PathBuf,
    name: SharedString,
}

#[derive(Clone)]
struct DragFolder {
    id: u64,
    name: SharedString,
}

pub(super) struct DragPreview {
    pub(super) name: SharedString,
    pub(super) offset: Point<Pixels>,
}

#[derive(Clone)]
struct SidebarResizeDrag;

struct SidebarResizePreview;

impl Render for SidebarResizePreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        div().pl(self.offset.x).pt(self.offset.y).child(
            div()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .bg(theme.popover)
                .border_1()
                .border_color(theme.primary)
                .text_size(crate::theme::chrome_text(12.))
                .text_color(theme.foreground)
                .child(self.name.clone()),
        )
    }
}

impl Shelfmark {
    pub(super) fn render_sidebar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);

        let visible = visible_sidebar_rows(&self.store.library, &self.expanded_folders);
        {
            let visible: HashSet<SidebarRowId> = visible.into_iter().collect();
            self.sidebar_row_focus
                .borrow_mut()
                .retain(|row, _| visible.contains(row));
        }

        let mut seen_stems = HashSet::new();
        let mut duplicate_stems = HashSet::new();
        for file in &self.store.library.files {
            if let Some(stem) = file.path.file_stem().and_then(|value| value.to_str())
                && !seen_stems.insert(stem.to_string())
            {
                duplicate_stems.insert(stem.to_string());
            }
        }

        let root_files: Vec<AnyElement> = self
            .store
            .library
            .inbox_files()
            .iter()
            .map(|file| self.render_file_row(&file.path, None, &duplicate_stems, window, cx))
            .collect();

        let mut folder_rows = Vec::new();
        let mut visited = HashSet::new();
        for folder in self.store.library.root_folders() {
            folder_rows.push(self.render_folder(
                folder.id,
                &duplicate_stems,
                &mut visited,
                0,
                window,
                cx,
            ));
        }
        let empty = root_files.is_empty() && folder_rows.is_empty();

        let resize_handle =
            gpui_kit::base::resize_handle::<SidebarResizeDrag, SidebarResizePreview>(
                "sidebar-resize",
                Axis::Horizontal,
            )
            .inside(HandleEdge::Trailing)
            .with_appearance(Rc::new(
                move |handle: &ResizeHandleContext, _: &mut Window, cx: &mut App| {
                    let fill = match handle.state() {
                        ResizeHandleState::Idle => hsla(0., 0., 0., 0.),
                        ResizeHandleState::Hovered | ResizeHandleState::Pressed => {
                            extra.outline_variant.opacity(0.3)
                        }
                        ResizeHandleState::Dragging => cx.theme().colors.primary,
                    };
                    Some(
                        div()
                            .ml(px(1.0 - SIDEBAR_RESIZE_HANDLE_WIDTH))
                            .w(px(SIDEBAR_RESIZE_HANDLE_WIDTH))
                            .h_full()
                            .bg(fill)
                            .into_any_element(),
                    )
                },
            ))
            .on_drag(SidebarResizeDrag, {
                let view = cx.entity();
                move |_: &SidebarResizeDrag,
                      offset: &Point<Pixels>,
                      _: &mut Window,
                      cx: &mut App| {
                    let offset_x: f32 = offset.x.into();
                    let drag_offset = (SIDEBAR_RESIZE_HANDLE_WIDTH - offset_x).max(0.0);
                    view.update(cx, |this, cx| {
                        this.sidebar_drag_offset = drag_offset;
                        this.sidebar_resizing = true;
                        cx.notify();
                    });
                    cx.new(|_| SidebarResizePreview)
                }
            })
            .on_double_click(cx.listener(|this, _, window, cx| {
                this.reset_sidebar_width(window, cx);
            }));

        div()
            .id("sidebar")
            .relative()
            .flex()
            .flex_col()
            .w(px(self.sidebar_width))
            .h_full()
            .flex_shrink_0()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<SidebarResizeDrag>, window, cx| {
                    let pointer_x: f32 = event.event.position.x.into();
                    this.set_sidebar_width(pointer_x + this.sidebar_drag_offset, window, cx);
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(34.))
                            .px(px(8.))
                            .gap(px(5.))
                            .child(crate::logo::logo_img(15.))
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_size(crate::theme::chrome_text(11.))
                                    .font_semibold()
                                    .text_color(extra.on_surface_variant)
                                    .child("VIRTUAL FOLDERS"),
                            )
                            .child(
                                icon_button(
                                    cx,
                                    "sidebar-new-folder",
                                    IconName::Plus,
                                    "New Folder",
                                    12.,
                                    24.,
                                    (extra.tab_icon, extra.toolbar_icon_hover),
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.create_folder(None, window, cx),
                                )),
                            )
                            .child(
                                icon_button(
                                    cx,
                                    "collapse-folders",
                                    IconName::ChevronUp,
                                    "Collapse All Folders",
                                    12.,
                                    24.,
                                    (extra.tab_icon, extra.toolbar_icon_hover),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.expanded_folders.clear();
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .id("sidebar-scroll")
                            .role(Role::Tree)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.sidebar_scroll)
                            .px(px(6.))
                            .pb(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .when(self.root_drop_hover, |this| {
                                this.bg(theme.primary.opacity(0.08))
                            })
                            .on_drop(cx.listener(|this, drag: &DragFolder, _, cx| {
                                this.move_folder_to(drag.id, None, cx)
                            }))
                            .on_drag_move(cx.listener(
                                |this, event: &DragMoveEvent<DragFolder>, _, cx| {
                                    let inside = event.bounds.contains(&event.event.position);
                                    if inside && !this.root_drop_hover {
                                        this.root_drop_hover = true;
                                        cx.notify();
                                    } else if !inside && this.root_drop_hover {
                                        this.root_drop_hover = false;
                                        cx.notify();
                                    }
                                },
                            ))
                            .children(root_files)
                            .children(folder_rows)
                            .when(empty, |this| {
                                this.child(
                                    div()
                                        .px(px(8.))
                                        .py(px(8.))
                                        .text_size(crate::theme::chrome_text(12.))
                                        .text_color(theme.muted_foreground)
                                        .child("No folders yet"),
                                )
                            }),
                    ),
            )
            .child(resize_handle)
    }

    fn render_file_row(
        &self,
        path: &Path,
        folder_id: Option<u64>,
        duplicate_stems: &HashSet<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);
        let path = path.to_path_buf();
        let file_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("Untitled");
        let duplicate = path
            .file_stem()
            .and_then(|value| value.to_str())
            .is_some_and(|stem| duplicate_stems.contains(stem));
        let display_name = disambiguated_name(&path, file_name, duplicate);
        let scope = folder_id
            .map(|id| format!("folder-{id}"))
            .unwrap_or_else(|| "root".to_string());
        let row_path = path.clone();
        let hover_path = path.clone();
        let drag = DragFile {
            path: path.clone(),
            name: display_name.clone().into(),
        };
        let is_active = self
            .active_doc()
            .map(|doc| !doc.untitled && doc.path == path)
            .unwrap_or(false);
        let (file_icon_name, icon_color) = file_icon(file_name);
        let label_color = sidebar_label_color(self.dark_mode);
        let row_id = SidebarRowId::File {
            path: path.clone(),
            folder: folder_id,
        };
        let focus = self.row_focus_handle(row_id.clone(), cx);
        let keyboard_focused =
            focus.contains_focused(window, cx) && window.last_input_was_keyboard();
        let ring = theme.ring;
        let key_row = row_id.clone();

        let row =
            div()
                .id(format!("file-{scope}-{}", path.display()))
                .relative()
                .flex()
                .items_center()
                .gap(crate::theme::chrome_metric(8.))
                .h(crate::theme::chrome_metric(FILE_ROW_BASE_HEIGHT))
                .px(crate::theme::chrome_metric(6.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(crate::theme::chrome_text(13.))
                .text_color(label_color)
                .track_focus(&focus)
                .tab_index(0)
                .role(Role::ListItem)
                .aria_label(display_name.clone())
                .aria_selected(is_active)
                .border_1()
                .border_color(hsla(0., 0., 0., 0.))
                .focus_visible(move |style| style.border_color(ring))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    this.handle_sidebar_row_key(key_row.clone(), event, window, cx)
                }))
                .bg(if is_active {
                    theme.sidebar_accent
                } else {
                    hsla(0., 0., 0., 0.)
                })
                .hover(move |style| {
                    style.bg(if is_active {
                        theme.sidebar_accent
                    } else {
                        theme.list_hover
                    })
                })
                .on_hover(cx.listener(move |this, hovered, _, cx| {
                    if *hovered {
                        this.hovered_file = Some(hover_path.clone());
                    } else if this.hovered_file.as_ref() == Some(&hover_path) {
                        this.hovered_file = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_path(row_path.clone(), window, cx)
                }))
                .on_drag(drag, |drag: &DragFile, position, _, cx| {
                    cx.new(|_| DragPreview {
                        name: drag.name.clone(),
                        offset: position,
                    })
                })
                .context_menu({
                    let menu_path = path.clone();
                    move |menu, _, _| {
                        let menu = menu
                            .menu(
                                "Reveal in Finder",
                                Box::new(RevealPath {
                                    path: menu_path.clone(),
                                }),
                            )
                            .separator();
                        if let Some(folder_id) = folder_id {
                            menu.menu(
                                "Remove from Folder",
                                Box::new(RemoveFromFolder {
                                    path: menu_path.clone(),
                                    folder_id,
                                }),
                            )
                        } else {
                            menu.menu(
                                "Remove from Library",
                                Box::new(RemoveLibraryFile {
                                    path: menu_path.clone(),
                                }),
                            )
                        }
                    }
                })
                .child(
                    Icon::new(file_icon_name)
                        .with_size(px(15.))
                        .text_color(icon_color),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .truncate()
                        .child(display_name.clone()),
                )
                .when(
                    folder_id.is_some()
                        && (self.hovered_file.as_ref() == Some(&path) || keyboard_focused),
                    |this| {
                        let folder_id = folder_id.expect("folder row");
                        let path = path.clone();
                        this.child(
                            div()
                                .absolute()
                                .top_0()
                                .right(px(4.))
                                .h_full()
                                .flex()
                                .items_center()
                                .pl(px(2.))
                                .bg(if is_active {
                                    theme.sidebar_accent
                                } else {
                                    theme.list_hover
                                })
                                .child(
                                    icon_button(
                                        cx,
                                        format!("remove-file-{scope}-{}", path.display()),
                                        IconName::Close,
                                        "Remove from Folder",
                                        12.,
                                        18.,
                                        (extra.tab_icon, extra.toolbar_icon_hover),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.remove_from_folder(&path, folder_id, cx);
                                            cx.stop_propagation();
                                        },
                                    )),
                                ),
                        )
                    },
                );

        row.into_any_element()
    }

    fn render_folder(
        &self,
        folder_id: u64,
        duplicate_stems: &HashSet<String>,
        visited: &mut HashSet<u64>,
        depth: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Defensive guard: normalization repairs cycles and over-deep chains on
        // load, but a cycle introduced after load must never hang rendering.
        if depth >= MAX_FOLDER_DEPTH || !visited.insert(folder_id) {
            return div().into_any_element();
        }
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);
        let Some(folder) = self
            .store
            .library
            .folders
            .iter()
            .find(|folder| folder.id == folder_id)
        else {
            return div().into_any_element();
        };
        let folder_name = folder.name.clone();
        let expanded = self.expanded_folders.contains(&folder_id);
        let editing = self
            .inline_folder_edit
            .as_ref()
            .is_some_and(|edit| edit.folder_id == folder_id);
        let files = self.store.library.files_in_folder(folder_id);
        let children = self.store.library.children(folder_id);
        let active_folder = self
            .active_doc()
            .and_then(|doc| self.store.library.file_by_path(&doc.path))
            .is_some_and(|file| file.folders.contains(&folder_id));
        let label_color = if active_folder {
            sidebar_active_folder_color()
        } else {
            sidebar_label_color(self.dark_mode)
        };
        let chevron_color = sidebar_label_color(self.dark_mode).opacity(0.72);
        let folder_icon_color = sidebar_folder_icon_color();
        let row_id = SidebarRowId::Folder(folder_id);
        let focus = self.row_focus_handle(row_id.clone(), cx);
        let keyboard_focused =
            focus.contains_focused(window, cx) && window.last_input_was_keyboard();
        let ring = theme.ring;
        let key_row = row_id.clone();

        let mut rows = Vec::new();
        for file in files {
            rows.push(self.render_file_row(
                &file.path,
                Some(folder_id),
                duplicate_stems,
                window,
                cx,
            ));
        }
        for child in children {
            rows.push(self.render_folder(
                child.id,
                duplicate_stems,
                visited,
                depth + 1,
                window,
                cx,
            ));
        }

        let drop_hover = self.folder_drop_hover == Some(folder_id);
        let drop_allowed = self.dragging_folder.is_some_and(|dragged| {
            self.store
                .library
                .can_move_folder(dragged, Some(folder_id))
                .is_ok()
        });
        let drag_folder = DragFolder {
            id: folder_id,
            name: folder_name.clone().into(),
        };
        let show_actions = (self.hovered_folder == Some(folder_id) || keyboard_focused)
            && !editing
            && self.dragging_folder.is_none();

        let header = div()
            .id(("folder", folder_id))
            .relative()
            .flex()
            .items_center()
            .gap(crate::theme::chrome_metric(8.))
            .h(crate::theme::chrome_metric(TREE_ROW_BASE_HEIGHT))
            .px(crate::theme::chrome_metric(6.))
            .rounded(px(4.))
            .cursor_pointer()
            .text_size(crate::theme::chrome_text(13.))
            .text_color(label_color)
            .border_1()
            .border_color(hsla(0., 0., 0., 0.))
            .when(drop_hover, |this| {
                this.bg(if drop_allowed {
                    theme.primary.opacity(0.16)
                } else {
                    extra.error.opacity(0.16)
                })
                .border_color(if drop_allowed {
                    theme.primary
                } else {
                    extra.error
                })
            })
            .track_focus(&focus)
            .tab_index(0)
            .role(Role::TreeItem)
            .aria_label(folder_name.clone())
            .aria_expanded(expanded)
            .focus_visible(move |style| style.border_color(ring))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                this.handle_sidebar_row_key(key_row.clone(), event, window, cx)
            }))
            .hover(|style| style.bg(theme.list_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.expanded_folders.contains(&folder_id) {
                    this.expanded_folders.remove(&folder_id);
                } else {
                    this.expanded_folders.insert(folder_id);
                }
                cx.notify();
            }))
            .on_drag(drag_folder, {
                let view = cx.entity();
                move |drag: &DragFolder, position, _, cx| {
                    view.update(cx, |this, cx| {
                        this.dragging_folder = Some(drag.id);
                        cx.notify();
                    });
                    cx.new(|_| DragPreview {
                        name: drag.name.clone(),
                        offset: position,
                    })
                }
            })
            .on_drop(cx.listener(move |this, drag: &DragFile, _, cx| {
                this.add_to_folder(&drag.path, folder_id, cx)
            }))
            .on_drop(cx.listener(move |this, drag: &DragFolder, _, cx| {
                this.move_folder_to(drag.id, Some(folder_id), cx)
            }))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.handle_drop(paths.paths().to_vec(), Some(folder_id), window, cx);
            }))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DragFolder>, _, cx| {
                    let inside = event.bounds.contains(&event.event.position);
                    if inside {
                        if this.folder_drop_hover != Some(folder_id) {
                            this.folder_drop_hover = Some(folder_id);
                            this.root_drop_hover = false;
                            cx.notify();
                        }
                    } else if this.folder_drop_hover == Some(folder_id) {
                        this.folder_drop_hover = None;
                        cx.notify();
                    }
                }),
            )
            .on_hover(cx.listener(move |this, hovered, _, cx| {
                if *hovered {
                    this.hovered_folder = Some(folder_id);
                } else if this.hovered_folder == Some(folder_id) {
                    this.hovered_folder = None;
                }
                cx.notify();
            }))
            .child(
                Icon::new(if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .with_size(px(11.))
                .text_color(chevron_color),
            )
            .child(
                Icon::new(if expanded {
                    IconName::FolderOpen
                } else {
                    IconName::Folder
                })
                .with_size(px(15.))
                .text_color(folder_icon_color),
            )
            .child(if editing {
                div()
                    .id("inline-folder-input")
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        Input::new(&self.inline_input)
                            .w_full()
                            .with_size(Size::Small)
                            .bordered(true)
                            .focus_bordered(false)
                            .text_size(crate::theme::chrome_text(13.))
                            .h(crate::theme::chrome_metric(22.))
                            .rounded(px(4.))
                            .bg(theme.background)
                            .border_color(extra.outline_variant),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(folder_name)
                    .into_any_element()
            })
            .when(show_actions, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .right(px(4.))
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .px(px(3.))
                        .rounded(px(3.))
                        .bg(theme.list_hover)
                        .child(
                            icon_button(
                                cx,
                                ("rename-folder", folder_id),
                                IconName::Ellipsis,
                                "Rename Folder",
                                13.,
                                18.,
                                (extra.tab_icon, extra.toolbar_icon_hover),
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.start_rename(folder_id, window, cx);
                                    cx.stop_propagation();
                                },
                            )),
                        )
                        .child(
                            icon_button(
                                cx,
                                ("subfolder", folder_id),
                                IconName::Plus,
                                "New Subfolder",
                                13.,
                                18.,
                                (extra.tab_icon, extra.toolbar_icon_hover),
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.create_folder(Some(folder_id), window, cx);
                                    cx.stop_propagation();
                                },
                            )),
                        )
                        .child(
                            icon_button(
                                cx,
                                ("delete-folder", folder_id),
                                IconName::Close,
                                "Delete Folder",
                                12.,
                                18.,
                                (extra.tab_icon, extra.toolbar_icon_hover),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.pending_delete_folder = Some(folder_id);
                                    cx.notify();
                                    cx.stop_propagation();
                                },
                            )),
                        ),
                )
            });

        let mut container = div().flex().flex_col().gap(px(2.)).child(header);
        if expanded {
            container = container.child(
                div()
                    .ml(px(14.))
                    .pl(px(8.))
                    .border_l_1()
                    .border_color(extra.outline_variant.opacity(0.65))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(rows),
            );
        }
        container.into_any_element()
    }

    /// Returns the stable focus handle for a sidebar row, creating it the first
    /// time the row is rendered. Stale handles are pruned in `render_sidebar`.
    fn row_focus_handle(&self, row: SidebarRowId, cx: &Context<Self>) -> FocusHandle {
        self.sidebar_row_focus
            .borrow_mut()
            .entry(row)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    fn focus_sidebar_row(&self, row: &SidebarRowId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.sidebar_row_focus.borrow().get(row) {
            focus.focus(window, cx);
        }
    }

    fn handle_sidebar_row_key(
        &mut self,
        current: SidebarRowId,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A row action button is a descendant of the row; let it own its own
        // activation keys instead of also opening/toggling the row.
        let row_owns_focus = self
            .sidebar_row_focus
            .borrow()
            .get(&current)
            .is_some_and(|focus| window.focused(cx).as_ref() == Some(focus));
        if !row_owns_focus {
            return;
        }
        let rows = visible_sidebar_rows(&self.store.library, &self.expanded_folders);
        let Some(action) = sidebar_key_action(
            &rows,
            &self.store.library,
            &self.expanded_folders,
            &current,
            event.keystroke.key.as_str(),
        ) else {
            return;
        };
        match action {
            SidebarKeyAction::Focus(row) => self.focus_sidebar_row(&row, window, cx),
            SidebarKeyAction::Expand(folder_id) => {
                self.expanded_folders.insert(folder_id);
                cx.notify();
            }
            SidebarKeyAction::Collapse(folder_id) => {
                self.expanded_folders.remove(&folder_id);
                cx.notify();
            }
            SidebarKeyAction::Activate(SidebarRowId::Folder(folder_id)) => {
                if self.expanded_folders.contains(&folder_id) {
                    self.expanded_folders.remove(&folder_id);
                } else {
                    self.expanded_folders.insert(folder_id);
                }
                cx.notify();
            }
            SidebarKeyAction::Activate(SidebarRowId::File { path, .. }) => {
                self.open_path(path, window, cx);
            }
        }
        cx.stop_propagation();
    }
}

fn sidebar_label_color(dark: bool) -> Hsla {
    rgb(if dark { 0xa3a3a3 } else { 0x5f6368 }).into()
}

fn sidebar_active_folder_color() -> Hsla {
    rgb(0xa16207).into()
}

fn sidebar_folder_icon_color() -> Hsla {
    rgb(0x7c8fa3).into()
}

/// Per-file icon and color for the sidebar tree. Only Markdown files can enter
/// the library, so every file row uses the Markdown glyph; a path that slipped
/// past `is_markdown` falls back to the generic file icon.
fn file_icon(name: &str) -> (IconName, Hsla) {
    const BLUE: u32 = 0x4b8bf5;
    const GRAY: u32 = 0x8a8f98;

    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    match extension.as_str() {
        "md" | "markdown" | "mdown" | "mkd" => (IconName::FileText, rgb(BLUE).into()),
        _ => (IconName::File, rgb(GRAY).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{SidebarKeyAction, SidebarRowId, sidebar_key_action, visible_sidebar_rows};
    use crate::store::Library;
    use std::collections::HashSet;
    use std::path::PathBuf;

    struct Fixture {
        library: Library,
        alpha: u64,
        beta: u64,
        inbox: PathBuf,
        alpha_file: PathBuf,
        beta_file: PathBuf,
    }

    fn fixture() -> Fixture {
        let mut library = Library::default();
        let alpha = library.create_folder(None);
        library.rename_folder(alpha, "Alpha");
        let beta = library.create_folder(Some(alpha));
        library.rename_folder(beta, "Beta");

        let inbox = PathBuf::from("/tmp/inbox.md");
        let alpha_file = PathBuf::from("/tmp/alpha.md");
        let beta_file = PathBuf::from("/tmp/beta.md");
        library.ensure_file(&inbox);
        library.add_file_to_folder(&alpha_file, alpha);
        library.add_file_to_folder(&beta_file, beta);

        Fixture {
            library,
            alpha,
            beta,
            inbox,
            alpha_file,
            beta_file,
        }
    }

    fn file(path: &std::path::Path, folder: Option<u64>) -> SidebarRowId {
        SidebarRowId::File {
            path: path.to_path_buf(),
            folder,
        }
    }

    #[test]
    fn visible_rows_follow_the_rendered_tree_order() {
        let fixture = fixture();
        let expanded = HashSet::from([fixture.alpha, fixture.beta]);

        let rows = visible_sidebar_rows(&fixture.library, &expanded);

        assert_eq!(
            rows,
            vec![
                file(&fixture.inbox, None),
                SidebarRowId::Folder(fixture.alpha),
                file(&fixture.alpha_file, Some(fixture.alpha)),
                SidebarRowId::Folder(fixture.beta),
                file(&fixture.beta_file, Some(fixture.beta)),
            ]
        );
    }

    #[test]
    fn collapsed_folders_hide_their_subtree() {
        let fixture = fixture();
        let rows = visible_sidebar_rows(&fixture.library, &HashSet::new());

        assert_eq!(
            rows,
            vec![
                file(&fixture.inbox, None),
                SidebarRowId::Folder(fixture.alpha),
            ]
        );
    }

    #[test]
    fn arrows_traverse_rows_and_respect_the_ends() {
        let fixture = fixture();
        let expanded = HashSet::from([fixture.alpha, fixture.beta]);
        let rows = visible_sidebar_rows(&fixture.library, &expanded);

        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &expanded,
                &file(&fixture.inbox, None),
                "down",
            ),
            Some(SidebarKeyAction::Focus(SidebarRowId::Folder(fixture.alpha)))
        );
        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &expanded,
                &SidebarRowId::Folder(fixture.beta),
                "up",
            ),
            Some(SidebarKeyAction::Focus(file(
                &fixture.alpha_file,
                Some(fixture.alpha)
            )))
        );
        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &expanded,
                &file(&fixture.inbox, None),
                "up",
            ),
            None
        );
        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &expanded,
                &file(&fixture.beta_file, Some(fixture.beta)),
                "down",
            ),
            None
        );
    }

    #[test]
    fn left_and_right_collapse_expand_and_move_between_levels() {
        let fixture = fixture();
        let expanded = HashSet::from([fixture.alpha]);
        let rows = visible_sidebar_rows(&fixture.library, &expanded);

        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &expanded,
                &SidebarRowId::Folder(fixture.alpha),
                "right",
            ),
            Some(SidebarKeyAction::Focus(file(
                &fixture.alpha_file,
                Some(fixture.alpha)
            )))
        );
        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &expanded,
                &SidebarRowId::Folder(fixture.alpha),
                "left",
            ),
            Some(SidebarKeyAction::Collapse(fixture.alpha))
        );
        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &expanded,
                &file(&fixture.alpha_file, Some(fixture.alpha)),
                "left",
            ),
            Some(SidebarKeyAction::Focus(SidebarRowId::Folder(fixture.alpha)))
        );
        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &expanded,
                &SidebarRowId::Folder(fixture.beta),
                "left",
            ),
            Some(SidebarKeyAction::Focus(SidebarRowId::Folder(fixture.alpha)))
        );
    }

    #[test]
    fn right_expands_a_collapsed_folder_and_enter_activates() {
        let fixture = fixture();
        let expanded = HashSet::new();
        let rows = visible_sidebar_rows(&fixture.library, &expanded);

        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &expanded,
                &SidebarRowId::Folder(fixture.alpha),
                "right",
            ),
            Some(SidebarKeyAction::Expand(fixture.alpha))
        );
        assert_eq!(
            sidebar_key_action(
                &rows,
                &fixture.library,
                &HashSet::new(),
                &file(&fixture.inbox, None),
                "enter",
            ),
            Some(SidebarKeyAction::Activate(file(&fixture.inbox, None)))
        );
    }

    #[test]
    fn right_on_an_expanded_empty_folder_does_not_jump_to_a_sibling() {
        let mut library = Library::default();
        let empty = library.create_folder(None);
        let sibling = library.create_folder(None);
        let expanded = HashSet::from([empty]);
        let rows = visible_sidebar_rows(&library, &expanded);

        assert_eq!(
            rows,
            vec![SidebarRowId::Folder(empty), SidebarRowId::Folder(sibling),]
        );
        assert_eq!(
            sidebar_key_action(
                &rows,
                &library,
                &expanded,
                &SidebarRowId::Folder(empty),
                "right",
            ),
            None
        );
    }
}
