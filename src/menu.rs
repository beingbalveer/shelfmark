use std::path::PathBuf;

use crate::app::{
    AddFolder, CloseOtherTabs, CloseTab, CloseTabsToTheRight, DecreaseFontSize, EditCopy, EditCut,
    EditPaste, EditRedo, EditSelectAll, EditUndo, ExportPdf, FindNext, FindPrevious, HideApp,
    HideOthers, IncreaseFontSize, MinimizeWindow, NewFile, NextTab, OpenFile, OpenLogs, OpenRecent,
    OpenRecentClear, PreviousTab, PrintDocument, QuitApp, ReopenClosedTab, ReportIssue,
    ResetFontSize, SaveAs, SaveFile, ShowAbout, ShowAll, ShowDocumentation, ShowFind,
    ShowKeyboardShortcuts, ShowOutline, ShowSettings, ShowSwitcher, SwitchToTab, ToggleMode,
    ToggleSidebar, ToggleTheme, ZoomWindow,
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
    cx.set_menus(menus(state));
}

fn menus(state: &MenuState) -> Vec<Menu> {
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
            MenuItem::action("Add Folder…", AddFolder),
            MenuItem::submenu(Menu::new("Open Recent").items(recent_items)),
            MenuItem::separator(),
            MenuItem::action("Save", SaveFile).disabled(!state.has_document),
            MenuItem::action("Save As…", SaveAs).disabled(!state.has_document),
            MenuItem::action("Export as PDF…", ExportPdf).disabled(!state.has_document),
            MenuItem::action("Print…", PrintDocument).disabled(!state.has_document),
            MenuItem::action("Reopen Closed Tab", ReopenClosedTab),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab).disabled(!state.has_document),
            MenuItem::action("Close Other Tabs", CloseOtherTabs { index: None })
                .disabled(!state.has_document),
            MenuItem::action(
                "Close Tabs to the Right",
                CloseTabsToTheRight { index: None },
            )
            .disabled(!state.has_document),
        ]),
        // The standard input actions are dispatched to the focused element,
        // where the editor registers handlers for them. Do not add an
        // app-level catch-all for these: it would swallow the event before it
        // reaches the editor.
        Menu::new("Edit").items(vec![
            MenuItem::os_action("Undo", EditUndo, OsAction::Undo).disabled(edit_disabled),
            MenuItem::os_action("Redo", EditRedo, OsAction::Redo).disabled(edit_disabled),
            MenuItem::separator(),
            MenuItem::os_action("Cut", EditCut, OsAction::Cut).disabled(edit_disabled),
            MenuItem::os_action("Copy", EditCopy, OsAction::Copy).disabled(edit_disabled),
            MenuItem::os_action("Paste", EditPaste, OsAction::Paste).disabled(edit_disabled),
            MenuItem::os_action("Select All", EditSelectAll, OsAction::SelectAll)
                .disabled(edit_disabled),
            MenuItem::separator(),
            MenuItem::action("Find…", ShowFind),
            MenuItem::action("Find Next", FindNext),
            MenuItem::action("Find Previous", FindPrevious),
        ]),
        Menu::new("View").items(vec![
            MenuItem::action("Increase Reading Size", IncreaseFontSize),
            MenuItem::action("Decrease Reading Size", DecreaseFontSize),
            MenuItem::action("Reset Reading Size", ResetFontSize),
            MenuItem::separator(),
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::action("Toggle Preview / Edit", ToggleMode).disabled(!state.has_document),
            MenuItem::action("Outline", ShowOutline),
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
            MenuItem::action("Open Logs", OpenLogs),
            MenuItem::separator(),
            MenuItem::action("Report an Issue", ReportIssue),
        ]),
    ];
    menus
}

#[cfg(test)]
mod tests {
    use crate::app::{
        EditCopy, EditCut, EditPaste, EditRedo, EditSelectAll, EditUndo, FindNext, FindPrevious,
        ShowFind,
    };
    use gpui_kit::{Action, MenuItem};

    fn edit_menu_actions() -> Vec<Box<dyn Action>> {
        super::menus(&super::MenuState::default())
            .into_iter()
            .find(|menu| menu.name == "Edit")
            .expect("Edit menu is installed")
            .items
            .into_iter()
            .filter_map(|item| match item {
                MenuItem::Action { action, .. } => Some(action),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn edit_menu_dispatches_standard_input_actions() {
        let expected: [Box<dyn Action>; 9] = [
            Box::new(EditUndo),
            Box::new(EditRedo),
            Box::new(EditCut),
            Box::new(EditCopy),
            Box::new(EditPaste),
            Box::new(EditSelectAll),
            Box::new(ShowFind),
            Box::new(FindNext),
            Box::new(FindPrevious),
        ];
        let actual = edit_menu_actions();

        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(expected.iter()) {
            assert!(
                actual.partial_eq(expected.as_ref()),
                "unexpected Edit action: {}",
                actual.name()
            );
        }
    }
}
