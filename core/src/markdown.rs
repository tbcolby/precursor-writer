//! Markdown classification and the preview model.
//!
//! The preview tracks fenced code blocks across lines, so `# not a heading`
//! inside a ``` fence stays code (0.2 classified every line on its own).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    Normal,
    Heading1,
    Heading2,
    Heading3,
    CodeBlock,
    BlockQuote,
    UnorderedList,
    OrderedList,
    HorizontalRule,
    Empty,
}

impl LineKind {
    /// Classify one line out of context (used for the editor's styling).
    pub fn classify(line: &str) -> Self {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return LineKind::Empty;
        }
        if is_horizontal_rule(trimmed) {
            return LineKind::HorizontalRule;
        }
        if trimmed.starts_with("```") || line.starts_with("    ") || line.starts_with('\t') {
            return LineKind::CodeBlock;
        }
        if let Some(level) = heading_level(trimmed) {
            return match level {
                1 => LineKind::Heading1,
                2 => LineKind::Heading2,
                _ => LineKind::Heading3,
            };
        }
        if trimmed.starts_with("> ") || trimmed == ">" {
            return LineKind::BlockQuote;
        }
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
            return LineKind::UnorderedList;
        }
        if ordered_prefix(trimmed).is_some() {
            return LineKind::OrderedList;
        }
        LineKind::Normal
    }

    /// The content of a line without its markdown prefix.
    pub fn strip_prefix(line: &str, kind: LineKind) -> &str {
        let trimmed = line.trim_start();
        match kind {
            LineKind::Heading1 | LineKind::Heading2 | LineKind::Heading3 => {
                let hashes = trimmed.len() - trimmed.trim_start_matches('#').len();
                trimmed[hashes..].trim_start()
            }
            LineKind::BlockQuote => trimmed.strip_prefix("> ").unwrap_or(if trimmed == ">" { "" } else { trimmed }),
            LineKind::UnorderedList => trimmed.get(2..).unwrap_or(""),
            LineKind::OrderedList => ordered_prefix(trimmed).map(|n| &trimmed[n..]).unwrap_or(trimmed),
            LineKind::CodeBlock => {
                if trimmed.starts_with("```") {
                    ""
                } else if let Some(rest) = line.strip_prefix("    ") {
                    rest
                } else if let Some(rest) = line.strip_prefix('\t') {
                    rest
                } else {
                    line
                }
            }
            LineKind::HorizontalRule | LineKind::Empty => "",
            LineKind::Normal => line,
        }
    }
}

/// `#`..`######` followed by a space.
fn heading_level(s: &str) -> Option<usize> {
    let hashes = s.len() - s.trim_start_matches('#').len();
    if (1..=6).contains(&hashes) && s[hashes..].starts_with(' ') {
        Some(hashes)
    } else {
        None
    }
}

fn is_horizontal_rule(s: &str) -> bool {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    chars.len() >= 3 && matches!(chars[0], '-' | '*' | '_') && chars.iter().all(|&c| c == chars[0])
}

/// Byte length of an ordered-list prefix like `12. `.
fn ordered_prefix(s: &str) -> Option<usize> {
    let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 && digits <= 9 && s[digits..].starts_with(". ") {
        Some(digits + 2)
    } else {
        None
    }
}

/// One rendered preview line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewLine {
    pub kind: LineKind,
    /// Bullet or number to draw before the text (`•`, `3.`).
    pub marker: Option<String>,
    pub text: String,
    /// The line of the document it comes from.
    pub line: usize,
}

