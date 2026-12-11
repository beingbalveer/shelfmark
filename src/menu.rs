use crate::app::{
    AddFolder, CloseTab, HideApp, HideOthers, MinimizeWindow, NextTab, OpenFile, OpenLogs,
    PreviousTab, QuitApp, SaveFile, ShowAll, ShowSettings, ShowSwitcher, SwitchToTab, ToggleMode,
    ToggleSidebar, ToggleTheme, ZoomWindow,
};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::*;

pub fn install(cx: &mut App) {
    cx.set_menus(menus());
}

fn menus() -> Vec<Menu> {
    let tab_items = (0..9)
        .map(|index| MenuItem::action(format!("Tab {}", index + 1), SwitchToTab { index }))
        .collect::<Vec<_>>();

    let menus = vec![
        Menu::new("Shelfmark").items(vec![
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
            MenuItem::action("Open…", OpenFile),
            MenuItem::action("Add Folder…", AddFolder),
            MenuItem::separator(),
            MenuItem::action("Save", SaveFile),
            MenuItem::action("Close Tab", CloseTab),
        ]),
        // The standard input actions are dispatched to the focused element,
        // where the editor registers handlers for them. Do not add an
        // app-level catch-all for these: it would swallow the event before it
        // reaches the editor.
        Menu::new("Edit").items(vec![
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items(vec![
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::action("Toggle Preview / Edit", ToggleMode),
            MenuItem::action("Toggle Theme", ToggleTheme),
        ]),
        Menu::new("Navigate").items(vec![
            MenuItem::action("Quick Switcher…", ShowSwitcher),
            MenuItem::separator(),
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PreviousTab),
            MenuItem::submenu(Menu::new("Go to Tab").items(tab_items)),
        ]),
        Menu::new("Window").items(vec![
            MenuItem::action("Minimize", MinimizeWindow),
            MenuItem::action("Zoom", ZoomWindow),
        ]),
        Menu::new("Help").items(vec![MenuItem::action("Open Logs", OpenLogs)]),
    ];
    menus
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    use gpui_kit::{Action, MenuItem};

    fn edit_menu_actions() -> Vec<Box<dyn Action>> {
        super::menus()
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
        let expected: [Box<dyn Action>; 6] = [
            Box::new(Undo),
            Box::new(Redo),
            Box::new(Cut),
            Box::new(Copy),
            Box::new(Paste),
            Box::new(SelectAll),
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
