//! Line-based text buffer with a UTF-8-safe cursor.
//!
//! `Cursor::col` is a **byte** offset into the line and is always on a char
//! boundary: every movement steps by whole characters, and vertical movement
//! re-snaps to a boundary. Version 0.2 moved the byte offset by 1 per
//! character, so typing `😊` then any key panicked with "not a char boundary".

use crate::text::cells;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    /// Byte offset into `lines[line]`, always on a char boundary.
    pub col: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBuffer {
    lines: Vec<String>,
    cursor: Cursor,
    pub modified: bool,
}

impl Default for TextBuffer {
    fn default() -> Self { Self::new() }
}

impl TextBuffer {
    pub fn new() -> Self { Self { lines: vec![String::new()], cursor: Cursor::default(), modified: false } }

    /// Split on `'\n'` (not `lines()`, which drops a trailing empty line).
    pub fn from_text(text: &str) -> Self {
        let lines: Vec<String> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect();
        Self { lines, cursor: Cursor::default(), modified: false }
    }

    pub fn lines(&self) -> &[String] { &self.lines }

    pub fn cursor(&self) -> Cursor { self.cursor }

    /// Place the cursor, clamped to the text and snapped back to a char boundary.
    pub fn set_cursor(&mut self, line: usize, col: usize) {
        let line = line.min(self.lines.len() - 1);
        let text = &self.lines[line];
        let mut col = col.min(text.len());
        while !text.is_char_boundary(col) {
            col -= 1;
        }
        self.cursor = Cursor { line, col };
    }

    fn line(&self) -> &str { &self.lines[self.cursor.line] }

    pub fn insert_char(&mut self, ch: char) {
        let Cursor { line, col } = self.cursor;
        self.lines[line].insert(col, ch);
        self.cursor.col += ch.len_utf8();
        self.modified = true;
    }

    pub fn delete_back(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col > 0 {
            let prev = prev_boundary(&self.lines[line], col);
            self.lines[line].replace_range(prev..col, "");
            self.cursor.col = prev;
            self.modified = true;
        } else if line > 0 {
            let current = self.lines.remove(line);
            self.cursor.line -= 1;
            self.cursor.col = self.lines[line - 1].len();
            self.lines[line - 1].push_str(&current);
            self.modified = true;
        }
    }

    pub fn delete_forward(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col < self.lines[line].len() {
            let next = next_boundary(&self.lines[line], col);
            self.lines[line].replace_range(col..next, "");
            self.modified = true;
        } else if line + 1 < self.lines.len() {
            let next = self.lines.remove(line + 1);
            self.lines[line].push_str(&next);
            self.modified = true;
        }
    }

    pub fn newline(&mut self) {
        let Cursor { line, col } = self.cursor;
        let rest = self.lines[line].split_off(col);
        self.lines.insert(line + 1, rest);
        self.cursor = Cursor { line: line + 1, col: 0 };
        self.modified = true;
    }

    pub fn move_left(&mut self) {
        if self.cursor.col > 0 {
            self.cursor.col = prev_boundary(self.line(), self.cursor.col);
        } else if self.cursor.line > 0 {
            self.cursor.line -= 1;
            self.cursor.col = self.line().len();
        }
    }

    pub fn move_right(&mut self) {
        if self.cursor.col < self.line().len() {
            self.cursor.col = next_boundary(self.line(), self.cursor.col);
        } else if self.cursor.line + 1 < self.lines.len() {
            self.cursor.line += 1;
            self.cursor.col = 0;
        }
    }

    /// Logical-line up/down keeping the display column (in cells).
    pub fn move_up(&mut self) {
        if self.cursor.line > 0 {
            let goal = cells(&self.line()[..self.cursor.col]);
            self.cursor.line -= 1;
            self.cursor.col = byte_at_cell(self.line(), goal);
        }
    }

    pub fn move_down(&mut self) {
        if self.cursor.line + 1 < self.lines.len() {
            let goal = cells(&self.line()[..self.cursor.col]);
            self.cursor.line += 1;
            self.cursor.col = byte_at_cell(self.line(), goal);
        }
    }

    pub fn move_home(&mut self) { self.cursor.col = 0; }

    pub fn move_end(&mut self) { self.cursor.col = self.line().len(); }

    pub fn text(&self) -> String { self.lines.join("\n") }

    pub fn line_count(&self) -> usize { self.lines.len() }

    pub fn word_count(&self) -> usize { self.lines.iter().flat_map(|l| l.split_whitespace()).count() }

    /// Characters (not bytes), counting each line break as one.
    pub fn char_count(&self) -> usize {
        self.lines.iter().map(|l| l.chars().count()).sum::<usize>() + self.lines.len() - 1
    }

    pub fn is_blank(&self) -> bool { self.lines.iter().all(|l| l.trim().is_empty()) }

    /// Append at the very end (typewriter mode); the cursor follows.
    pub fn append_char(&mut self, ch: char) {
        let last = self.lines.len() - 1;
        self.lines[last].push(ch);
        self.cursor = Cursor { line: last, col: self.lines[last].len() };
        self.modified = true;
    }

    pub fn append_newline(&mut self) {
        self.lines.push(String::new());
        self.cursor = Cursor { line: self.lines.len() - 1, col: 0 };
        self.modified = true;
    }
}

fn prev_boundary(s: &str, col: usize) -> usize { s[..col].char_indices().next_back().map(|(i, _)| i).unwrap_or(0) }