/// Render a document for preview. Fence lines are dropped; their contents
/// are code. Inline `**bold**`, `__bold__` and `` `code` `` markers are removed
/// (the 1-bit fonts have no inline styles) and `[text](url)` becomes `text`.
pub fn preview(doc: &str) -> Vec<PreviewLine> {
    let mut out = Vec::new();
    let mut in_fence = false;
    for (at, line) in doc.split('\n').enumerate() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            out.push(PreviewLine { kind: LineKind::CodeBlock, marker: None, text: line.to_string(), line: at });
            continue;
        }
        let kind = LineKind::classify(line);
        let content = LineKind::strip_prefix(line, kind);
        let marker = match kind {
            LineKind::UnorderedList => Some("•".to_string()),
            LineKind::OrderedList => {
                let t = line.trim_start();
                ordered_prefix(t).map(|n| t[..n - 1].to_string())
            }
            _ => None,
        };
        let text = if kind == LineKind::CodeBlock { content.to_string() } else { inline(content) };
        // Scrolling goes line by line, so a paragraph taller than the screen
        // is shown in pieces or its end could never be read.
        let mut rest = text.as_str();
        let mut marker = marker;
        while let Some(cut) = long_paragraph_cut(rest) {
            out.push(PreviewLine { kind, marker: marker.take(), text: rest[..cut].trim_end().to_string(), line: at });
            rest = &rest[cut..];
        }
        out.push(PreviewLine { kind, marker, text: rest.to_string(), line: at });
    }
    out
}

/// Where to break a paragraph too long for one screen: after a sentence if
/// there is one, else after a word.
fn long_paragraph_cut(s: &str) -> Option<usize> {
    const MOST: usize = 800;
    let limit = s.char_indices().nth(MOST)?.0;
    let head = &s[..limit];
    let sentence = head.rfind(". ").map(|i| i + 2).filter(|&i| i > limit / 3);
    Some(sentence.or_else(|| head.rfind(' ').map(|i| i + 1)).unwrap_or(limit))
}

