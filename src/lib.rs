//! GPUI-free core of Shelfmark.
//!
//! The desktop binary lives in `main.rs`; everything that can be exercised
//! without a window — persistence, link resolution, fuzzy matching, switcher
//! ranking — lives here so integration tests can drive it directly.

pub mod fuzzy;
pub mod import;
pub mod links;
pub mod logging;
pub mod store;
pub mod switcher;
