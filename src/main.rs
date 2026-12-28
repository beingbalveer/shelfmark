mod app;
mod export;
mod find;
mod instance;
mod logo;
mod markdown;
mod menu;
mod platform;
mod print;
mod theme;
mod watcher;
mod window;

pub use shelfmark::{fuzzy, import, links, logging, store, switcher};

use app::{
    CloseTab, DecreaseFontSize, Dismiss, EditCopy, EditCut, EditPaste, EditRedo, EditSelectAll,
    EditUndo, ExportPdf, FindNext, FindPrevious, HideApp, HideOthers, IncreaseFontSize,
    MinimizeWindow, NewFile, NextResult, NextTab, OpenFile, OutlineActivate, OutlineNext,
    OutlinePrevious, PrevResult, PreviousTab, PrintDocument, QuitApp, ReopenClosedTab,
    ResetFontSize, SaveAs, SaveFile, Shelfmark, ShowFind, ShowOutline, ShowSettings, ShowSwitcher,
    SwitchToTab, ToggleMode, ToggleSidebar, ToggleTheme,
};
use gpui_kit::component::TitleBar;
use gpui_kit::*;

fn main() {
    // Install the panic hook and open the log before anything can fail.
    logging::init();

    // Two copies would each hold their own library and save `library.json`
    // last-wins, so a second copy must never reach the store. Hold the guard
    // for the whole run: `app.run` does not return until the app quits.
    let _instance_lock = acquire_instance_lock();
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
        theme::apply(
            cx,
            dark,
            store::clamp_font_size(store.settings.font_size),
            store.settings.ui_scale,
        );

        cx.bind_keys([
            // Register ⌘+ first so the native View menu displays ⌘+. macOS
            // reports shift+= as either "+" or "=", so both aliases are bound.
            KeyBinding::new("cmd-+", IncreaseFontSize, None),
            KeyBinding::new("cmd-shift-=", IncreaseFontSize, None),
            KeyBinding::new("cmd-=", IncreaseFontSize, None),
            KeyBinding::new("cmd--", DecreaseFontSize, None),
            KeyBinding::new("cmd-0", ResetFontSize, None),
            KeyBinding::new("cmd-o", OpenFile, None),
            KeyBinding::new("cmd-n", NewFile, None),
            KeyBinding::new("cmd-p", PrintDocument, None),
            KeyBinding::new("cmd-shift-e", ExportPdf, None),
            KeyBinding::new("cmd-k", ShowSwitcher, None),
            KeyBinding::new("cmd-e", ToggleMode, None),
            KeyBinding::new("cmd-f", ShowFind, None),
            KeyBinding::new("cmd-g", FindNext, None),
            KeyBinding::new("cmd-shift-g", FindPrevious, None),
            KeyBinding::new("cmd-shift-o", ShowOutline, None),
            KeyBinding::new("cmd-s", SaveFile, None),
            KeyBinding::new("cmd-shift-s", SaveAs, None),
            KeyBinding::new("cmd-w", CloseTab, None),
            KeyBinding::new("cmd-z", EditUndo, None),
            KeyBinding::new("cmd-shift-z", EditRedo, None),
            KeyBinding::new("cmd-x", EditCut, None),
            KeyBinding::new("cmd-c", EditCopy, None),
            KeyBinding::new("cmd-v", EditPaste, None),
            KeyBinding::new("cmd-a", EditSelectAll, None),
            KeyBinding::new("cmd-shift-t", ReopenClosedTab, None),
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

        menu::install(cx, &menu::MenuState::default());

        let window_bounds = store
            .session
            .window
            .and_then(|rect| {
                // GPUI window bounds and display visible bounds are both
                // screen-local, top-left coordinates, so the stored frame can
                // be compared with the primary screen's usable area directly.
                let visible = cx.primary_display()?.visible_bounds();
                let frame = store::WindowRect {
                    x: visible.origin.x.into(),
                    y: visible.origin.y.into(),
                    width: visible.size.width.into(),
                    height: visible.size.height.into(),
                };
                let rect = window::clamp_window_rect(rect, std::slice::from_ref(&frame));
                Some(WindowBounds::Windowed(Bounds::new(
                    point(px(rect.x), px(rect.y)),
                    size(px(rect.width), px(rect.height)),
                )))
            })
            .unwrap_or_else(|| {
                WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(window::DEFAULT_WIDTH), px(window::DEFAULT_HEIGHT)),
                    cx,
                ))
            });

        let mut window_options = TitleBar::window_options();
        window_options.window_bounds = Some(window_bounds);
        window_options.window_min_size = Some(size(px(window::MIN_WIDTH), px(window::MIN_HEIGHT)));
        if let Some(titlebar) = window_options.titlebar.as_mut() {
            titlebar.traffic_light_position = Some(point(px(14.), px(13.)));
        }

        let open_task = open_window(window_options, cx, |window, cx| {
            cx.new(|cx| Shelfmark::new(window, cx))
        });
        cx.spawn(async move |cx| {
            let (handle, view) = match open_task.await {
                Ok(opened) => opened,
                Err(error) => panic!("failed to open Shelfmark window: {error}"),
            };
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
                    let _ = store.save_session();

                    if platform::has_unsaved() {
                        platform::request_quit();
                        false
                    } else {
                        true
                    }
                });
            });
        })
        .detach();

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}

/// Become the one copy of Shelfmark that may open the store.
///
/// `None` means the lock file could not be created or locked (for example an
/// unwritable data directory). Launch continues because the store already
/// tolerates failed writes, and refusing to start would be worse than the
/// race the lock avoids.
fn acquire_instance_lock() -> Option<instance::InstanceLock> {
    let path = store::data_dir().join("instance.lock");
    match instance::InstanceLock::try_acquire(&path) {
        Ok(Some(lock)) => Some(lock),
        Ok(None) => {
            eprintln!("shelfmark: already running; only one copy can use the library");
            report_already_running();
            std::process::exit(0);
        }
        Err(error) => {
            eprintln!(
                "shelfmark: could not take instance lock at {}: {error}",
                path.display()
            );
            None
        }
    }
}

/// A second launch must say why it is quitting instead of silently doing
/// nothing. `rfd`'s macOS alert works before the app's run loop starts, so it
/// can be shown before `app.run`.
fn report_already_running() {
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Info)
        .set_title("Shelfmark is already running")
        .set_description(
            "Only one copy of Shelfmark can use the library at a time. \
             Switch to the running window instead.",
        )
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}
