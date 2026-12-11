//! Integration tests for the GPUI-free core of Shelfmark.
//!
//! Everything here runs against temp directories and the public `shelfmark`
//! API; nothing touches the user's real data directory or the network.

mod library;
mod links;
mod persistence;
mod switcher;
