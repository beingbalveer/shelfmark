//! Deterministic Quick Switcher ranking tests.

use std::path::{Path, PathBuf};

use shelfmark::switcher::{MAX_RESULTS, SwitcherItem, disambiguated_name, rank_items};

fn item(path: &str, title: &str, detail: &str, badges: &[&str], is_open: bool) -> SwitcherItem {
    SwitcherItem {
        path: PathBuf::from(path),
        title: title.to_string(),
        detail: detail.to_string(),
        badges: badges.iter().map(|badge| badge.to_string()).collect(),
        is_open,
    }
}

fn titles(items: &[SwitcherItem]) -> Vec<&str> {
    items.iter().map(|item| item.title.as_str()).collect()
}

#[test]
fn title_matches_outrank_path_only_matches() {
    let ranked = rank_items(
        "quarterly",
        vec![
            item(
                "/archive/quarterly-plan.md",
                "Weekly notes",
                "/archive/quarterly-plan.md",
                &[],
                false,
            ),
            item(
                "/notes/quarterly-plan.md",
                "Quarterly plan",
                "/notes/quarterly-plan.md",
                &[],
                false,
            ),
        ],
    );

    assert_eq!(titles(&ranked), vec!["Quarterly plan", "Weekly notes"]);
}

#[test]
fn badge_matches_are_kept() {
    let ranked = rank_items(
        "research",
        vec![
            item(
                "/notes/alpha.md",
                "Alpha",
                "/notes/alpha.md",
                &["Research"],
                false,
            ),
            item(
                "/notes/beta.md",
                "Beta",
                "/notes/beta.md",
                &["Inbox"],
                false,
            ),
        ],
    );

    assert_eq!(titles(&ranked), vec!["Alpha"]);
}

#[test]
fn open_documents_break_score_ties() {
    let ranked = rank_items(
        "daily",
        vec![
            item("/closed/daily.md", "Daily", "/closed/daily.md", &[], false),
            item("/opened/daily.md", "Daily", "/opened/daily.md", &[], true),
        ],
    );

    assert!(ranked[0].is_open);
    assert!(!ranked[1].is_open);
}

#[test]
fn empty_query_lists_open_documents_first_then_alphabetically() {
    let ranked = rank_items(
        "",
        vec![
            item("/a/zulu.md", "Zulu", "/a/zulu.md", &[], false),
            item("/a/beta.md", "Beta", "/a/beta.md", &[], true),
            item("/a/alpha.md", "Alpha", "/a/alpha.md", &[], false),
        ],
    );

    assert_eq!(titles(&ranked), vec!["Beta", "Alpha", "Zulu"]);
}

#[test]
fn unmatched_queries_return_nothing() {
    let ranked = rank_items(
        "zzz",
        vec![item("/a/alpha.md", "Alpha", "/a/alpha.md", &[], false)],
    );

    assert!(ranked.is_empty());
}

#[test]
fn results_are_capped_at_the_visible_maximum() {
    let items: Vec<SwitcherItem> = (0..25)
        .map(|index| {
            let title = format!("Item {index:02}");
            let path = format!("/a/{index:02}.md");
            item(&path, &title, &path, &[], false)
        })
        .collect();

    let ranked = rank_items("", items);

    assert_eq!(ranked.len(), MAX_RESULTS);
    assert_eq!(ranked.first().unwrap().title, "Item 00");
    assert_eq!(ranked.last().unwrap().title, "Item 19");
}

#[test]
fn duplicate_stems_show_parent_context() {
    let nested = Path::new("/repos/api/README.md");

    assert_eq!(disambiguated_name(nested, "README", false), "README");
    assert_eq!(disambiguated_name(nested, "README", true), "api/README");
    assert_eq!(
        disambiguated_name(Path::new("/README.md"), "README", true),
        "README"
    );
}
