//! Drawing. Sizes come from the canvas. Editing uses the monospace font so the
//! caret lands where the text is (0.2 drew it at `byte_col * 8` over a
//! proportional font).

use core::fmt::Write;

use gam::menu::*;
use gam::GlyphStyle;
use precursor_appkit::layout::rows_that_fit;
use precursor_appkit::screen::{Screen, MARGIN};
use writer_core::app::{RowView, EXPORT_ITEMS, HOME_ITEMS};
use writer_core::library::Kv;
use writer_core::markdown::LineKind;
use writer_core::text::{group_thousands, truncate_chars};
use writer_core::{ScreenId, Writer};

/// Monospace advance: 7 px glyphs plus 1 px kerning (blitstr2 `mono`).
const CELL_W: isize = 8;
const GUTTER_PX: isize = writer_core::app::GUTTER as isize * CELL_W;

fn plain_text(screen: &Screen, tl: Point, br: Point, style: GlyphStyle, text: &str) -> isize {
    let mut tv = TextView::new(screen.gid(), TextBounds::BoundingBox(Rectangle::new(tl, br)));
    tv.style = style;
    tv.clear_area = false;
    tv.draw_border = false;
    tv.ellipsis = true;
    tv.margin = Point::new(0, 0);
    write!(tv.text, "{text}").ok();
    screen.gam().post_textview(&mut tv).ok();
    tv.bounds_computed.map(|r| r.br.y - r.tl.y).unwrap_or(br.y - tl.y)
}

fn list(screen: &Screen, top: isize, bottom: isize, items: &[String], selected: usize) {
    let row_h = screen.line_height(GlyphStyle::Regular) + 4;
    let visible = rows_that_fit(bottom - top, row_h).max(1);
    let state = precursor_appkit::layout::ListState {
        selected,
        top: if selected >= visible { selected + 1 - visible } else { 0 },
    };
    screen.list(top, bottom, items, &state);
}

fn footer_for(w: &Writer<impl Kv>) -> &'static str {
    if w.confirm().is_some() {
        return "";
    }
    if w.menu().is_some() {
        return "↑↓ and Enter, or press the letter  F4 close";
    }
    match w.screen() {
        ScreenId::Home => "Enter open  F1 menu  F4 leave",
        ScreenId::Docs => "Enter open  n new  d delete  F1 menu  F4 back",
        ScreenId::Editor | ScreenId::Journal => "F1 menu  F2 preview  F3 save  F4 back",
        ScreenId::Preview => "↑↓ scroll  ←→ page  F1 menu  F2 edit  F3 save",
        ScreenId::Search => "type  Enter search/open  ↑↓  F4 back",
        ScreenId::Typewriter => "type forward only  F1 menu  F4 finish",
        ScreenId::Summary => "Enter save  d discard  k keep draft  F4 continue",
        ScreenId::Settings => "↑↓ choose  Enter change  F4 back",
        ScreenId::Help => "F4 / Backspace close",
        ScreenId::Rename => "type  Enter rename  F4 cancel",
        ScreenId::Export => "↑↓ choose  Enter export  F4 back",
        ScreenId::Exporting => "F4 cancel",
        ScreenId::Find => "Enter find  F3 replace all  F4 back",
        ScreenId::Outline => "↑↓ choose  Enter go there  F4 back",
    }
}

fn title_for(w: &Writer<impl Kv>) -> String {
    let star = if w.buffer().modified { " *" } else { "" };
    match w.screen() {
        ScreenId::Home => "Writer".into(),
        ScreenId::Docs => format!("Documents ({})", w.docs().len()),
        ScreenId::Editor | ScreenId::Rename | ScreenId::Export | ScreenId::Exporting => {
            format!("{}{star}", truncate_chars(w.doc_name(), 30))
        }
        ScreenId::Preview if w.preview_of_journal() => format!("{}{star}", w.journal_date()),
        ScreenId::Preview => format!("{}{star}", truncate_chars(w.doc_name(), 30)),
        ScreenId::Find => "Find and replace".into(),
        ScreenId::Outline => "Go to".into(),
        ScreenId::Journal => {
            format!("Journal {} {}{star}", writer_core::dates::weekday_of(w.journal_date()), w.journal_date())
        }
        ScreenId::Search => "Search journal".into(),
        ScreenId::Typewriter => "Typewriter".into(),
        ScreenId::Summary => "Session done".into(),
        ScreenId::Settings => "Settings".into(),
        ScreenId::Help => "Help".into(),
    }
}

