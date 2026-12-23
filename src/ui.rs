//! Drawing. Sizes come from the canvas. Editing uses the monospace font so the
//! caret lands where the text is (0.2 drew it at `byte_col * 8` over a
//! proportional font).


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
/// Around the text when there is nothing else on the screen.
const PAGE_MARGIN: isize = 24;
const PAGE_TOP: isize = 16;
const GUTTER_PX: isize = writer_core::app::GUTTER as isize * CELL_W;

fn plain_text(screen: &Screen, tl: Point, br: Point, style: GlyphStyle, text: &str) -> isize {
    screen.text_in(tl, br, style, text)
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
        ScreenId::Docs => "Enter open  n new  / search  d delete  F4 back",
        ScreenId::Editor | ScreenId::Journal => "F1 menu  F2 preview  F3 save  F4 back",
        ScreenId::Preview => "↑↓ scroll  ←→ page  F1 menu  F2 write here",
        ScreenId::Search if w.searched() => "↑↓ choose  Enter open  type to change  F4 back",
        ScreenId::Search => "Type a word, then Enter  F4 back",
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
        ScreenId::Search if w.searching_docs() => "Search all documents".into(),
        ScreenId::Search => "Search journal".into(),
        ScreenId::Typewriter => "Typewriter".into(),
        ScreenId::Summary => "Session done".into(),
        ScreenId::Settings => "Settings".into(),
        ScreenId::Help => "Help".into(),
    }
}

