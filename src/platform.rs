// cocoa 0.27 deprecates its AppKit bindings in favor of objc2, which this
// module still bridges through the existing objc 0.2 API.
#![allow(deprecated)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use async_channel::{Receiver, Sender};

/// Install the app icon on the shared `NSApplication` so a bare `cargo run`
/// (which has no `.app` bundle) still shows the Shelfmark logo in the Dock and
/// app switcher. Must be called on the main thread.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)] // objc 0.2's msg_send! probes `feature = "cargo-clippy"`.
pub fn install_app_icon() {
    use cocoa::appkit::{NSApplication, NSImage};
    use cocoa::base::nil;
    use cocoa::foundation::{NSAutoreleasePool, NSData};
    use objc::{msg_send, sel, sel_impl};

    const ICON_PNG: &[u8] = include_bytes!("../resources/AppIcon-1024.png");

    unsafe {
        let pool = NSAutoreleasePool::new(nil);
        let data = NSData::dataWithBytes_length_(
            nil,
            ICON_PNG.as_ptr() as *const std::ffi::c_void,
            ICON_PNG.len() as u64,
        );
        if data != nil {
            let image = NSImage::initWithData_(NSImage::alloc(nil), data);
            if image != nil {
                NSApplication::sharedApplication(nil).setApplicationIconImage_(image);
                let _: () = msg_send![image, release];
            }
        }
        let _: () = msg_send![pool, drain];
    }
}

#[cfg(not(target_os = "macos"))]
pub fn install_app_icon() {}

static OPEN_QUEUE: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
static LINK_QUEUE: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static UNSAVED: AtomicBool = AtomicBool::new(false);
static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Woken whenever a platform queue receives an item, so the app handles Finder
/// opens, links, and quit requests immediately instead of polling for them.
static WAKE: OnceLock<Sender<()>> = OnceLock::new();

/// Registers the app's wake receiver. Called once, when the window is created.
pub fn wake_receiver() -> Receiver<()> {
    let (sender, receiver) = async_channel::unbounded();
    let _ = WAKE.set(sender);
    receiver
}

fn wake() {
    if let Some(sender) = WAKE.get() {
        let _ = sender.try_send(());
    }
}

fn open_queue() -> &'static Mutex<Vec<PathBuf>> {
    OPEN_QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

/// Called by GPUI's native `application:openURLs:` handler. This covers
/// Finder double-click, Finder "Open With", and `open -a` both on launch and
/// while the app is already running.
pub fn enqueue_open_urls(urls: Vec<String>) {
    let mut queue = open_queue()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for value in urls {
        let Ok(url) = url::Url::parse(&value) else {
            continue;
        };
        if let Ok(path) = url.to_file_path() {
            queue.push(path);
        }
    }
    drop(queue);
    wake();
}

pub fn enqueue_link(link: String) {
    LINK_QUEUE
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(link);
    wake();
}

pub fn drain_links() -> Vec<String> {
    let Some(queue) = LINK_QUEUE.get() else {
        return Vec::new();
    };
    let mut queue = queue
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    std::mem::take(&mut *queue)
}

pub fn drain_open_paths() -> Vec<PathBuf> {
    let mut queue = open_queue()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    std::mem::take(&mut *queue)
}

pub fn set_unsaved(value: bool) {
    UNSAVED.store(value, Ordering::Relaxed);
}

pub fn has_unsaved() -> bool {
    UNSAVED.load(Ordering::Relaxed)
}

pub fn request_quit() {
    QUIT_REQUESTED.store(true, Ordering::Relaxed);
    wake();
}

pub fn take_quit_request() -> bool {
    QUIT_REQUESTED.swap(false, Ordering::Relaxed)
}
