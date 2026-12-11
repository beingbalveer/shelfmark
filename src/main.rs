mod app;
mod find;
mod fuzzy;
mod logo;
mod markdown;
mod menu;
mod platform;
mod store;
mod theme;

use app::{
    CloseTab, Dismiss, FindNext, FindPrevious, HideApp, HideOthers, MinimizeWindow, NextResult,
    NextTab, OpenFile, OutlineActivate, OutlineNext, OutlinePrevious, PrevResult, PreviousTab,
    QuitApp, SaveFile, Shelfmark, ShowFind, ShowOutline, ShowSettings, ShowSwitcher, SwitchToTab,
    ToggleMode, ToggleSidebar, ToggleTheme,
};
use gpui_kit::component::TitleBar;
use gpui_kit::*;

fn main() {
    let app = application().with_assets(assets::Assets);
    app.on_open_urls(platform::enqueue_open_urls);
    app.run(|cx| {
        // A bare `cargo run` has no bundle, so install the Dock icon at
        // runtime before the window appears. `app.run` executes on the main
        // thread, which AppKit requires for this call.
        platform::install_app_icon();
        init(cx);

        let store = store::Store::load();
        let dark = match store.settings.theme {
            store::ThemePreference::Light => false,
            store::ThemePreference::Dark => true,
            store::ThemePreference::System => matches!(
                cx.window_appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        theme::apply(cx, dark, store.settings.font_size.clamp(13.0, 20.0));

        cx.bind_keys([
            KeyBinding::new("cmd-o", OpenFile, None),
            KeyBinding::new("cmd-p", ShowSwitcher, None),
            KeyBinding::new("cmd-k", ShowSwitcher, None),
            KeyBinding::new("cmd-e", ToggleMode, None),
            KeyBinding::new("cmd-f", ShowFind, None),
            KeyBinding::new("cmd-g", FindNext, None),
            KeyBinding::new("cmd-shift-g", FindPrevious, None),
            KeyBinding::new("cmd-shift-o", ShowOutline, None),
            KeyBinding::new("cmd-s", SaveFile, None),
            KeyBinding::new("cmd-w", CloseTab, None),
            KeyBinding::new("cmd-]", NextTab, None),
            KeyBinding::new("cmd-[", PreviousTab, None),
            KeyBinding::new("ctrl-n", NextResult, None),
            KeyBinding::new("ctrl-p", PrevResult, None),
            KeyBinding::new("down", NextResult, Some("QuickSwitcher")),
            KeyBinding::new("up", PrevResult, Some("QuickSwitcher")),
            KeyBinding::new("down", OutlineNext, Some("Outline")),
            KeyBinding::new("up", OutlinePrevious, Some("Outline")),
            KeyBinding::new("enter", OutlineActivate, Some("Outline")),
            KeyBinding::new("cmd-shift-l", ToggleTheme, None),
            KeyBinding::new("cmd-,", ShowSettings, None),
            KeyBinding::new("cmd-\\", ToggleSidebar, None),
            KeyBinding::new("cmd-h", HideApp, None),
            KeyBinding::new("cmd-alt-h", HideOthers, None),
            KeyBinding::new("cmd-m", MinimizeWindow, None),
            KeyBinding::new("cmd-1", SwitchToTab { index: 0 }, None),
            KeyBinding::new("cmd-2", SwitchToTab { index: 1 }, None),
            KeyBinding::new("cmd-3", SwitchToTab { index: 2 }, None),
            KeyBinding::new("cmd-4", SwitchToTab { index: 3 }, None),
            KeyBinding::new("cmd-5", SwitchToTab { index: 4 }, None),
            KeyBinding::new("cmd-6", SwitchToTab { index: 5 }, None),
            KeyBinding::new("cmd-7", SwitchToTab { index: 6 }, None),
            KeyBinding::new("cmd-8", SwitchToTab { index: 7 }, None),
            KeyBinding::new("cmd-9", SwitchToTab { index: 8 }, None),
            KeyBinding::new("escape", Dismiss, None),
            KeyBinding::new("cmd-q", QuitApp, None),
        ]);

        menu::install(cx);

        let window_bounds = store
            .session
            .window
            .map(|rect| {
                WindowBounds::Windowed(Bounds::new(
                    point(px(rect.x), px(rect.y)),
                    size(px(rect.width), px(rect.height)),
                ))
            })
            .unwrap_or_else(|| {
                WindowBounds::Windowed(Bounds::centered(None, size(px(1180.), px(800.)), cx))
            });

        let mut window_options = TitleBar::window_options();
        window_options.window_bounds = Some(window_bounds);
        window_options.window_min_size = Some(size(px(900.), px(600.)));
        if let Some(titlebar) = window_options.titlebar.as_mut() {
            titlebar.traffic_light_position = Some(point(px(14.), px(13.)));
        }

        let (handle, view) = open_window(window_options, cx, |window, cx| {
            cx.new(|cx| Shelfmark::new(window, cx))
        })
        .expect("failed to open Shelfmark window");

        let view_handle = view.clone();
        let _ = handle.update(cx, |_, window, cx| {
            window.on_window_should_close(cx, move |window, cx| {
                // Persist any queued tab/session change before the window goes away.
                view_handle.update(cx, |view, _| view.flush_session());
                let bounds = window.bounds();
                let mut store = store::Store::load();
                store.session.window = Some(store::WindowRect {
                    x: bounds.origin.x.into(),
                    y: bounds.origin.y.into(),
                    width: bounds.size.width.into(),
                    height: bounds.size.height.into(),
                });
                store.save_session();

                if platform::has_unsaved() {
                    platform::request_quit();
                    false
                } else {
                    true
                }
            });
        });

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}
