//! Quick Switcher ranking and naming rules.
//!
//! The UI gathers candidates (`docs` first, then the library); this module owns
//! the deterministic ordering and the duplicate-stem naming, so both can be
//! tested without a window.

use std::path::{Path, PathBuf};

use crate::fuzzy;

/// Maximum number of rows the switcher shows.
pub const MAX_RESULTS: usize = 20;

/// A single Quick Switcher row.
#[derive(Clone, Debug)]
pub struct SwitcherItem {
    pub path: PathBuf,
    pub title: String,
    pub detail: String,
    pub badges: Vec<String>,
    pub is_open: bool,
}

/// Rank `items` for `query`, returning at most [`MAX_RESULTS`] entries.
///
/// A title match outranks a path-only match, a badge match counts when neither
/// title nor path match, open documents break ties, and equal scores fall back
/// to case-insensitive title order. An empty query shows open documents first,
/// then everything alphabetically. A query that matches nothing returns none.
pub fn rank_items(query: &str, items: Vec<SwitcherItem>) -> Vec<SwitcherItem> {
    let query = query.to_lowercase();
    let mut items = items;

    if query.is_empty() {
        items.sort_by_cached_key(|item| (!item.is_open, item.title.to_lowercase()));
    } else {
        let mut scored: Vec<(i32, SwitcherItem)> = items
            .into_iter()
            .filter_map(|item| {
                let title_score = fuzzy::score(&query, &item.title).map(|score| score + 40);
                let path_score = fuzzy::score(&query, &item.detail);
                let badge_score = item
                    .badges
                    .iter()
                    .filter_map(|badge| fuzzy::score(&query, badge))
                    .max();
                let best = [title_score, path_score, badge_score]
                    .into_iter()
                    .flatten()
                    .max()?;
                Some((best, item))
            })
            .collect();
        scored.sort_by_cached_key(|(score, item)| {
            (
                std::cmp::Reverse(*score),
                !item.is_open,
                item.title.to_lowercase(),
            )
        });
        items = scored.into_iter().map(|(_, item)| item).collect();
    }

    items.truncate(MAX_RESULTS);
    items
}

/// Prefix a duplicate document title with its parent directory name.
///
/// Names without a parent (drive roots) and unique stems are returned as-is.
pub fn disambiguated_name(path: &Path, base: &str, duplicate: bool) -> String {
    if duplicate
        && let Some(parent) = path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
        && !parent.is_empty()
    {
        return format!("{parent}/{base}");
    }
    base.to_string()
}
