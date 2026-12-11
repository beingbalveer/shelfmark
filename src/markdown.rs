//! Markdown heading extraction for the reader outline.
//!
//! The scanner is intentionally small and dependency-free: it recognizes ATX
//! (`#`, `##`, …) and Setext (`===`, `---`) headings, skips fenced and
//! indented code blocks, and records byte ranges so the UI can jump to a
//! heading in either the rendered preview or the editor.
//!
//! It is a pure function of the source text, so a future off-thread parse can
//! call it without touching the UI thread.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// Heading level, 1–6.
    pub level: u8,
    /// Plain heading text with markers and closing hashes removed.
    pub title: String,
    /// 1-based line number where the heading starts.
    pub line: usize,
    /// Byte range of the heading text in the source, without markers.
    pub text_start: usize,
    pub text_end: usize,
}

impl Heading {
    pub fn text_range(&self) -> Range<usize> {
        self.text_start..self.text_end
    }
}

/// Extracts headings in document order, skipping fenced and indented code.
pub fn headings(source: &str) -> Vec<Heading> {
    let mut found = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut paragraph: Option<Paragraph> = None;
    let mut offset = 0usize;
    let mut line_number = 0usize;

    for raw in source.split_inclusive('\n') {
        line_number += 1;
        let line_start = offset;
        offset += raw.len();

        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let line = line.strip_suffix('\r').unwrap_or(line);

        if let Some((marker, length)) = fence {
            if is_closing_fence(line, marker, length) {
                fence = None;
            }
            continue;
        }

        if let Some(opening) = opening_fence(line) {
            fence = Some(opening);
            paragraph = None;
            continue;
        }

        if line.trim().is_empty() {
            paragraph = None;
            continue;
        }

        if is_indented_code(line) {
            // An indented line cannot start a block inside an open paragraph;
            // it is lazy continuation text there.
            if let Some(paragraph) = paragraph.as_mut() {
                paragraph.push(line, line_start);
            }
            continue;
        }

        if let Some(level) = setext_underline(line)
            && let Some(paragraph) = paragraph.take()
        {
            found.push(paragraph.into_heading(level));
            continue;
        }

        if let Some((level, title, start, end)) = atx_heading(line, line_start) {
            found.push(Heading {
                level,
                title,
                line: line_number,
                text_start: start,
                text_end: end,
            });
            paragraph = None;
            continue;
        }

        if starts_block(line) {
            paragraph = None;
            continue;
        }

        match paragraph.as_mut() {
            Some(paragraph) => paragraph.push(line, line_start),
            None => paragraph = Some(Paragraph::start(line, line_start, line_number)),
        }
    }

    found
}

struct Paragraph {
    start_line: usize,
    start_offset: usize,
    end_offset: usize,
    text: String,
}

impl Paragraph {
    fn start(line: &str, line_start: usize, line_number: usize) -> Self {
        let (text_start, text_end) = trimmed_span(line);
        let mut text = String::new();
        text.push_str(&line[text_start..text_end]);
        Self {
            start_line: line_number,
            start_offset: line_start + text_start,
            end_offset: line_start + text_end,
            text,
        }
    }

    fn push(&mut self, line: &str, line_start: usize) {
        let (text_start, text_end) = trimmed_span(line);
        if text_end > text_start {
            if !self.text.is_empty() {
                self.text.push(' ');
            }
            self.text.push_str(&line[text_start..text_end]);
        }
        self.end_offset = line_start + text_end;
    }

    fn into_heading(self, level: u8) -> Heading {
        Heading {
            level,
            title: self.text,
            line: self.start_line,
            text_start: self.start_offset,
            text_end: self.end_offset.max(self.start_offset),
        }
    }
}

/// Byte offsets of `line` after trimming surrounding spaces and tabs.
fn trimmed_span(line: &str) -> (usize, usize) {
    let start = line.len() - line.trim_start().len();
    let end = line.trim_end().len();
    (start, end.max(start))
}

fn opening_fence(line: &str) -> Option<(u8, usize)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let marker = rest.as_bytes().first().copied()?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let length = rest.bytes().take_while(|byte| *byte == marker).count();
    if length < 3 {
        return None;
    }
    Some((marker, length))
}

