//! Link resolution against real Markdown fixtures.

use std::fs;
use std::path::Path;

use shelfmark::links::{LinkError, is_markdown, resolve_markdown_link};
use tempfile::TempDir;

fn fixture() -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    fs::create_dir_all(dir.path().join("notes")).unwrap();
    fs::create_dir_all(dir.path().join("sibling")).unwrap();
    fs::write(dir.path().join("notes/current.md"), "# current").unwrap();
    fs::write(dir.path().join("notes/next.md"), "# next").unwrap();
    fs::write(dir.path().join("notes/my note.md"), "# spaced").unwrap();
    fs::write(dir.path().join("notes/readme.txt"), "not markdown").unwrap();
    fs::write(dir.path().join("sibling/other.md"), "# other").unwrap();
    dir
}

#[test]
fn resolves_relative_sibling_file() {
    let dir = fixture();
    let resolved = resolve_markdown_link(&dir.path().join("notes"), "next.md").unwrap();

    assert_eq!(resolved, dir.path().join("notes/next.md"));
}

#[test]
fn resolves_parent_relative_paths() {
    let dir = fixture();
    let resolved = resolve_markdown_link(&dir.path().join("notes"), "../sibling/other.md").unwrap();

    assert_eq!(resolved, dir.path().join("sibling/other.md"));
}

#[test]
fn resolves_absolute_paths() {
    let dir = fixture();
    let absolute = dir.path().join("sibling/other.md");
    let resolved = resolve_markdown_link(
        &dir.path().join("notes"),
        absolute.to_str().expect("utf-8 path"),
    )
    .unwrap();

    assert_eq!(resolved.parent(), absolute.parent());
    assert!(resolved.ends_with("sibling/other.md"));
}

#[test]
fn decodes_url_encoded_paths() {
    let dir = fixture();
    let resolved = resolve_markdown_link(&dir.path().join("notes"), "my%20note.md").unwrap();

    assert_eq!(resolved, dir.path().join("notes/my note.md"));
}

#[test]
fn anchors_are_not_documents() {
    let dir = fixture();

    assert_eq!(
        resolve_markdown_link(&dir.path().join("notes"), "#local-heading"),
        Err(LinkError::Anchor)
    );
}

#[test]
fn non_markdown_targets_are_rejected() {
    let dir = fixture();

    assert_eq!(
        resolve_markdown_link(&dir.path().join("notes"), "readme.txt"),
        Err(LinkError::NotMarkdown)
    );
}

#[test]
fn missing_targets_report_the_resolved_path() {
    let dir = fixture();
    let missing = dir.path().join("notes/absent.md");

    assert_eq!(
        resolve_markdown_link(&dir.path().join("notes"), "absent.md"),
        Err(LinkError::Missing(missing))
    );
}

#[test]
fn web_urls_are_not_local_files() {
    let dir = fixture();

    assert_eq!(
        resolve_markdown_link(
            &dir.path().join("notes"),
            "https://example.com/notes/next.md"
        ),
        Err(LinkError::NotAFile)
    );
}

#[test]
fn markdown_extensions_cover_the_supported_set() {
    for name in ["a.md", "a.markdown", "a.mdown", "a.mkd", "INDEX.MD"] {
        assert!(is_markdown(Path::new(name)), "{name}");
    }
    for name in ["a.txt", "a.png", "a", "a.mdx"] {
        assert!(!is_markdown(Path::new(name)), "{name}");
    }
}
