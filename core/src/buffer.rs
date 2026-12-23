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
    done: Vec<Step>,
    undone: Vec<Step>,
    /// Steps of the same group may be joined, or belong together.
    group: u32,
    /// For each line, what it measures when wrapped, so that a key press only
    /// has to look at the line it changed.
    sizes: Vec<Size>,
    /// The width the rows were counted for.
    wrapped_at: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Size {
    /// Rows on the screen; 0 = not counted yet.
    rows: u32,
    words: u32,
}

/// One change, enough to take it back or do it again.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    group: u32,
    /// Part of a replace-all: undone with the rest of its group.
    many: bool,
    at: Cursor,
    removed: String,
    inserted: String,
    before: Cursor,
}

impl Step {
    fn size(&self) -> usize { self.removed.len() + self.inserted.len() + core::mem::size_of::<Step>() }
}

/// Bytes of undo history kept.
const MAX_HISTORY: usize = 128 * 1024;

impl Default for TextBuffer {
    fn default() -> Self { Self::new() }
}

impl TextBuffer {
    pub fn new() -> Self { Self::from_text("") }

    /// Split on `'\n'` (not `lines()`, which drops a trailing empty line).
    pub fn from_text(text: &str) -> Self {
        let lines: Vec<String> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect();
        let sizes = vec![Size::default(); lines.len()];
        Self { lines, cursor: Cursor::default(), modified: false, done: Vec::new(), undone: Vec::new(), group: 0, sizes, wrapped_at: 0 }
    }

    /// Count the rows and words of every line that changed since last time.
    pub fn measure(&mut self, width: usize) {
        if width != self.wrapped_at {
            self.wrapped_at = width;
            self.sizes.iter_mut().for_each(|s| s.rows = 0);
        }
        for (s, text) in self.sizes.iter_mut().zip(&self.lines).filter(|(s, _)| s.rows == 0) {
            *s = Size { rows: crate::wrap::wrap_line(text, width).len() as u32, words: text.split_whitespace().count() as u32 };
        }
    }

    /// Rows line `i` takes when wrapped at `width`.
    pub fn rows_of(&self, i: usize, width: usize) -> usize {
        match self.sizes[i].rows {
            n if n > 0 && width == self.wrapped_at => n as usize,
            _ => crate::wrap::wrap_line(&self.lines[i], width).len(),
        }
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
        let mut b = [0; 4];
        self.edit(self.cursor, self.cursor, ch.encode_utf8(&mut b));
    }

    pub fn delete_back(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col > 0 {
            self.edit(Cursor { line, col: prev_boundary(&self.lines[line], col) }, self.cursor, "");
        } else if line > 0 {
            self.edit(Cursor { line: line - 1, col: self.lines[line - 1].len() }, self.cursor, "");
        }
    }

    pub fn delete_forward(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col < self.lines[line].len() {
            self.edit(self.cursor, Cursor { line, col: next_boundary(&self.lines[line], col) }, "");
        } else if line + 1 < self.lines.len() {
            self.edit(self.cursor, Cursor { line: line + 1, col: 0 }, "");
        }
    }

    pub fn newline(&mut self) { self.edit(self.cursor, self.cursor, "\n"); }

    /// Put `with` in place of the text from `from` to `to`, as one step to undo.
    pub fn replace(&mut self, from: Cursor, to: Cursor, with: &str) {
        self.group += 1;
        self.edit(from, to, with);
        self.group += 1;
    }

    /// Replace every one of these stretches (in order, not overlapping) as
    /// one step to undo.
    pub fn replace_all(&mut self, found: &[(Cursor, usize)], with: &str) {
        self.group += 1;
        for (at, end) in found.iter().rev() {
            let before = self.cursor;
            let removed = self.swap(*at, Cursor { line: at.line, col: *end }, with);
            self.done.push(Step { group: self.group, many: true, at: *at, removed, inserted: with.to_string(), before });
        }
        if !found.is_empty() {
            self.modified = true;
            self.undone.clear();
            self.trim_history();
        }
        self.group += 1;
    }

    /// Every change to the text goes through here, so that it can be undone.
    fn edit(&mut self, from: Cursor, to: Cursor, with: &str) {
        let before = self.cursor;
        let removed = self.swap(from, to, with);
        self.modified = true;
        self.undone.clear();
        if let Some(last) = self.done.last_mut().filter(|s| s.group == self.group) {
            let end = advance(last.at, &last.inserted);
            // Letters typed one after the other are undone a word at a time...
            let same_word = !last.inserted.ends_with(char::is_whitespace) || with.starts_with(' ');
            if removed.is_empty() && last.removed.is_empty() && from == end && with != "\n" && same_word {
                last.inserted.push_str(with);
                return;
            }
            // ... and so are letters deleted in a row.
            if with.is_empty() && last.inserted.is_empty() && to == last.at && removed != "\n" && !last.removed.starts_with(char::is_whitespace) {
                last.removed.insert_str(0, &removed);
                last.at = from;
                return;
            }
        }
        self.done.push(Step { group: self.group, many: false, at: from, removed, inserted: with.to_string(), before });
        self.trim_history();
    }