/// Strip inline emphasis/code markers and link targets.
pub fn inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("**") || rest.starts_with("__") {
            let marker = &rest[..2];
            if let Some(end) = rest[2..].find(marker) {
                if end > 0 {
                    out.push_str(&inline(&rest[2..2 + end]));
                    rest = &rest[2 + end + 2..];
                    continue;
                }
            }
        }
        if c == '`' {
            if let Some(end) = rest[1..].find('`') {
                out.push_str(&rest[1..1 + end]);
                rest = &rest[1 + end + 1..];
                continue;
            }
        }
        if c == '[' {
            if let Some(close) = rest.find("](") {
                if let Some(paren) = rest[close..].find(')') {
                    out.push_str(&inline(&rest[1..close]));
                    rest = &rest[close + paren + 1..];
                    continue;
                }
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(doc: &str) -> Vec<LineKind> { preview(doc).into_iter().map(|l| l.kind).collect() }

    #[test]
    fn classify_basics() {
        assert_eq!(LineKind::classify(""), LineKind::Empty);
        assert_eq!(LineKind::classify("   "), LineKind::Empty);
        assert_eq!(LineKind::classify("# Title"), LineKind::Heading1);
        assert_eq!(LineKind::classify("## Sub"), LineKind::Heading2);
        assert_eq!(LineKind::classify("### Sec"), LineKind::Heading3);
        assert_eq!(LineKind::classify("#### Deep"), LineKind::Heading3);
        assert_eq!(LineKind::classify("####### seven"), LineKind::Normal);
        assert_eq!(LineKind::classify("#nospace"), LineKind::Normal);
        assert_eq!(LineKind::classify("```rust"), LineKind::CodeBlock);
        assert_eq!(LineKind::classify("    code"), LineKind::CodeBlock);
        assert_eq!(LineKind::classify("\tcode"), LineKind::CodeBlock);
        assert_eq!(LineKind::classify("> quote"), LineKind::BlockQuote);
        assert_eq!(LineKind::classify(">"), LineKind::BlockQuote);
        assert_eq!(LineKind::classify("- item"), LineKind::UnorderedList);
        assert_eq!(LineKind::classify("* item"), LineKind::UnorderedList);
        assert_eq!(LineKind::classify("+ item"), LineKind::UnorderedList);
        assert_eq!(LineKind::classify("1. first"), LineKind::OrderedList);
        assert_eq!(LineKind::classify("12. twelfth"), LineKind::OrderedList);
        assert_eq!(LineKind::classify("1.5 is a number"), LineKind::Normal);
        assert_eq!(LineKind::classify("---"), LineKind::HorizontalRule);
        assert_eq!(LineKind::classify("- - -"), LineKind::HorizontalRule);
        assert_eq!(LineKind::classify("__"), LineKind::Normal);
        assert_eq!(LineKind::classify("hello"), LineKind::Normal);
    }

    #[test]
    fn strip_prefixes() {
        assert_eq!(LineKind::strip_prefix("# Title", LineKind::Heading1), "Title");
        assert_eq!(LineKind::strip_prefix("#### Deep", LineKind::Heading3), "Deep");
        assert_eq!(LineKind::strip_prefix("> text", LineKind::BlockQuote), "text");
        assert_eq!(LineKind::strip_prefix(">", LineKind::BlockQuote), "");
        assert_eq!(LineKind::strip_prefix("  - item", LineKind::UnorderedList), "item");
        assert_eq!(LineKind::strip_prefix("10. tenth", LineKind::OrderedList), "tenth");
        assert_eq!(LineKind::strip_prefix("    code", LineKind::CodeBlock), "code");
        assert_eq!(LineKind::strip_prefix("```rust", LineKind::CodeBlock), "");
        assert_eq!(LineKind::strip_prefix("# 日記", LineKind::Heading1), "日記");
    }

    #[test]
    fn fenced_blocks_are_code_throughout() {
        let doc = "# Title\n```\n# not a heading\n- not a list\n```\nafter";
        assert_eq!(kinds(doc), [LineKind::Heading1, LineKind::CodeBlock, LineKind::CodeBlock, LineKind::Normal]);
        let p = preview(doc);
        assert_eq!(p[1].text, "# not a heading");
    }

    #[test]
    fn unterminated_fence_runs_to_end() {
        assert_eq!(kinds("```\nx\n# y"), [LineKind::CodeBlock, LineKind::CodeBlock]);
    }

    #[test]
    fn list_markers() {
        let p = preview("- a\n3. c\n* **b**");
        assert_eq!(p[0].marker.as_deref(), Some("•"));
        assert_eq!(p[0].text, "a");
        assert_eq!(p[1].marker.as_deref(), Some("3."));
        assert_eq!(p[1].text, "c");
        assert_eq!(p[2].text, "b");
    }

    #[test]
    fn inline_markup_removed() {
        assert_eq!(inline("a **bold** and `code` here"), "a bold and code here");
        assert_eq!(inline("see [the site](http://x.y) now"), "see the site now");
        assert_eq!(inline("__strong__ **unclosed"), "strong **unclosed");
        assert_eq!(inline("2 * 3 * 4"), "2 * 3 * 4");
        assert_eq!(inline("snake_case_name"), "snake_case_name");
        assert_eq!(inline("**日本** 😊"), "日本 😊");
        assert_eq!(inline("[broken"), "[broken");
    }

    #[test]
    fn a_paragraph_taller_than_the_screen_can_be_scrolled() {
        let doc = "One short sentence here. ".repeat(200);
        let p = preview(&doc);
        assert!(p.len() > 5 && p.iter().all(|l| l.text.chars().count() <= 800));
        assert!(p.iter().all(|l| l.text.trim_end().ends_with('.')));
        assert_eq!(p.iter().map(|l| l.text.split_whitespace().count()).sum::<usize>(), 800);
        assert_eq!(preview(&"\u{798f}".repeat(2000)).iter().map(|l| l.text.chars().count()).sum::<usize>(), 2000);
        assert_eq!(preview(&format!("- {doc}")).iter().filter(|l| l.marker.is_some()).count(), 1);
    }

    #[test]
    fn code_keeps_markup() {
        let p = preview("    **raw**");
        assert_eq!(p[0].text, "**raw**");
    }

    #[test]
    fn line_count_matches_minus_fences() {
        let doc = "a\n\n---\n> q\n```\nc\n```";
        let p = preview(doc);
        assert_eq!(p.len(), 5);
        assert_eq!(p[1].kind, LineKind::Empty);
        assert_eq!(p[2].kind, LineKind::HorizontalRule);
        assert_eq!(p[3].text, "q");
    }
}
