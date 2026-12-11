use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use super::*;
use gpui_kit::base::{HandleEdge, ResizeHandleContext, ResizeHandleState};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{
    ActiveTheme, Icon, IconName, InteractiveElementExt, Sizable, Size, StyledExt,
};
use gpui_kit::prelude::FluentBuilder;

const SIDEBAR_RESIZE_HANDLE_WIDTH: f32 = 5.0;
const TREE_ROW_HEIGHT: f32 = 28.0;
const FILE_ROW_HEIGHT: f32 = 28.0;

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

struct DragPreview {
    name: SharedString,
    offset: Point<Pixels>,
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
                .text_size(px(12.))
                .text_color(theme.foreground)
                .child(self.name.clone()),
        )
    }
}

impl Shelfmark {
    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);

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
            .map(|file| self.render_file_row(&file.path, None, &duplicate_stems, cx))
            .collect();

        let mut folder_rows = Vec::new();
        for folder in self.store.library.root_folders() {
            folder_rows.push(self.render_folder(folder.id, &duplicate_stems, cx));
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
                                    .text_size(px(11.))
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
                                        .text_size(px(12.))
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
            .map(|doc| doc.path == path)
            .unwrap_or(false);
        let (file_icon_name, icon_color) = file_icon(file_name);
        let label_color = sidebar_label_color(self.dark_mode);

        let row =
            div()
                .id(format!("file-{scope}-{}", path.display()))
                .relative()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(FILE_ROW_HEIGHT))
                .px(px(6.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(label_color)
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
                    folder_id.is_some() && self.hovered_file.as_ref() == Some(&path),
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
                                    div()
                                        .id(format!("remove-file-{scope}-{}", path.display()))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(18.))
                                        .rounded(px(3.))
                                        .hover(|style| style.bg(extra.surface_container))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_from_folder(&path, folder_id, cx);
                                            cx.stop_propagation();
                                        }))
                                        .child(Icon::new(IconName::Close).with_size(px(12.))),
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
        cx: &mut Context<Self>,
    ) -> AnyElement {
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

        let mut rows = Vec::new();
        for file in files {
            rows.push(self.render_file_row(&file.path, Some(folder_id), duplicate_stems, cx));
        }
        for child in children {
            rows.push(self.render_folder(child.id, duplicate_stems, cx));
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

        let header = div()
            .id(("folder", folder_id))
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(TREE_ROW_HEIGHT))
            .px(px(6.))
            .rounded(px(4.))
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(label_color)
            .when(drop_hover, |this| {
                this.bg(if drop_allowed {
                    theme.primary.opacity(0.16)
                } else {
                    extra.error.opacity(0.16)
                })
                .border_1()
                .border_color(if drop_allowed {
                    theme.primary
                } else {
                    extra.error
                })
            })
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
                            .text_size(px(13.))
                            .h(px(22.))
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
            .when(
                self.hovered_folder == Some(folder_id)
                    && !editing
                    && self.dragging_folder.is_none(),
                |this| {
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
                                div()
                                    .id(("rename-folder", folder_id))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(18.))
                                    .rounded(px(3.))
                                    .hover(|style| style.bg(extra.surface_container))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_rename(folder_id, window, cx);
                                        cx.stop_propagation();
                                    }))
                                    .child(Icon::new(IconName::Ellipsis).with_size(px(13.))),
                            )
                            .child(
                                div()
                                    .id(("subfolder", folder_id))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(18.))
                                    .rounded(px(3.))
                                    .hover(|style| style.bg(extra.surface_container))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.create_folder(Some(folder_id), window, cx);
                                        cx.stop_propagation();
                                    }))
                                    .child(Icon::new(IconName::Plus).with_size(px(13.))),
                            )
                            .child(
                                div()
                                    .id(("delete-folder", folder_id))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(18.))
                                    .rounded(px(3.))
                                    .hover(|style| style.bg(extra.surface_container))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.pending_delete_folder = Some(folder_id);
                                        cx.notify();
                                        cx.stop_propagation();
                                    }))
                                    .child(Icon::new(IconName::Close).with_size(px(12.))),
                            ),
                    )
                },
            );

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

/// Per-file icon and color for the sidebar tree. Uses only the 106 bundled
/// component icons; the requested Sparkles/Key/Lock/Braces/FileCode/FileImage
/// glyphs are not in that set, so the closest available icons stand in.
fn file_icon(name: &str) -> (IconName, Hsla) {
    const BLUE: u32 = 0x4b8bf5;
    const AMBER: u32 = 0xd19a00;
    const GREEN: u32 = 0x2f9e6b;
    const ORANGE: u32 = 0xe0873d;
    const PURPLE: u32 = 0xa074c4;
    const GRAY: u32 = 0x8a8f98;

    let lower = name.to_ascii_lowercase();
    let extension = Path::new(&lower)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let blue = rgb(BLUE).into();
    let amber = rgb(AMBER).into();
    let green = rgb(GREEN).into();

    if lower == "gemini.md" {
        return (IconName::Asterisk, blue);
    }
    if lower == ".env" || lower.starts_with(".env.") {
        return (IconName::Settings2, amber);
    }

    match extension {
        "md" | "markdown" | "mdown" | "mkd" => (IconName::FileText, blue),
        "pem" => (IconName::File, green),
        "lock" => (IconName::CircleCheck, green),
        "json" => (IconName::FileText, amber),
        "toml" | "yaml" | "yml" => (IconName::Settings2, green),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "tiff" | "tif" | "ico"
        | "heic" | "avif" => (IconName::GalleryVerticalEnd, rgb(PURPLE).into()),
        "rs" | "swift" | "py" | "js" | "jsx" | "ts" | "tsx" | "go" | "c" | "h" | "cc" | "cpp"
        | "hpp" | "java" | "kt" | "kts" | "rb" | "php" | "sh" | "bash" | "zsh" | "fish" | "lua"
        | "sql" | "html" | "css" | "scss" | "sass" | "vue" | "svelte" | "dart" | "ex" | "exs"
        | "erl" | "hs" | "ml" | "scala" | "clj" | "cs" | "fs" | "vb" | "pl" | "r" | "jl"
        | "zig" | "nim" | "v" | "asm" | "s" => (IconName::SquareTerminal, rgb(ORANGE).into()),
        _ => (IconName::File, rgb(GRAY).into()),
    }
}
