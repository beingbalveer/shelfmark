use std::path::PathBuf;

use crate::app::{
    CloseTab, EditCopy, EditCut, EditPaste, EditRedo, EditSelectAll, EditUndo, HideApp, HideOthers,
    MinimizeWindow, NewFile, NextTab, OpenFile, OpenRecent, OpenRecentClear, PreviousTab, QuitApp,
    ReportIssue, SaveAs, SaveFile, ShowAbout, ShowAll, ShowDocumentation, ShowKeyboardShortcuts,
    ShowSettings, ShowSwitcher, SwitchToTab, ToggleMode, ToggleSidebar, ToggleTheme, ZoomWindow,
};
use crate::store::recent_label;
use gpui_kit::*;

/// Everything the menu bar needs from the running app. The menu is rebuilt
/// whenever this changes so items and their enabled state stay truthful.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuState {
    /// Newest first; missing paths are already filtered out.
    pub recent: Vec<PathBuf>,
    pub has_document: bool,
    /// Whether the active tab has a live editor for the Edit items.
    pub editing: bool,
    pub tab_count: usize,
}

pub fn install(cx: &mut App, state: &MenuState) {
    let tab_items = (0..9.min(state.tab_count))
        .map(|index| MenuItem::action(format!("Tab {}", index + 1), SwitchToTab { index }))
        .collect::<Vec<_>>();

    let mut recent_items = Vec::new();
    if state.recent.is_empty() {
        recent_items.push(MenuItem::action("No Recent Documents", NoAction).disabled(true));
    } else {
        for path in &state.recent {
            let duplicate = state
                .recent
                .iter()
                .filter(|other| other.file_name() == path.file_name())
                .count()
                > 1;
            recent_items.push(MenuItem::action(
                recent_label(path, duplicate),
                OpenRecent { path: path.clone() },
            ));
        }
        recent_items.push(MenuItem::separator());
        recent_items.push(MenuItem::action("Clear Menu", OpenRecentClear));
    }

    let edit_disabled = !state.editing;
    let menus = vec![
        Menu::new("Shelfmark").items(vec![
            MenuItem::action("About Shelfmark", ShowAbout),
            MenuItem::separator(),
            MenuItem::action("Settings…", ShowSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide Shelfmark", HideApp),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit Shelfmark", QuitApp),
        ]),
        Menu::new("File").items(vec![
            MenuItem::action("New", NewFile),
            MenuItem::action("Open…", OpenFile),
            MenuItem::submenu(Menu::new("Open Recent").items(recent_items)),
            MenuItem::separator(),
            MenuItem::action("Save", SaveFile).disabled(!state.has_document),
            MenuItem::action("Save As…", SaveAs).disabled(!state.has_document),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab).disabled(!state.has_document),
        ]),
        Menu::new("Edit").items(vec![
            MenuItem::os_action("Undo", EditUndo, OsAction::Undo).disabled(edit_disabled),
            MenuItem::os_action("Redo", EditRedo, OsAction::Redo).disabled(edit_disabled),
            MenuItem::separator(),
            MenuItem::os_action("Cut", EditCut, OsAction::Cut).disabled(edit_disabled),
            MenuItem::os_action("Copy", EditCopy, OsAction::Copy).disabled(edit_disabled),
            MenuItem::os_action("Paste", EditPaste, OsAction::Paste).disabled(edit_disabled),
            MenuItem::os_action("Select All", EditSelectAll, OsAction::SelectAll)
                .disabled(edit_disabled),
        ]),
        Menu::new("View").items(vec![
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::action("Toggle Preview / Edit", ToggleMode).disabled(!state.has_document),
            MenuItem::action("Toggle Theme", ToggleTheme),
        ]),
        Menu::new("Navigate").items(vec![
            MenuItem::action("Quick Switcher…", ShowSwitcher),
            MenuItem::separator(),
            MenuItem::action("Next Tab", NextTab).disabled(state.tab_count < 2),
            MenuItem::action("Previous Tab", PreviousTab).disabled(state.tab_count < 2),
            MenuItem::submenu(Menu::new("Go to Tab").items(tab_items))
                .disabled(state.tab_count == 0),
        ]),
        Menu::new("Window").items(vec![
            MenuItem::action("Minimize", MinimizeWindow),
            MenuItem::action("Zoom", ZoomWindow),
        ]),
        Menu::new("Help").items(vec![
            MenuItem::action("Shelfmark Documentation", ShowDocumentation),
            MenuItem::action("Keyboard Shortcuts", ShowKeyboardShortcuts),
            MenuItem::separator(),
            MenuItem::action("Report an Issue", ReportIssue),
        ]),
    ];

    cx.set_menus(menus);
}
