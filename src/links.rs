//! Markdown link resolution.
//!
//! Kept free of GPUI so the resolver can be integration tested against real
//! files in a temp directory. The app only maps [`LinkError`] to status text.

use std::path::{Path, PathBuf};

/// Why a Markdown link did not open a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// `#heading` links point inside the current document, not at a file.
    Anchor,
    /// The link is a URL that does not denote a local file (`https:`, `mailto:`).
    NotAFile,
    /// The base directory or the link could not be turned into a file URL.
    Malformed,
    /// The link resolves to an existing file that Shelfmark cannot open.
    NotMarkdown,
    /// The link resolves inside the library but nothing exists at that path.
    Missing(PathBuf),
}

/// Resolve a Markdown link from `base_dir` to an existing Markdown file.
///
/// Relative links are joined against `base_dir`; absolute links and `..`
/// segments behave as they do in a browser. Percent-encoded segments are
/// decoded by the URL parser, so `my%20note.md` finds `my note.md`.
pub fn resolve_markdown_link(base_dir: &Path, link: &str) -> Result<PathBuf, LinkError> {
    if link.starts_with('#') {
        return Err(LinkError::Anchor);
    }

    let base_url = url::Url::from_directory_path(base_dir).map_err(|_| LinkError::Malformed)?;
    let target = base_url.join(link).map_err(|_| LinkError::Malformed)?;
    let path = target.to_file_path().map_err(|_| LinkError::NotAFile)?;

    if !is_markdown(&path) {
        return Err(LinkError::NotMarkdown);
    }
    if !path.exists() {
        return Err(LinkError::Missing(path));
    }

    Ok(path)
}

/// Whether `path` carries an extension Shelfmark can open.
pub fn is_markdown(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some("md" | "markdown" | "mdown" | "mkd")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_extensions_are_recognized() {
        for name in ["a.md", "a.markdown", "a.mdown", "a.mkd", "a.MD"] {
            assert!(is_markdown(Path::new(name)), "{name}");
        }
        assert!(!is_markdown(Path::new("a.txt")));
        assert!(!is_markdown(Path::new("a.png")));
        assert!(!is_markdown(Path::new("README")));
    }

    #[test]
    fn anchors_do_not_name_a_file() {
        assert_eq!(
            resolve_markdown_link(Path::new("/tmp"), "#heading"),
            Err(LinkError::Anchor)
        );
    }

    #[test]
    fn web_urls_are_not_files() {
        assert_eq!(
            resolve_markdown_link(Path::new("/tmp"), "https://example.com/note.md"),
            Err(LinkError::NotAFile)
        );
    }
}