pub fn draw<K: Kv>(screen: &Screen, w: &mut Writer<K>) {
    screen.clear();
    let top = screen.header(&title_for(w));
    let mut bottom = screen.footer(footer_for(w));
    let small = screen.line_height(GlyphStyle::Small);
    let width = screen.size().x;

    // Status line: message, or counts on editing screens.
    let progress = w.progress().filter(|_| w.screen() != ScreenId::Summary);
    let counts = progress.map(|(n, goal)| match (n, goal) {
        (n, Some(g)) if n >= g => format!("{} words. That's your {} done!", group_thousands(n), group_thousands(g)),
        (n, Some(g)) => format!("{} of {} words", group_thousands(n), group_thousands(g)),
        (1, None) => "1 word".into(),
        (n, None) => format!("{} words", group_thousands(n)),
    });
    if let Some((n, Some(goal))) = progress {
        // A thin bar that fills up.
        bottom -= 6;
        let (l, r) = (MARGIN, width - MARGIN);
        screen.line(Point::new(l, bottom + 2), Point::new(r, bottom + 2));
        let len = (r - l) * n.min(goal) as isize / goal as isize;
        if len > 0 {
            screen.fill(Point::new(l, bottom), Point::new(l + len, bottom + 3), PixelColor::Dark);
        }
    }
    let status = if !w.status().is_empty() { Some(w.status().to_string()) } else { counts };
    if let Some(s) = status {
        bottom -= small + 2;
        plain_text(screen, Point::new(MARGIN, bottom), Point::new(width - MARGIN, bottom + small), GlyphStyle::Small, &s);
    }

    match w.screen() {
        ScreenId::Home => {
            let (bold, gap) = (screen.line_height(GlyphStyle::Bold), 20);
            let row_h = (bold + small + 2 * gap).min((bottom - top) / HOME_ITEMS.len() as isize);
            for (i, (name, detail)) in w.home_items().iter().enumerate() {
                let y = top + 4 + i as isize * row_h;
                let mark = if i == w.home_selected() { "▸ " } else { "  " };
                plain_text(screen, Point::new(MARGIN + 2, y + gap / 2), Point::new(width - MARGIN, y + gap / 2 + bold), GlyphStyle::Bold, &format!("{mark}{name}"));
                let y2 = y + gap / 2 + bold + 2;
                plain_text(screen, Point::new(MARGIN + 18, y2), Point::new(width - MARGIN, y2 + small), GlyphStyle::Small, detail);
                if i == w.home_selected() {
                    screen.frame(Point::new(2, y), Point::new(width - 3, y + row_h - 4), 2);
                }
            }
        }
        ScreenId::Docs => {
            if w.docs().is_empty() {
                plain_text(screen, Point::new(MARGIN, top + 8), Point::new(width - MARGIN, bottom), GlyphStyle::Regular, "No documents yet. Press n to start one.");
            } else {
                let items: Vec<String> = w.docs().iter().map(|d| truncate_chars(d, 36)).collect();
                // The list, and under it how the marked one begins.
                let reg = screen.line_height(GlyphStyle::Regular);
                let split = bottom - 9 * reg;
                list(screen, top, split, &items, w.docs_selected());
                if let Some((words, start)) = w.docs_peek() {
                    let mut y = split + 4;
                    screen.line(Point::new(MARGIN, y), Point::new(width - MARGIN, y));
                    y += 6;
                    let n = if words == 1 { "1 word".into() } else { format!("{} words", group_thousands(words)) };
                    plain_text(screen, Point::new(MARGIN, y), Point::new(width - MARGIN, y + small), GlyphStyle::Small, &n);
                    y += small + 4;
                    plain_text(screen, Point::new(MARGIN, y), Point::new(width - MARGIN, bottom), GlyphStyle::Regular, start);
                }
            }
        }
        ScreenId::Editor | ScreenId::Journal | ScreenId::Typewriter => {
            let row_h = screen.line_height(GlyphStyle::Monospace);
            let numbers = w.config().show_line_numbers && w.screen() != ScreenId::Typewriter;
            let text_x = MARGIN + if numbers { GUTTER_PX } else { 0 };
            let cols = ((width - MARGIN - text_x) / CELL_W).max(4) as usize + if numbers { writer_core::app::GUTTER } else { 0 };
            let rows = ((bottom - top) / row_h).max(1) as usize;
            w.set_geometry(cols, rows);
            draw_rows(screen, top, row_h, text_x, &w.edit_rows());
        }
        ScreenId::Preview => draw_preview(screen, top, bottom, w),
        ScreenId::Search => {
            let reg = screen.line_height(GlyphStyle::Regular);
            plain_text(screen, Point::new(MARGIN, top), Point::new(width - MARGIN, top + reg), GlyphStyle::Regular, &format!("Find: {}_", w.query()));
            let items: Vec<String> =
                w.results().iter().map(|(d, l)| format!("{d}  {}", truncate_chars(l.trim(), 26))).collect();
            if !items.is_empty() {
                list(screen, top + reg + 6, bottom, &items, w.results_selected());
            }
        }
        ScreenId::Summary => {
            let (words, chars, lines) = w.summary();
            let text = format!(
                "Words: {}\nCharacters: {}\nLines: {}\n\nEnter  save as a document\nd  discard\nk  keep the draft for later\nF4  keep typing",
                group_thousands(words),
                group_thousands(chars),
                group_thousands(lines)
            );
            plain_text(screen, Point::new(MARGIN, top + 8), Point::new(width - MARGIN, bottom), GlyphStyle::Regular, &text);
        }
        ScreenId::Settings => list(screen, top, bottom, &w.settings_rows(), w.settings_selected()),
        ScreenId::Help => {
            plain_text(screen, Point::new(MARGIN, top + 4), Point::new(width - MARGIN, bottom), GlyphStyle::Regular, w.help_text());
        }
        ScreenId::Rename => {
            let text = format!("Rename \"{}\"\n\nNew name:\n{}_", w.doc_name(), w.rename_input());
            plain_text(screen, Point::new(MARGIN, top + 8), Point::new(width - MARGIN, bottom), GlyphStyle::Regular, &text);
        }
        ScreenId::Find => {
            let reg = screen.line_height(GlyphStyle::Regular);
            let (find, with, field) = w.find_fields();
            let mut y = top + 8;
            for (i, (label, text)) in [("Find", find), ("Replace with", with)].into_iter().enumerate() {
                plain_text(screen, Point::new(MARGIN + 4, y), Point::new(width - MARGIN, y + small), GlyphStyle::Small, label);
                y += small + 2;
                let shown = format!("{text}{}", if i == field { "_" } else { "" });
                plain_text(screen, Point::new(MARGIN + 6, y + 4), Point::new(width - MARGIN - 4, y + 4 + reg), GlyphStyle::Regular, &shown);
                screen.frame(Point::new(MARGIN, y), Point::new(width - MARGIN, y + reg + 7), if i == field { 2 } else { 1 });
                y += reg + 18;
            }
            let hint = match w.find_count() {
                _ if find.is_empty() => "Capitals don't matter. ↑↓ changes the field.".to_string(),
                0 => "Not in this text.".to_string(),
                1 => "Found once.".to_string(),
                n => format!("Found {} times.", group_thousands(n)),
            };
            plain_text(screen, Point::new(MARGIN, y), Point::new(width - MARGIN, y + reg), GlyphStyle::Regular, &hint);
        }
        ScreenId::Outline => {
            let (items, selected) = w.outline();
            let items: Vec<String> = items.iter().map(|t| truncate_chars(t, 38)).collect();
            list(screen, top, bottom, &items, selected);
        }
        ScreenId::Export => {
            let items: Vec<String> = EXPORT_ITEMS.iter().map(|s| s.to_string()).collect();
            list(screen, top, bottom, &items, w.export_selected());
        }
        ScreenId::Exporting => {
            let text = match w.export_code() {
                Some(code) => format!(
                    "Waiting for a client on port {}.\n\nOn your computer run:\n  echo {code} | nc <device-ip> {}\n\nCode: {code}\n\nThe text is sent unencrypted on the local network. Gives up after 2 minutes or 3 wrong codes.",
                    writer_core::export::PORT,
                    writer_core::export::PORT
                ),
                None => "Starting export…".into(),
            };
            plain_text(screen, Point::new(MARGIN, top + 8), Point::new(width - MARGIN, bottom), GlyphStyle::Regular, &text);
        }
    }

    if let Some(menu) = w.menu() {
        let items: Vec<String> = menu.labels().iter().map(|s| s.to_string()).collect();
        let reg = screen.line_height(GlyphStyle::Regular) + 4;
        let h = reg * (items.len() as isize) + 12;
        // `list` always spans the screen, so the box around it does too.
        let tl = Point::new(0, top);
        let br = Point::new(width - 1, (top + h).min(bottom));
        screen.fill(tl, br, PixelColor::Light);
        screen.frame(tl, br, 2);
        list(screen, tl.y + 4, br.y - 4, &items, menu.selected);
        for (i, c) in menu.letters().iter().enumerate() {
            let y = tl.y + 6 + i as isize * reg;
            if y + reg <= br.y {
                plain_text(screen, Point::new(width - 34, y), Point::new(width - 14, y + reg - 4), GlyphStyle::Regular, &c.to_string());
            }
        }
        screen.frame(tl, br, 2);
    }
    if let Some(c) = w.confirm() {
        let tl = Point::new(MARGIN + 10, top + 40);
        let br = Point::new(width - MARGIN - 10, top + 180);
        screen.fill(tl, br, PixelColor::Light);
        screen.frame(tl, br, 2);
        plain_text(screen, Point::new(tl.x + 10, tl.y + 10), Point::new(br.x - 10, br.y - small - 14), GlyphStyle::Regular, &c.text);
        plain_text(screen, Point::new(tl.x + 10, br.y - small - 8), Point::new(br.x - 10, br.y - 4), GlyphStyle::Small, c.hint);
    }
    screen.flush();
}