    /// Forget the oldest steps when they hold too much.
    fn trim_history(&mut self) {
        let mut size: usize = self.done.iter().map(Step::size).sum();
        // The newest step always stays, whatever its size.
        let mut drop = 0;
        while size > MAX_HISTORY && drop + 1 < self.done.len() {
            size -= self.done[drop].size();
            drop += 1;
        }
        // Never half of a replace-all.
        while drop > 0 && drop < self.done.len() && self.done[drop].group == self.done[drop - 1].group && self.done[drop].many {
            drop += 1;
        }
        self.done.drain(..drop.min(self.done.len()));
    }

    /// Change the text without recording it. Returns what was there.
    fn swap(&mut self, from: Cursor, to: Cursor, with: &str) -> String {
        let tail = self.lines[to.line].split_off(to.col);
        let removed = if from.line == to.line {
            self.lines[from.line].split_off(from.col)
        } else {
            let first = self.lines[from.line].split_off(from.col);
            let rest: Vec<String> = self.lines.drain(from.line + 1..=to.line).collect();
            self.sizes.drain(from.line + 1..=to.line);
            format!("{first}\n{}", rest.join("\n"))
        };
        let mut at = from.line;
        self.sizes[at] = Size::default();
        for (n, part) in with.split('\n').enumerate() {
            if n > 0 {
                at += 1;
                self.lines.insert(at, String::new());
                self.sizes.insert(at, Size::default());
            }
            self.lines[at].push_str(part);
        }
        self.cursor = Cursor { line: at, col: self.lines[at].len() };
        self.lines[at].push_str(&tail);
        removed
    }

    pub fn can_undo(&self) -> bool { !self.done.is_empty() }

    pub fn can_redo(&self) -> bool { !self.undone.is_empty() }

    /// Take back the last step. False if there is none.
    pub fn undo(&mut self) -> bool {
        let Some(group) = self.done.last().map(|s| (s.group, s.many)) else { return false };
        while let Some(s) = self.done.pop() {
            self.swap(s.at, advance(s.at, &s.inserted), &s.removed);
            self.cursor = s.before;
            self.undone.push(s);
            if !group.1 || self.done.last().map(|s| s.group) != Some(group.0) {
                break;
            }
        }
        self.group += 1;
        self.modified = true;
        true
    }

    /// Do again what was undone last. False if there is nothing.
    pub fn redo(&mut self) -> bool {
        let Some(group) = self.undone.last().map(|s| (s.group, s.many)) else { return false };
        while let Some(s) = self.undone.pop() {
            self.swap(s.at, advance(s.at, &s.removed), &s.inserted);
            self.done.push(s);
            if !group.1 || self.undone.last().map(|s| s.group) != Some(group.0) {
                break;
            }
        }
        self.group += 1;
        self.modified = true;
        true
    }