fn next_boundary(s: &str, col: usize) -> usize { s[col..].chars().next().map(|c| col + c.len_utf8()).unwrap_or(col) }

/// Byte offset of the char that starts at or before display cell `goal`.
pub fn byte_at_cell(s: &str, goal: usize) -> usize {
    let mut used = 0;
    for (i, c) in s.char_indices() {
        let w = crate::text::cell_width(c);
        if used + w > goal {
            return i;
        }
        used += w;
    }
    s.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> TextBuffer {
        let mut b = TextBuffer::new();
        for c in s.chars() {
            if c == '\n' {
                b.newline();
            } else {
                b.insert_char(c);
            }
        }
        b
    }

    #[test]
    fn emoji_then_letter_does_not_panic() {
        // Audit: Shift+. types 😊 on the stock keymap; the next key panicked.
        let b = typed("😊a");
        assert_eq!(b.text(), "😊a");
        assert_eq!(b.cursor().col, "😊a".len());
    }

    #[test]
    fn accent_then_backspace() {
        let mut b = typed("é");
        b.delete_back();
        assert_eq!(b.text(), "");
        assert_eq!(b.cursor().col, 0);
    }

    #[test]
    fn cjk_then_enter() {
        let mut b = typed("福");
        b.newline();
        assert_eq!(b.lines(), ["福", ""]);
        b.move_left();
        b.move_left();
        b.newline();
        assert_eq!(b.lines(), ["", "福", ""]);
    }

    #[test]
    fn loaded_text_moving_right_through_accents() {
        // Audit: load "héllo", Right, Right, type -> panic.
        let mut b = TextBuffer::from_text("héllo");
        b.move_right();
        b.move_right();
        b.insert_char('X');
        assert_eq!(b.text(), "héXllo");
        b.move_left();
        b.move_left();
        b.delete_back();
        assert_eq!(b.text(), "éXllo");
    }

    #[test]
    fn down_onto_shorter_accented_line_snaps_to_boundary() {
        let mut b = TextBuffer::from_text("abcdef\néé");
        b.set_cursor(0, 3);
        b.move_down();
        // goal is 3 cells; "éé" has 2, so the cursor ends at its end
        assert_eq!(b.cursor(), Cursor { line: 1, col: "éé".len() });
        b.insert_char('!');
        assert_eq!(b.lines()[1], "éé!");
        let mut b = TextBuffer::from_text("aaaa\nxéy");
        b.set_cursor(0, 2);
        b.move_down();
        assert_eq!(b.cursor().col, 1 + 'é'.len_utf8()); // after "xé"
    }

    #[test]
    fn wide_chars_count_two_cells_vertically() {
        let mut b = TextBuffer::from_text("福福\nabcd");
        b.set_cursor(0, "福".len());
        b.move_down();
        assert_eq!(b.cursor().col, 2);
    }

    #[test]
    fn set_cursor_snaps_inside_char() {
        let mut b = TextBuffer::from_text("é");
        b.set_cursor(0, 1);
        assert_eq!(b.cursor().col, 0);
        b.set_cursor(9, 99);
        assert_eq!(b.cursor(), Cursor { line: 0, col: 2 });
    }

    #[test]
    fn delete_forward_multibyte() {
        let mut b = TextBuffer::from_text("a😊b");
        b.set_cursor(0, 1);
        b.delete_forward();
        assert_eq!(b.text(), "ab");
    }

    #[test]
    fn trailing_blank_line_survives_round_trip() {
        // Audit: str::lines() dropped a trailing empty line per save/load.
        for text in ["a\n\n", "a\n", "\n", "", "x\r\ny"] {
            let b = TextBuffer::from_text(text);
            assert_eq!(b.text(), text.replace('\r', ""), "{:?}", text);
        }
    }

    #[test]
    fn char_count_counts_chars_not_bytes() {
        assert_eq!(TextBuffer::from_text("hi\nbye").char_count(), 6);
        assert_eq!(TextBuffer::from_text("福😊").char_count(), 2);
    }

    #[test]
    fn merge_lines_and_basic_editing() {
        let mut b = TextBuffer::from_text("hello\nworld");
        b.set_cursor(1, 0);
        b.delete_back();
        assert_eq!(b.lines(), ["helloworld"]);
        assert_eq!(b.cursor().col, 5);
        b.move_end();
        b.delete_forward();
        assert_eq!(b.text(), "helloworld");
        b.move_home();
        b.move_left();
        assert_eq!(b.cursor().col, 0);
        let mut b = TextBuffer::from_text("ab\ncd");
        b.set_cursor(0, 2);
        b.move_right();
        assert_eq!(b.cursor(), Cursor { line: 1, col: 0 });
        b.move_left();
        assert_eq!(b.cursor(), Cursor { line: 0, col: 2 });
        b.set_cursor(0, 2);
        b.delete_forward();
        assert_eq!(b.text(), "abcd");
    }

    #[test]
    fn word_count_and_blank() {
        let b = TextBuffer::from_text("hello world\nfoo bar baz");
        assert_eq!(b.word_count(), 5);
        assert!(TextBuffer::from_text(" \n\t").is_blank());
    }

    #[test]
    fn append_mode() {
        let mut b = TextBuffer::new();
        b.append_char('a');
        b.append_newline();
        b.append_char('福');
        assert_eq!(b.text(), "a\n福");
        assert!(b.modified);
    }
}