fn draw_rows(screen: &Screen, top: isize, row_h: isize, text_x: isize, rows: &[RowView]) {
    let right = screen.size().x - MARGIN;
    for (i, r) in rows.iter().enumerate() {
        let y = top + i as isize * row_h;
        if let Some(n) = r.line_no {
            plain_text(screen, Point::new(MARGIN, y + 2), Point::new(text_x - 4, y + row_h), GlyphStyle::Small, &n.to_string());
        }
        if !r.text.is_empty() {
            plain_text(screen, Point::new(text_x, y), Point::new(right + CELL_W, y + row_h), GlyphStyle::Monospace, &r.text);
        }
        if let Some((from, to)) = r.found {
            let y = y + row_h - 2;
            screen.fill(Point::new(text_x + from as isize * CELL_W, y), Point::new(text_x + to as isize * CELL_W, y + 1), PixelColor::Dark);
        }
        if let Some(cell) = r.cursor {
            let x = text_x + cell as isize * CELL_W;
            screen.line(Point::new(x, y + 1), Point::new(x, y + row_h - 2));
        }
    }
}

fn draw_preview<K: Kv>(screen: &Screen, top: isize, bottom: isize, w: &Writer<K>) {
    let width = screen.size().x;
    let mut y = top + 2;
    for line in w.preview_lines() {
        if y >= bottom {
            break;
        }
        let (style, indent) = match line.kind {
            LineKind::Heading1 => (GlyphStyle::Large, 0),
            LineKind::Heading2 | LineKind::Heading3 => (GlyphStyle::Bold, 0),
            LineKind::CodeBlock => (GlyphStyle::Monospace, 12),
            LineKind::BlockQuote => (GlyphStyle::Regular, 14),
            LineKind::UnorderedList | LineKind::OrderedList => (GlyphStyle::Regular, 22),
            _ => (GlyphStyle::Regular, 0),
        };
        match line.kind {
            LineKind::Empty => {
                y += screen.line_height(GlyphStyle::Regular) / 2;
                continue;
            }
            LineKind::HorizontalRule => {
                let mid = y + 6;
                screen.line(Point::new(MARGIN, mid), Point::new(width - MARGIN, mid));
                y += 14;
                continue;
            }
            _ => {}
        }
        if let Some(m) = &line.marker {
            plain_text(screen, Point::new(MARGIN + 4, y), Point::new(MARGIN + indent, y + screen.line_height(style)), style, m);
        }
        let used = plain_text(screen, Point::new(MARGIN + indent, y), Point::new(width - MARGIN, bottom), style, &line.text)
            .max(screen.line_height(style) - 4);
        if line.kind == LineKind::BlockQuote {
            screen.line(Point::new(MARGIN + 4, y), Point::new(MARGIN + 4, y + used));
        }
        y += used + 4;
    }
}