    /// Every place `query` occurs, whatever the case: where it starts and the
    /// byte offset in the line where it ends.
    pub fn find_all(&self, query: &str) -> Vec<(Cursor, usize)> {
        let want: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        let mut out = Vec::new();
        if want.is_empty() {
            return out;
        }
        for (line, text) in self.lines.iter().enumerate() {
            let mut col = 0;
            while col < text.len() {
                match match_len(&text[col..], &want) {
                    Some(n) => {
                        out.push((Cursor { line, col }, col + n));
                        col += n;
                    }
                    None => col = next_boundary(text, col),
                }
            }
        }
        out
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

    /// Take back everything there is to take back.
    pub fn undo_all(&mut self) -> bool {
        let mut any = false;
        while self.undo() {
            any = true;
        }
        any
    }

    pub fn line_count(&self) -> usize { self.lines.len() }

    pub fn word_count(&self) -> usize {
        self.sizes
            .iter()
            .zip(&self.lines)
            .map(|(s, l)| if s.rows > 0 { s.words as usize } else { l.split_whitespace().count() })
            .sum()
    }

    /// Characters (not bytes), counting each line break as one.
    pub fn char_count(&self) -> usize {
        self.lines.iter().map(|l| l.chars().count()).sum::<usize>() + self.lines.len() - 1
    }

    pub fn byte_count(&self) -> usize { self.lines.iter().map(|l| l.len() + 1).sum::<usize>() - 1 }

    pub fn is_blank(&self) -> bool { self.lines.iter().all(|l| l.trim().is_empty()) }

    /// Append at the very end (typewriter mode); the cursor follows.
    pub fn append_char(&mut self, ch: char) {
        let last = self.lines.len() - 1;
        self.lines[last].push(ch);
        self.sizes[last] = Size::default();
        self.cursor = Cursor { line: last, col: self.lines[last].len() };
        self.modified = true;
    }

    pub fn append_newline(&mut self) {
        self.lines.push(String::new());
        self.sizes.push(Size::default());
        self.cursor = Cursor { line: self.lines.len() - 1, col: 0 };
        self.modified = true;
    }
}

/// Bytes of `text` that `want` (lowercase) covers from the start, if it does.
fn match_len(text: &str, want: &[char]) -> Option<usize> {
    let mut want = want.iter();
    for (i, c) in text.char_indices() {
        for l in c.to_lowercase() {
            if want.next() != Some(&l) {
                return None;
            }
        }
        if want.len() == 0 {
            return Some(i + c.len_utf8());
        }
    }
    None
}

/// Where the text put in at `at` ends.
fn advance(at: Cursor, text: &str) -> Cursor {
    match text.rfind('\n') {
        None => Cursor { line: at.line, col: at.col + text.len() },
        Some(i) => Cursor { line: at.line + text.matches('\n').count(), col: text.len() - i - 1 },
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

    #[test]
    fn undo_goes_back_a_word_at_a_time() {
        let mut b = TextBuffer::from_text("");
        "one two\nthree".chars().for_each(|c| if c == '\n' { b.newline() } else { b.insert_char(c) });
        for want in ["one two\n", "one two", "one ", ""] {
            assert!(b.undo());
            assert_eq!(b.text(), want);
        }
        assert!(!b.undo());
        while b.redo() {}
        assert_eq!(b.text(), "one two\nthree");
        assert_eq!(b.cursor(), Cursor { line: 1, col: 5 });
        b.undo();
        b.insert_char('x');
        assert!(!b.redo(), "a new change drops what was undone");
    }

    #[test]
    fn replace_all_is_one_step() {
        let mut b = TextBuffer::from_text("Cat cat\nconCATenate \u{130}x");
        let found = b.find_all("cat");
        assert_eq!(found.len(), 3);
        b.replace_all(&found, "a\u{e9}");
        assert_eq!(b.text(), "a\u{e9} a\u{e9}\ncona\u{e9}enate \u{130}x");
        b.undo();
        assert_eq!(b.text(), "Cat cat\nconCATenate \u{130}x");
        b.redo();
        assert_eq!(b.find_all("A\u{c9}").len(), 3);
        assert_eq!(TextBuffer::from_text("aaaa").find_all("aa").len(), 2);
        assert!(b.find_all("").is_empty());
    }

    /// Random editing against a plain string, then all the way back and forth.
    #[test]
    fn random_edits_match_a_plain_string_and_undo() {
        let mut x = 88_172_645_463_325_252u64;
        let mut next = move |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 16) as usize % n
        };
        for _ in 0..60 {
            let start = "ab \u{e9}\u{1f600}\n\nlong line here\nend";
            let mut b = TextBuffer::from_text(start);
            let mut plain = start.to_string();
            for _ in 0..200 {
                let at: usize = b.lines()[..b.cursor().line].iter().map(|l| l.len() + 1).sum::<usize>() + b.cursor().col;
                match next(9) {
                    0..=2 => {
                        let c = ['a', ' ', '\u{4e2d}', 'z'][next(4)];
                        b.insert_char(c);
                        plain.insert(at, c);
                    }
                    3 => {
                        b.newline();
                        plain.insert(at, '\n');
                    }
                    4 | 5 => {
                        b.delete_back();
                        if at > 0 {
                            plain.remove(prev_boundary(&plain, at));
                        }
                    }
                    6 => {
                        b.delete_forward();
                        if at < plain.len() {
                            plain.remove(at);
                        }
                    }
                    7 => b.set_cursor(next(6), next(12)),
                    _ => {
                        let f = b.find_all("a");
                        if next(4) == 0 {
                            b.replace_all(&f, "ba");
                            plain = plain.replace('a', "ba");
                        }
                    }
                }
                assert_eq!(b.text(), plain);
            }
            while b.undo() {}
            assert_eq!(b.text(), start);
            while b.redo() {}
            assert_eq!(b.text(), plain);
        }
    }

    #[test]
    fn history_is_bounded() {
        let mut b = TextBuffer::from_text("");
        for i in 0..5000 {
            b.insert_char(if i % 2 == 0 { 'a' } else { ' ' });
        }
        assert!(b.done.iter().map(Step::size).sum::<usize>() <= MAX_HISTORY);
        let all = TextBuffer::from_text(&"a".repeat(9000));
        let mut b = all.clone();
        let f = b.find_all("a");
        b.replace_all(&f, "b");
        while b.undo() {}
        assert!(b.text() == all.text() || !b.text().contains('a'), "never half undone");
    }
}