fn is_closing_fence(line: &str, marker: u8, opening_length: usize) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let rest = &line[indent..];
    let length = rest.bytes().take_while(|byte| *byte == marker).count();
    if length < opening_length {
        return false;
    }
    rest[length..].trim_end().is_empty()
}

fn is_indented_code(line: &str) -> bool {
    line.starts_with("    ") || line.starts_with('\t')
}

fn setext_underline(line: &str) -> Option<u8> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = line[indent..].trim_end();
    if rest.is_empty() {
        return None;
    }
    if rest.bytes().all(|byte| byte == b'=') {
        return Some(1);
    }
    if rest.bytes().all(|byte| byte == b'-') {
        return Some(2);
    }
    None
}

/// Returns `(level, title, text_start, text_end)` for an ATX heading line.
fn atx_heading(line: &str, line_start: usize) -> Option<(u8, String, usize, usize)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let hashes = rest.bytes().take_while(|byte| *byte == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let after_hashes = &rest[hashes..];
    if !after_hashes.is_empty() && !after_hashes.starts_with(' ') {
        return None;
    }

    let content_start = hashes + (after_hashes.len() - after_hashes.trim_start_matches(' ').len());
    let content = &rest[content_start..];
    let (closing_start, closing_end) = strip_closing_hashes(content);
    let content = &content[closing_start..closing_end];
    let (title_start, title_end) = trimmed_span(content);

    let text_start = line_start + indent + content_start + title_start;
    let title = content[title_start..title_end].to_string();
    let text_end = text_start + title_end - title_start;
    Some((hashes as u8, title, text_start, text_end))
}

/// Bounds of `content` with an optional closing hash sequence removed.
fn strip_closing_hashes(content: &str) -> (usize, usize) {
    let end = content.trim_end_matches(' ').len();
    let open = content[..end].trim_end_matches('#').len();
    if open < end {
        let before = &content[..open];
        if before.is_empty() || before.ends_with(' ') {
            return (0, before.trim_end_matches(' ').len());
        }
    }
    (0, end)
}

/// Whether `line` opens a block that cannot be a Setext paragraph (lists,
/// block quotes, tables, and thematic breaks).
fn starts_block(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('>') || trimmed.starts_with('|') {
        return true;
    }
    if is_thematic_break(trimmed) {
        return true;
    }
    if trimmed.starts_with('-') || trimmed.starts_with('*') || trimmed.starts_with('+') {
        return trimmed.len() == 1 || trimmed[1..].starts_with(' ');
    }
    let digits = trimmed
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits > 0 && digits < 10 {
        let rest = &trimmed[digits..];
        return rest.starts_with(". ") || rest.starts_with(") ");
    }
    false
}

/// A line of three or more `-`, `*`, or `_` (spaces allowed) is a thematic
/// break, not paragraph text, when it cannot be a Setext underline.
fn is_thematic_break(trimmed: &str) -> bool {
    let mut marker = None;
    let mut count = 0usize;
    for character in trimmed.chars() {
        match character {
            ' ' => {}
            '-' | '*' | '_' => {
                if marker.is_some_and(|current| current != character) {
                    return false;
                }
                marker = Some(character);
                count += 1;
            }
            _ => return false,
        }
    }
    count >= 3
}

#[cfg(test)]
mod tests {
    use super::headings;

    fn titles(source: &str) -> Vec<(u8, String)> {
        headings(source)
            .into_iter()
            .map(|heading| (heading.level, heading.title))
            .collect()
    }

    #[test]
    fn atx_levels_one_through_six() {
        let source = "# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six\n";
        assert_eq!(
            titles(source),
            vec![
                (1, "One".into()),
                (2, "Two".into()),
                (3, "Three".into()),
                (4, "Four".into()),
                (5, "Five".into()),
                (6, "Six".into()),
            ]
        );
        assert!(
            headings(source)
                .iter()
                .all(|heading| heading.line == heading.level as usize)
        );
    }

    #[test]
    fn seven_hashes_is_not_a_heading() {
        assert!(headings("####### Nope").is_empty());
    }

    #[test]
    fn a_hashtag_without_a_space_is_not_a_heading() {
        assert!(headings("#hashtag").is_empty());
        assert!(headings("##heading").is_empty());
    }