pub fn draw<K: Kv>(screen: &Screen, w: &mut Writer<K>) {
    screen.clear();
    // Just the page: no frame, wide margins, nothing that counts.
    let plain = w.plain();
    let (top, mut bottom) =
        if plain { (PAGE_TOP, screen.size().y - 12) } else { (screen.header(&title_for(w)), screen.footer(footer_for(w))) };
    let small = screen.line_height(GlyphStyle::Small);
    let width = screen.size().x;
    let margin = if plain { PAGE_MARGIN } else { MARGIN };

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
        if n >= goal {
            // Done: a little flag at the end.
            screen.fill(Point::new(r - 2, bottom - 8), Point::new(r - 1, bottom + 2), PixelColor::Dark);
            screen.fill_rects((0..4).map(|i| (Point::new(r - 10 + i, bottom - 8 + i), Point::new(r - 2, bottom - 8 + i))), PixelColor::Dark);
        }
        if len > 0 {
            screen.fill(Point::new(l, bottom), Point::new(l + len, bottom + 3), PixelColor::Dark);
        }
    }
    let status = match w.status() {
        "" if plain => None,
        "" if w.screen() == ScreenId::Preview => {
            let words = w.preview_words();
            let minutes = words.div_ceil(220).max(1);
            Some(format!("{}% read. {} words, about {minutes} minute{}.", w.preview_percent(), group_thousands(words), if minutes == 1 { "" } else { "s" }))
        }
        "" => counts,
        s => Some(s.to_string()),
    };
    if let Some(s) = status {
        bottom -= small + 2;
        plain_text(screen, Point::new(MARGIN, bottom), Point::new(width - MARGIN, bottom + small), GlyphStyle::Small, &s);
    }

    match w.screen() {
        ScreenId::Home => {
            let days = w.last_days(14).filter(|(d, _)| d.iter().any(|n| *n > 0));
            let (bold, gap) = (screen.line_height(GlyphStyle::Bold), if days.is_some() { 12 } else { 20 });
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
            if let Some((days, streak)) = days {
                written(screen, top + 10 + row_h * HOME_ITEMS.len() as isize, bottom, &days, streak);
            } else {
                feather(screen, width - 64, bottom - 78);
            }
        }
        ScreenId::Docs => {
            if w.docs_unread() {
                screen.para(top + 8, bottom, GlyphStyle::Regular, "Couldn't read your documents just now. Nothing was changed. Go back and open this again.");
            } else if w.docs().is_empty() {
                feather(screen, width / 2 - 24, top + 90);
                let y = top + 180;
                let reg = screen.line_height(GlyphStyle::Regular);
                screen.text_centered(Point::new(MARGIN, y), Point::new(width - MARGIN, y + reg), GlyphStyle::Bold, "A blank page");
                screen.text_centered(Point::new(MARGIN, y + reg + 4), Point::new(width - MARGIN, y + 2 * reg + 4), GlyphStyle::Regular, "Press n and start anywhere.");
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
            let numbers = w.numbers();
            let text_x = margin + if numbers { GUTTER_PX } else { 0 };
            let cols = ((width - margin - text_x) / CELL_W).max(4) as usize + if numbers { writer_core::app::GUTTER } else { 0 };
            let rows = ((bottom - top) / row_h).max(1) as usize;
            w.set_geometry(cols, rows);
            draw_rows(screen, top, row_h, text_x, &w.edit_rows());
        }
        ScreenId::Preview => {
            let shown = draw_preview(screen, top, bottom, w);
            w.set_preview_shown(shown);
        }
        ScreenId::Search => {
            let reg = screen.line_height(GlyphStyle::Regular);
            plain_text(screen, Point::new(MARGIN, top), Point::new(width - MARGIN, top + reg), GlyphStyle::Regular, &format!("Find: {}_", w.query()));
            screen.line(Point::new(MARGIN, top + reg + 2), Point::new(width - MARGIN, top + reg + 2));
            let (from, row) = (top + reg + 8, reg + small + 8);
            let fit = rows_that_fit(bottom - from, row).max(1);
            let sel = w.results_selected();
            let first = (sel + 1).saturating_sub(fit);
            for (i, (place, line, _)) in w.results().iter().enumerate().skip(first).take(fit) {
                let y = from + (i - first) as isize * row;
                plain_text(screen, Point::new(14, y + 2), Point::new(width - 14, y + 2 + small), GlyphStyle::Small, place);
                plain_text(screen, Point::new(14, y + 2 + small), Point::new(width - 14, y + 2 + small + reg), GlyphStyle::Regular, &truncate_chars(line.trim(), 44));
                if i == sel {
                    screen.frame(Point::new(5, y - 1), Point::new(width - 6, y + row - 3), 2);
                }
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
            screen.fill(Point::new(x, y + 1), Point::new(x + 1, y + row_h - 2), PixelColor::Dark);
        }
    }
}

/// Returns how many lines of the preview fitted.
fn draw_preview<K: Kv>(screen: &Screen, top: isize, bottom: isize, w: &Writer<K>) -> usize {
    let mut shown = 0;
    let width = screen.size().x;
    let mut y = top + 2;
    for line in w.preview_lines() {
        if y >= bottom - 8 {
            break;
        }
        shown += 1;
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
    shown
}

/// Two weeks of words, a bar a day.
fn written(screen: &Screen, top: isize, bottom: isize, days: &[u32], streak: u32) {
    let small = screen.line_height(GlyphStyle::Small);
    let (l, r) = (MARGIN + 2, screen.size().x - MARGIN - 2);
    let floor = bottom - small - 6;
    if floor - top < 24 {
        return;
    }
    let most = days.iter().copied().max().unwrap_or(1).max(100) as u64;
    let step = (r - l) / days.len() as isize;
    for (i, n) in days.iter().enumerate() {
        let x = l + i as isize * step;
        let h = ((floor - top) as u64 * u64::from(*n) / most) as isize;
        let top = if *n > 0 { floor - h.max(2) } else { floor };
        screen.fill(Point::new(x + 2, top), Point::new(x + step - 3, floor), PixelColor::Dark);
    }
    let today = days.last().copied().unwrap_or(0);
    let words = |n: u32| format!("{} word{}", group_thousands(n as usize), if n == 1 { "" } else { "s" });
    let text = match (today, streak) {
        (0, 0) => "Two weeks of words. Today is still open.".to_string(),
        (0, n) => format!("{n} day{} in a row. A few words keep it going.", if n == 1 { "" } else { "s" }),
        (t, 0 | 1) => format!("{} today", words(t)),
        (t, n) => format!("{} today, {n} days in a row", words(t)),
    };
    plain_text(screen, Point::new(l, floor + 5), Point::new(r, floor + 5 + small), GlyphStyle::Small, &text);
}

/// A quill, about 48 by 62 pixels.
fn feather(screen: &Screen, x: isize, y: isize) {
    // Each row: where the blade starts and ends.
    let blade = |i: isize| (34 - i * 3 / 5 - (i % 7) / 3, (46 - i * i / 90).min(36 + i));
    screen.fill_rects((0..46).filter_map(|i| {
        let (a, b) = blade(i);
        (a < b).then(|| (Point::new(x + a, y + i), Point::new(x + b, y + i)))
    }), PixelColor::Dark);
    // The shaft: light in the blade, dark below it, and the line it wrote.
    screen.fill_rects((8..46).map(|i| (Point::new(x + 42 - i * 3 / 4, y + i), Point::new(x + 42 - i * 3 / 4, y + i))), PixelColor::Light);
    screen.fill_rects((44..60).map(|i| (Point::new(x + 42 - i * 3 / 4, y + i), Point::new(x + 43 - i * 3 / 4, y + i))), PixelColor::Dark);
    screen.fill(Point::new(x - 14, y + 61), Point::new(x + 30, y + 61), PixelColor::Dark);
}
