//! macOS print and PDF export bridge.
//!
//! Both entry points take the self-contained HTML produced by
//! [`crate::export::render_html`]. They must be called on the main thread;
//! the app renders the HTML on a background executor and only hops back to
//! the foreground for the AppKit work.

#[cfg(not(target_os = "macos"))]
use std::path::Path;

#[cfg(target_os = "macos")]
mod mac;

#[cfg(target_os = "macos")]
pub use mac::{export_pdf, print_document};

/// Render `html` to a PDF at `path`, replacing any existing file.
#[cfg(not(target_os = "macos"))]
pub fn export_pdf(_html: &str, _path: &Path) -> Result<(), String> {
    Err("PDF export is only available on macOS.".to_string())
}

/// Open the system print panel for `html`.
#[cfg(not(target_os = "macos"))]
pub fn print_document(_html: &str) -> Result<(), String> {
    Err("Printing is only available on macOS.".to_string())
}