    #[test]
    fn closing_hashes_are_stripped() {
        assert_eq!(titles("## Title ##"), vec![(2, "Title".into())]);
        assert_eq!(titles("# Title ###   "), vec![(1, "Title".into())]);
        assert_eq!(titles("# Title#"), vec![(1, "Title#".into())]);
        assert_eq!(titles("# #"), vec![(1, String::new())]);
    }

    #[test]
    fn up_to_three_spaces_of_indent_are_allowed() {
        assert_eq!(titles("   # Indented"), vec![(1, "Indented".into())]);
        assert!(headings("    # Code").is_empty());
    }

    #[test]
    fn atx_text_range_points_at_the_title() {
        let source = "Intro\n\n   ## Some Title ##\n";
        let heading = &headings(source)[0];
        assert_eq!(heading.line, 3);
        assert_eq!(&source[heading.text_start..heading.text_end], "Some Title");
    }

    #[test]
    fn setext_headings_use_equals_and_dashes() {
        let source = "Top\n===\n\nSecond\n---\n";
        assert_eq!(
            titles(source),
            vec![(1, "Top".into()), (2, "Second".into())]
        );
    }

    #[test]
    fn dashes_after_a_blank_line_are_not_a_heading() {
        assert!(headings("Paragraph\n\n---\n").is_empty());
        assert!(headings("---\n").is_empty());
    }

    #[test]
    fn a_multi_line_paragraph_becomes_one_heading() {
        let source = "First line\nsecond line\n===\n";
        assert_eq!(titles(source), vec![(1, "First line second line".into())]);
        let heading = &headings(source)[0];
        assert_eq!(
            &source[heading.text_start..heading.text_end],
            "First line\nsecond line"
        );
    }

    #[test]
    fn setext_heading_line_points_at_the_first_paragraph_line() {
        let source = "Intro\n\nFirst\nsecond\n===\n";
        assert_eq!(headings(source)[0].line, 3);
    }

    #[test]
    fn setext_heading_is_not_reused_by_a_second_underline() {
        assert_eq!(titles("Title\n===\n---\n"), vec![(1, "Title".into())]);
    }

    #[test]
    fn fenced_code_is_skipped() {
        let source =
            "# Real\n\n```text\n# not a heading\n```\n\n~~~\n## also not\n~~~\n\n## After\n";
        assert_eq!(
            titles(source),
            vec![(1, "Real".into()), (2, "After".into())]
        );
    }

    #[test]
    fn a_longer_closing_fence_closes_the_block() {
        let source = "```\n# hidden\n````\n# visible\n";
        assert_eq!(titles(source), vec![(1, "visible".into())]);
    }

    #[test]
    fn a_shorter_run_does_not_close_the_fence() {
        let source = "````\n# hidden\n```\n# still hidden\n````\n";
        assert!(headings(source).is_empty());
    }

    #[test]
    fn indented_code_is_skipped() {
        let source = "Text\n\n    # not a heading\n\n# Real\n";
        assert_eq!(titles(source), vec![(1, "Real".into())]);
    }

    #[test]
    fn duplicates_keep_document_order() {
        let source = "# Same\n## Same\n# Same\n";
        let found = headings(source);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].line, 1);
        assert_eq!(found[1].line, 2);
        assert_eq!(found[2].line, 3);
    }

    #[test]
    fn crlf_line_endings_are_handled() {
        let source = "# One\r\n\r\nBody\r\n\r\n## Two\r\n";
        assert_eq!(titles(source), vec![(1, "One".into()), (2, "Two".into())]);
        let found = headings(source);
        assert_eq!(&source[found[1].text_start..found[1].text_end], "Two");
    }

    #[test]
    fn empty_input_has_no_headings() {
        assert!(headings("").is_empty());
        assert!(headings("\n\n\n").is_empty());
    }

    #[test]
    fn list_items_do_not_become_setext_headings() {
        assert!(headings("- item\n---\n").is_empty());
    }

    #[test]
    fn thematic_breaks_do_not_start_a_paragraph() {
        assert!(headings("***\n").is_empty());
        assert_eq!(titles("---\ntext\n===\n"), vec![(1, "text".into())]);
    }
}
