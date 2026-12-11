//! Print-oriented HTML rendering for the active document.
//!
//! The macOS print bridge (`src/print/mac.rs`) imports this HTML into an
//! `NSAttributedString` and prints/PDFs that. AppKit's HTML importer behaves
//! more like classic WebKit than a modern browser: simple styling is honoured
//! but layout widths are not, so the markup here stays attribute-based.
//!
//! The output is deliberately self-contained: links are rendered as their
//! text, images as their alt text, and raw HTML is escaped. There is no
//! `<img>`, `<a href>`, remote stylesheet, or script, so converting the
//! document can never touch the network.

use std::fmt::Write as _;

use markdown::mdast::{AlignKind, Node};
use markdown::{ParseOptions, to_mdast};

const HTML_HEAD: &str = r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<style>
body { font-family: -apple-system, "Helvetica Neue", Helvetica, Arial, sans-serif; font-size: 11pt; line-height: 1.45; color: #111111; }
h1, h2, h3, h4, h5, h6 { line-height: 1.25; margin: 14pt 0 6pt 0; }
h1 { font-size: 22pt; }
h2 { font-size: 18pt; }
h3 { font-size: 15pt; }
h4, h5, h6 { font-size: 12pt; }
p { margin: 0 0 8pt 0; }
ul, ol { margin: 0 0 8pt 0; padding-left: 22pt; }
li { margin: 0 0 3pt 0; }
blockquote { margin: 0 0 8pt 0; padding: 2pt 0 2pt 10pt; border-left: 3px solid #cccccc; color: #444444; }
pre { font-family: Menlo, Monaco, "Courier New", monospace; font-size: 9pt; background-color: #f4f4f4; padding: 6pt; margin: 0 0 8pt 0; white-space: pre-wrap; }
code { font-family: Menlo, Monaco, "Courier New", monospace; font-size: 9.5pt; }
table { margin: 0 0 8pt 0; border-collapse: collapse; }
th, td { border: 1px solid #bbbbbb; padding: 3pt 5pt; vertical-align: top; }
th { background-color: #f0f0f0; text-align: left; }
hr { border: 0; border-top: 1px solid #cccccc; margin: 12pt 0; }
sup { font-size: 8pt; }
</style>
</head>
<body>
"#;

const HTML_TAIL: &str = "</body>\n</html>\n";

/// Render Markdown source to a complete, self-contained HTML document.
pub fn render_html(markdown_source: &str) -> String {
    let mut body = String::with_capacity(markdown_source.len());
    match to_mdast(markdown_source, &ParseOptions::gfm()) {
        Ok(root) => render_blocks(root.children().map(Vec::as_slice).unwrap_or(&[]), &mut body),
        Err(_) => {
            // Markdown without MDX never really fails to parse, but if it
            // does the reader should still get the text rather than nothing.
            body.push_str("<p>");
            escape_into(markdown_source, &mut body);
            body.push_str("</p>\n");
        }
    }

    let mut html = String::with_capacity(HTML_HEAD.len() + body.len() + HTML_TAIL.len());
    html.push_str(HTML_HEAD);
    html.push_str(&body);
    html.push_str(HTML_TAIL);
    html
}

fn render_blocks(nodes: &[Node], out: &mut String) {
    for node in nodes {
        render_block(node, out);
    }
}

fn render_block(node: &Node, out: &mut String) {
    match node {
        Node::Paragraph(paragraph) => {
            out.push_str("<p>");
            render_inlines(&paragraph.children, out);
            out.push_str("</p>\n");
        }
        Node::Heading(heading) => {
            let level = heading.depth.clamp(1, 6);
            let _ = write!(out, "<h{level}>");
            render_inlines(&heading.children, out);
            let _ = writeln!(out, "</h{level}>");
        }
        Node::Blockquote(blockquote) => {
            out.push_str("<blockquote>\n");
            render_blocks(&blockquote.children, out);
            out.push_str("</blockquote>\n");
        }
        Node::List(list) => render_list(list, out),
        Node::ListItem(item) => render_list_item(item, out),
        Node::Code(code) => {
            out.push_str(
                "<pre style=\"font-family:Menlo,Monaco,'Courier New',monospace;font-size:9pt;\
                 background-color:#f4f4f4;white-space:pre-wrap\"><code>",
            );
            escape_into(&code.value, out);
            out.push_str("</code></pre>\n");
        }
        Node::Table(table) => render_table(table, out),
        Node::ThematicBreak(_) => out.push_str("<hr>\n"),
        Node::Html(html) => {
            // Raw HTML is treated as text so a document cannot inject
            // markup, and so nothing can reference an external resource.
            out.push_str("<p>");
            escape_into(&html.value, out);
            out.push_str("</p>\n");
        }
        Node::FootnoteDefinition(definition) => {
            let label = definition
                .label
                .as_deref()
                .unwrap_or(&definition.identifier);
            out.push_str("<p><sup>");
            escape_into(label, out);
            out.push_str("</sup>");
            for child in &definition.children {
                if let Node::Paragraph(paragraph) = child {
                    out.push(' ');
                    render_inlines(&paragraph.children, out);
                } else {
                    out.push('\n');
                    render_block(child, out);
                }
            }
            out.push_str("</p>\n");
        }
        Node::Definition(_) | Node::Yaml(_) | Node::Toml(_) | Node::MdxjsEsm(_) => {
            // Frontmatter and link definitions carry no printable content.
        }
        other => {
            if let Some(children) = other.children() {
                render_blocks(children, out);
            } else if let Some(value) = leaf_text(other) {
                out.push_str("<p>");
                escape_into(value, out);
                out.push_str("</p>\n");
            }
        }
    }
}

fn render_list(list: &markdown::mdast::List, out: &mut String) {
    if list.ordered {
        match list.start {
            Some(start) if start != 1 => {
                let _ = writeln!(out, "<ol start=\"{start}\">");
            }
            _ => out.push_str("<ol>\n"),
        }
    } else {
        out.push_str("<ul>\n");
    }

    for child in &list.children {
        if let Node::ListItem(item) = child {
            render_list_item(item, out);
        }
    }

    out.push_str(if list.ordered { "</ol>\n" } else { "</ul>\n" });
}

fn render_list_item(item: &markdown::mdast::ListItem, out: &mut String) {
    out.push_str("<li>");
    match item.checked {
        Some(true) => out.push_str("☑ "),
        Some(false) => out.push_str("☐ "),
        None => {}
    }

    let mut first = true;
    for child in &item.children {
        if let Node::Paragraph(paragraph) = child {
            if !first {
                out.push_str("<br>");
            }
            render_inlines(&paragraph.children, out);
            first = false;
        } else {
            out.push('\n');
            render_block(child, out);
            first = false;
        }
    }
    out.push_str("</li>\n");
}

fn render_table(table: &markdown::mdast::Table, out: &mut String) {
    out.push_str("<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\">\n");
    for (row_index, child) in table.children.iter().enumerate() {
        let Node::TableRow(row) = child else {
            continue;
        };
        let cell_tag = if row_index == 0 { "th" } else { "td" };
        if row_index == 0 {
            out.push_str("<thead>\n");
        } else if row_index == 1 {
            out.push_str("<tbody>\n");
        }
        out.push_str("<tr>");
        for (cell_index, cell) in row.children.iter().enumerate() {
            let Node::TableCell(cell) = cell else {
                continue;
            };
            let alignment = match table.align.get(cell_index) {
                Some(AlignKind::Left) => " align=\"left\"",
                Some(AlignKind::Right) => " align=\"right\"",
                Some(AlignKind::Center) => " align=\"center\"",
                Some(AlignKind::None) | None => "",
            };
            let _ = write!(out, "<{cell_tag} nowrap=\"nowrap\"{alignment}>");
            // AppKit sizes table columns from their content, and a bare
            // header can end up a hair too narrow and wrap mid-word. Pad
            // with non-breaking spaces so the column never crams.
            out.push_str("&nbsp;");
            render_inlines(&cell.children, out);
            out.push_str("&nbsp;");
            let _ = write!(out, "</{cell_tag}>");
        }
        out.push_str("</tr>\n");
        if row_index == 0 {
            out.push_str("</thead>\n");
        }
    }
    if table.children.len() > 1 {
        out.push_str("</tbody>\n");
    }
    out.push_str("</table>\n");
}

fn render_inlines(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => escape_into(&text.value, out),
            Node::Strong(strong) => {
                out.push_str("<strong>");
                render_inlines(&strong.children, out);
                out.push_str("</strong>");
            }
            Node::Emphasis(emphasis) => {
                out.push_str("<em>");
                render_inlines(&emphasis.children, out);
                out.push_str("</em>");
            }
            Node::Delete(delete) => {
                out.push_str("<del>");
                render_inlines(&delete.children, out);
                out.push_str("</del>");
            }
            Node::InlineCode(code) => {
                out.push_str(
                    "<code style=\"font-family:Menlo,Monaco,'Courier New',monospace;\
                     font-size:9.5pt;background-color:#f0f0f0\">",
                );
                escape_into(&code.value, out);
                out.push_str("</code>");
            }
            // Links print as their text: the destination is not fetched and
            // a `href` would only make AppKit reach for a URL.
            Node::Link(link) => render_inlines(&link.children, out),
            Node::LinkReference(link) => render_inlines(&link.children, out),
            // Images print as their alt text; there is no remote fetch.
            Node::Image(image) => escape_into(&image.alt, out),
            Node::ImageReference(image) => {
                let reference = image.label.as_deref().unwrap_or(&image.identifier);
                escape_into(reference, out);
            }
            Node::Break(_) => out.push_str("<br>"),
            Node::FootnoteReference(reference) => {
                let label = reference.label.as_deref().unwrap_or(&reference.identifier);
                out.push_str("<sup>");
                escape_into(label, out);
                out.push_str("</sup>");
            }
            Node::Html(html) => escape_into(&html.value, out),
            Node::InlineMath(math) => {
                out.push_str("<code>");
                escape_into(&math.value, out);
                out.push_str("</code>");
            }
            Node::MdxTextExpression(expression) => escape_into(&expression.value, out),
            Node::FootnoteDefinition(_) => {}
            other => {
                if let Some(children) = other.children() {
                    render_inlines(children, out);
                } else if let Some(value) = leaf_text(other) {
                    escape_into(value, out);
                }
            }
        }
    }
}

fn leaf_text(node: &Node) -> Option<&str> {
    match node {
        Node::Text(text) => Some(&text.value),
        Node::InlineCode(code) => Some(&code.value),
        Node::Code(code) => Some(&code.value),
        Node::Html(html) => Some(&html.value),
        Node::InlineMath(math) => Some(&math.value),
        Node::Math(math) => Some(&math.value),
        Node::MdxTextExpression(expression) => Some(&expression.value),
        Node::MdxFlowExpression(expression) => Some(&expression.value),
        Node::MdxjsEsm(expression) => Some(&expression.value),
        _ => None,
    }
}

fn escape_into(value: &str, out: &mut String) {
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(character),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::render_html;

    #[test]
    fn renders_headings_paragraphs_and_emphasis() {
        let html = render_html("# Title\n\nA **bold** and *italic* paragraph.");

        assert!(html.contains("<h1>Title</h1>"));
        assert!(html.contains("<p>A <strong>bold</strong> and <em>italic</em> paragraph.</p>"));
    }

    #[test]
    fn renders_tables_with_header_and_body_rows() {
        let html = render_html("| Name | Value |\n| --- | ---: |\n| one | 1 |\n| two | 2 |");

        assert!(html.contains("<table border=\"1\""));
        assert!(html.contains("<th nowrap=\"nowrap\">&nbsp;Name&nbsp;</th>"));
        assert!(html.contains("<th nowrap=\"nowrap\" align=\"right\">&nbsp;Value&nbsp;</th>"));
        assert!(html.contains("<td nowrap=\"nowrap\">&nbsp;one&nbsp;</td>"));
        assert!(html.contains("<td nowrap=\"nowrap\" align=\"right\">&nbsp;1&nbsp;</td>"));
        assert!(html.contains("<td nowrap=\"nowrap\">&nbsp;two&nbsp;</td>"));
    }

    #[test]
    fn escapes_code_blocks() {
        let html = render_html("```\n<script>alert('&')</script>\n```");

        assert!(html.contains("&lt;script&gt;alert(&#39;&amp;&#39;)&lt;/script&gt;"));
        assert!(!html.contains("<script>"));
    }

    #[test]
    fn images_become_alt_text_without_an_img_tag() {
        let html = render_html("![A diagram](https://example.com/diagram.png)");

        assert!(html.contains("A diagram"));
        assert!(!html.contains("<img"));
        assert!(!html.contains("https://example.com"));
    }

    #[test]
    fn links_become_text_without_an_href() {
        let html = render_html("[Shelfmark](https://example.com)");

        assert!(html.contains("Shelfmark"));
        assert!(!html.contains("href"));
        assert!(!html.contains("https://example.com"));
    }

    #[test]
    fn raw_html_is_escaped() {
        let html = render_html("<div onclick=\"alert(1)\">hello</div>");

        assert!(!html.contains("<div"));
        assert!(html.contains("&lt;div"));
        assert!(html.contains("&lt;/div&gt;"));
    }

    #[test]
    fn renders_nested_lists_and_blockquotes() {
        let html = render_html("- one\n  - nested\n- two\n\n> quoted\n\n---\n");

        assert!(html.contains("<ul>"));
        assert!(html.contains("<li>one"));
        assert!(html.contains("<li>nested</li>"));
        assert!(html.contains("<blockquote>"));
        assert!(html.contains("<p>quoted</p>"));
        assert!(html.contains("<hr>"));
    }

    #[test]
    fn preserves_non_ascii_text() {
        let html = render_html("Héllo — 世界");

        assert!(html.contains("Héllo — 世界"));
    }

    #[test]
    fn output_is_a_complete_document() {
        let html = render_html("Hello");

        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<body>"));
        assert!(html.ends_with("</html>\n"));
    }
}
