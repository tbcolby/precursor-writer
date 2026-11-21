//! Soft wrap: buffer lines → visual rows of at most `width` display cells.
//!
//! Breaks after the last space that fits, or mid-word if a word is longer
//! than a row. Row boundaries are always char boundaries.

use crate::buffer::{byte_at_cell, Cursor, TextBuffer};
use crate::text::{cell_width, cells};

/// One visual row: `lines[line][start..end]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

/// Wrap one line into byte ranges.
pub fn wrap_line(text: &str, width: usize) -> Vec<(usize, usize)> {
    let width = width.max(1);
    let mut out = Vec::new();
    let mut start = 0;
    loop {
        let rest = &text[start..];
        if cells(rest) <= width {
            out.push((start, text.len()));
            return out;
        }
        // Find the hard limit and the last space within it.
        let mut used = 0;
        let mut limit = start;
        let mut last_space = None;
        for (i, c) in rest.char_indices() {
            let w = cell_width(c);
            if used + w > width {
                break;
            }
            used += w;
            limit = start + i + c.len_utf8();
            if c == ' ' {
                last_space = Some(start + i + 1);
            }
        }
        if limit == start {
            // A single char wider than the row: take it anyway.
            limit = start + rest.chars().next().map(char::len_utf8).unwrap_or(1);
        }
        let end = match last_space {
            Some(s) if s > start && s < limit + 1 => s,
            _ => limit,
        };
        out.push((start, end));
        start = end;
        if start == text.len() {
            return out;
        }
    }
}

/// All visual rows of a buffer.
pub fn layout(lines: &[String], width: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    for (line, text) in lines.iter().enumerate() {
        for (start, end) in wrap_line(text, width) {
            rows.push(Row { line, start, end });
        }
    }
    rows
}

/// Visual row index and cell column of the cursor. A cursor at a wrap point
/// belongs to the following row.
pub fn cursor_position(rows: &[Row], lines: &[String], c: Cursor) -> (usize, usize) {
    for (i, r) in rows.iter().enumerate() {
        if r.line != c.line {
            continue;
        }
        let last_of_line = rows.get(i + 1).map(|n| n.line != c.line).unwrap_or(true);
        if c.col >= r.start && (c.col < r.end || last_of_line) {
            return (i, cells(&lines[c.line][r.start..c.col]));
        }
    }
    (0, 0)
}

/// Move the cursor one visual row up (`-1`) or down (`+1`), keeping its cell column.
pub fn move_vertical(buf: &mut TextBuffer, width: usize, dir: i32) {
    let rows = layout(buf.lines(), width);
    let (row, cell) = cursor_position(&rows, buf.lines(), buf.cursor());
    let target = if dir < 0 {
        match row.checked_sub(1) {
            Some(r) => r,
            None => return,
        }
    } else if row + 1 < rows.len() {
        row + 1
    } else {
        return;
    };
    let r = rows[target];
    let text = &buf.lines()[r.line][r.start..r.end];
    let mut col = r.start + byte_at_cell(text, cell);
    // Landing exactly on a wrap point would put the cursor on the next row.
    let last_of_line = rows.get(target + 1).map(|n| n.line != r.line).unwrap_or(true);
    if col == r.end && !last_of_line && r.end > r.start {
        let t = &buf.lines()[r.line];
        col = t[..r.end].char_indices().next_back().map(|(i, _)| i).unwrap_or(r.start);
    }
    buf.set_cursor(r.line, col);
}

/// First visible row so that `cursor_row` is on screen, given the old top.
pub fn scroll_to(top: usize, cursor_row: usize, visible: usize) -> usize {
    let visible = visible.max(1);
    if cursor_row < top {
        cursor_row
    } else if cursor_row >= top + visible {
        cursor_row + 1 - visible
    } else {
        top
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(text: &str, width: usize) -> Vec<&str> { wrap_line(text, width).into_iter().map(|(a, b)| &text[a..b]).collect() }

    #[test]
    fn short_and_empty_lines() {
        assert_eq!(pieces("", 10), [""]);
        assert_eq!(pieces("hello", 10), ["hello"]);
        assert_eq!(pieces("0123456789", 10), ["0123456789"]);
    }

    #[test]
    fn wraps_at_spaces() {
        // Audit: text past ~40 characters ran off-screen.
        assert_eq!(pieces("the quick brown fox jumps", 10), ["the quick ", "brown fox ", "jumps"]);
    }

    #[test]
    fn hard_breaks_long_words() {
        assert_eq!(pieces("abcdefghijklmnop", 5), ["abcde", "fghij", "klmno", "p"]);
    }

    #[test]
    fn wide_chars_and_boundaries() {
        assert_eq!(pieces("福福福福福", 4), ["福福", "福福", "福"]);
        assert_eq!(pieces("福", 1), ["福"]);
        assert_eq!(pieces("ééééé", 2), ["éé", "éé", "é"]);
    }

    #[test]
    fn cursor_rows_and_vertical_motion() {
        let mut b = TextBuffer::from_text("aaaa bbbb cccc\nshort");
        let rows = layout(b.lines(), 5);
        assert_eq!(rows.len(), 4);
        b.set_cursor(0, 7); // in "bbbb"
        assert_eq!(cursor_position(&rows, b.lines(), b.cursor()), (1, 2));
        move_vertical(&mut b, 5, 1);
        assert_eq!(b.cursor(), Cursor { line: 0, col: 12 });
        move_vertical(&mut b, 5, 1);
        assert_eq!(b.cursor(), Cursor { line: 1, col: 2 });
        move_vertical(&mut b, 5, -1);
        move_vertical(&mut b, 5, -1);
        move_vertical(&mut b, 5, -1);
        assert_eq!(b.cursor(), Cursor { line: 0, col: 2 });
        move_vertical(&mut b, 5, -1); // top: no-op
        assert_eq!(b.cursor(), Cursor { line: 0, col: 2 });
    }

    #[test]
    fn cursor_at_end_of_wrapped_line() {
        let b = TextBuffer::from_text("abcdefgh");
        let rows = layout(b.lines(), 4);
        let mut b2 = b.clone();
        b2.set_cursor(0, 8);
        assert_eq!(cursor_position(&rows, b2.lines(), b2.cursor()), (1, 4));
        b2.set_cursor(0, 4);
        assert_eq!(cursor_position(&rows, b2.lines(), b2.cursor()), (1, 0), "wrap point belongs to next row");
    }

    #[test]
    fn vertical_motion_never_splits_chars() {
        let mut b = TextBuffer::from_text("ab福cd\n福福福");
        for _ in 0..6 {
            move_vertical(&mut b, 3, 1);
            let c = b.cursor();
            assert!(b.lines()[c.line].is_char_boundary(c.col));
        }
        for _ in 0..6 {
            move_vertical(&mut b, 3, -1);
            let c = b.cursor();
            assert!(b.lines()[c.line].is_char_boundary(c.col));
        }
    }

    #[test]
    fn scrolling() {
        assert_eq!(scroll_to(0, 5, 3), 3);
        assert_eq!(scroll_to(4, 2, 3), 2);
        assert_eq!(scroll_to(2, 3, 3), 2);
    }
}
