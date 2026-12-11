use crate::app::{
    CloseOtherTabs, CloseTab, CloseTabsToTheRight, HideApp, HideOthers, MenuEdit, MinimizeWindow,
    NextTab, OpenFile, PreviousTab, QuitApp, ReopenClosedTab, SaveFile, ShowAll, ShowSettings,
    ShowSwitcher, SwitchToTab, ToggleMode, ToggleSidebar, ToggleTheme, ZoomWindow,
};
use gpui_kit::*;

pub fn install(cx: &mut App) {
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
            MenuItem::separator(),
            MenuItem::action("Save", SaveFile),
            MenuItem::action("Reopen Closed Tab", ReopenClosedTab),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab),
            MenuItem::action("Close Other Tabs", CloseOtherTabs { index: None }),
            MenuItem::action(
                "Close Tabs to the Right",
                CloseTabsToTheRight { index: None },
            ),
        ]),
        Menu::new("Edit").items(vec![
            MenuItem::os_action("Undo", MenuEdit, OsAction::Undo),
            MenuItem::os_action("Redo", MenuEdit, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", MenuEdit, OsAction::Cut),
            MenuItem::os_action("Copy", MenuEdit, OsAction::Copy),
            MenuItem::os_action("Paste", MenuEdit, OsAction::Paste),
            MenuItem::os_action("Select All", MenuEdit, OsAction::SelectAll),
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
    ];

    cx.set_menus(menus);
}
