//! Screen-flow tests: key sequences as the device delivers them.

use precursor_appkit_core::keys::Key;

use crate::app::{Effect, ScreenId, Writer};
use crate::library::{self as lib, MemKv};

const F1: Key = Key::F(1);
const F2: Key = Key::F(2);
const F3: Key = Key::F(3);
const F4: Key = Key::F(4);

fn w() -> Writer<MemKv> {
    let mut w = Writer::new(MemKv::default());
    w.set_today(Some("2026-11-20".into()));
    w
}

fn typ(w: &mut Writer<MemKv>, s: &str) {
    for c in s.chars() {
        let k = if c == '\n' { Key::Enter } else { Key::Char(c) };
        w.on_key(k);
    }
}

fn keys(w: &mut Writer<MemKv>, ks: &[Key]) -> Vec<Effect> { ks.iter().map(|k| w.on_key(*k)).collect() }

/// Home → Documents → new document.
fn new_doc(w: &mut Writer<MemKv>) {
    home_to(w, 0);
    w.on_key(Key::Char('n'));
    assert_eq!(w.screen(), ScreenId::Editor);
}

fn home_to(w: &mut Writer<MemKv>, item: usize) {
    for _ in 0..5 {
        w.on_key(Key::Up);
    }
    for _ in 0..item {
        w.on_key(Key::Down);
    }
    w.on_key(Key::Enter);
}

#[test]
fn f_keys_replace_escape_prefix() {
    // Audit: preview/save/export/quit were behind Esc, which the device lacks.
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "# Hi");
    w.on_key(F2);
    assert_eq!(w.screen(), ScreenId::Preview);
    w.on_key(F2);
    assert_eq!(w.screen(), ScreenId::Editor);
    w.on_key(F3);
    assert_eq!(w.status(), "Saved");
    assert_eq!(lib::load_doc(w.kv(), "Untitled").unwrap().as_deref(), Some("# Hi"));
    w.on_key(F1);
    assert!(w.menu().unwrap().labels().contains(&"Export"));
    w.on_key(F4);
    assert!(w.menu().is_none(), "F4 closes the menu first");
    w.on_key(F4);
    assert_eq!(w.screen(), ScreenId::Docs);
    w.on_key(F4);
    assert_eq!(w.screen(), ScreenId::Home);
    assert_eq!(w.on_key(F4), Effect::Leave);
}

#[test]
fn escape_char_is_inert() {
    let mut w = w();
    new_doc(&mut w);
    w.on_key(Key::Char('a'));
    // 0x1B is a control char: decode drops it, and even a raw Char is not typed.
    assert_eq!(Key::from_char('\u{1b}'), None);
    w.on_key(Key::Char('\u{1b}'));
    assert_eq!(w.buffer().text(), "a");
}

#[test]
fn every_screen_has_a_back_key() {
    let mut w = w();
    // Settings, help, docs: Backspace goes back
    for item in [0, 3, 4] {
        home_to(&mut w, item);
        assert_ne!(w.screen(), ScreenId::Home);
        w.on_key(Key::Backspace);
        assert_eq!(w.screen(), ScreenId::Home, "item {item}");
    }
    // Journal, typewriter: F4
    home_to(&mut w, 1);
    assert_eq!(w.screen(), ScreenId::Journal);
    w.on_key(F4);
    assert_eq!(w.screen(), ScreenId::Home);
    home_to(&mut w, 2);
    w.on_key(F4);
    assert_eq!(w.screen(), ScreenId::Home, "nothing typed, nothing to sum up");
    home_to(&mut w, 2);
    typ(&mut w, "hi");
    keys(&mut w, &[F4, F4]);
    assert_eq!(w.screen(), ScreenId::Typewriter, "summary F4 returns to typing");
    keys(&mut w, &[F4, Key::Char('k')]);
    assert_eq!(w.screen(), ScreenId::Home);
}

#[test]
fn emoji_and_cjk_typing_never_panics() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "😊a福\né");
    keys(&mut w, &[Key::Backspace, Key::Up, Key::Right, Key::Right, Key::Backspace, Key::Down, Key::Left]);
    typ(&mut w, "x");
    assert!(w.buffer().text().contains('x'));
    let rows = w.edit_rows();
    assert!(rows.iter().any(|r| r.cursor.is_some()));
}

#[test]
fn delete_asks_first() {
    // Audit: 'd' in the list deleted immediately.
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "keep me");
    keys(&mut w, &[F3, F4]);
    assert_eq!(w.docs(), ["Untitled"]);
    w.on_key(Key::Char('d'));
    assert!(w.confirm().is_some());
    w.on_key(Key::Char('n'));
    assert_eq!(w.docs(), ["Untitled"]);
    keys(&mut w, &[Key::Char('d'), F4]);
    assert_eq!(w.docs(), ["Untitled"], "F4 cancels");
    keys(&mut w, &[Key::Char('d'), Key::Char('y')]);
    assert!(w.docs().is_empty());
    assert_eq!(lib::load_doc(w.kv(), "Untitled").unwrap(), None);
}

#[test]
fn delete_current_from_editor_menu_asks_first() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "x");
    w.on_key(F3);
    w.on_key(F1);
    for _ in 0..4 {
        w.on_key(Key::Down); // "Delete document"
    }
    w.on_key(Key::Enter);
    assert!(w.confirm().is_some());
    w.on_key(Key::Char('y'));
    assert_eq!(w.screen(), ScreenId::Docs);
    assert!(w.docs().is_empty());
}

#[test]
fn rename_refuses_existing_name() {
    // Audit: renaming onto another document overwrote it.
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "first");
    keys(&mut w, &[F3, F4, Key::Char('n')]);
    typ(&mut w, "second");
    w.on_key(F3);
    assert_eq!(w.doc_name(), "Untitled 2");
    w.on_key(F1);
    for _ in 0..3 {
        w.on_key(Key::Down); // Rename
    }
    w.on_key(Key::Enter);
    assert_eq!(w.screen(), ScreenId::Rename);
    for _ in 0..20 {
        w.on_key(Key::Backspace);
    }
    typ(&mut w, "Untitled");
    w.on_key(Key::Enter);
    assert_eq!(w.screen(), ScreenId::Rename, "refused");
    assert!(w.status().contains("exists"));
    assert_eq!(lib::load_doc(w.kv(), "Untitled").unwrap().as_deref(), Some("first"));
    // arrows are not typed into the name
    keys(&mut w, &[Key::Left, Key::Up, Key::Char('\u{F700}')]);
    assert_eq!(w.rename_input(), "Untitled");
    typ(&mut w, " B");
    w.on_key(Key::Enter);
    assert_eq!(w.screen(), ScreenId::Editor);
    assert_eq!(w.doc_name(), "Untitled B");
    assert_eq!(lib::list_docs(w.kv()).unwrap(), ["Untitled", "Untitled B"]);
}

#[test]
fn leaving_modified_editor_asks() {
    // Only when it doesn't save by itself.
    let mut kv = MemKv::default();
    lib::save_config(&mut kv, &lib::Config { autosave: false, ..lib::Config::default() }).unwrap();
    let mut w = Writer::new(kv);
    new_doc(&mut w);
    typ(&mut w, "draft");
    w.on_key(F4);
    assert!(w.confirm().is_some());
    w.on_key(F4);
    assert_eq!(w.screen(), ScreenId::Editor, "F4 cancels");
    keys(&mut w, &[F4, Key::Char('n')]);
    assert_eq!(w.screen(), ScreenId::Docs);
    assert!(w.docs().is_empty(), "discarded, never saved");
    w.on_key(Key::Char('n'));
    typ(&mut w, "kept");
    keys(&mut w, &[F4, Key::Char('y')]);
    assert_eq!(w.docs(), ["Untitled"]);
}

#[test]
fn save_failure_keeps_modified_and_says_so() {
    // Audit: write errors were dropped and the document shown as saved.
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "x");
    w.kv().fail = 1;
    w.on_key(F3);
    assert!(w.status().starts_with("Not saved"));
    assert!(w.buffer().modified);
    w.on_key(F3);
    assert_eq!(w.status(), "Saved");
    assert!(!w.buffer().modified);
}

#[test]
fn preview_scrolls() {
    // Audit: preview ignored every key and showed only lines near the cursor.
    let mut w = w();
    new_doc(&mut w);
    for i in 0..30 {
        typ(&mut w, &format!("line {i}\n"));
    }
    w.on_key(F2);
    assert_eq!(w.preview_top(), 19, "opens where the cursor is, with some lines before it");
    w.on_key(F2);
    assert_eq!(w.buffer().cursor().line, 30, "looking doesn't move the cursor");
    for _ in 0..30 {
        w.on_key(Key::Up);
    }
    w.on_key(F2);
    w.set_preview_shown(11);
    assert_eq!(w.preview_top(), 0);
    keys(&mut w, &[Key::Down, Key::Down]);
    assert_eq!(w.preview_lines()[0].text, "line 2");
    w.on_key(Key::Right);
    assert_eq!(w.preview_top(), 12);
    for _ in 0..10 {
        w.on_key(Key::Right);
    }
    assert_eq!(w.preview_top(), 30, "clamped to the last line");
    w.on_key(Key::Up);
    w.on_key(Key::Backspace);
    assert_eq!(w.screen(), ScreenId::Editor);
    assert_eq!(w.buffer().cursor().line, 29, "reading on does: write where you read");
}

#[test]
fn journal_needs_clock() {
    // Audit: with the RTC unset the journal filed entries under 1970-01-01.
    let mut w = Writer::new(MemKv::default());
    home_to(&mut w, 1);
    assert_eq!(w.screen(), ScreenId::Home);
    assert!(w.status().contains("Clock not set"));
}

#[test]
fn journal_entry_cleared_is_deleted_and_days_navigate() {
    let mut w = w();
    home_to(&mut w, 1);
    assert_eq!(w.journal_date(), "2026-11-20");
    typ(&mut w, "today");
    // menu: previous day saves first
    keys(&mut w, &[F1, Key::Down, Key::Enter]);
    assert_eq!(w.journal_date(), "2026-11-19");
    assert_eq!(lib::load_entry(w.kv(), "2026-11-20").unwrap().as_deref(), Some("today"));
    keys(&mut w, &[F1, Key::Down, Key::Down, Key::Enter]);
    assert_eq!(w.journal_date(), "2026-11-20");
    assert_eq!(w.buffer().text(), "today");
    // clear it and leave (the cursor is after the last word)
    for _ in 0..5 {
        w.on_key(Key::Backspace);
    }
    w.on_key(F4);
    assert_eq!(lib::load_entry(w.kv(), "2026-11-20").unwrap(), None);
    assert!(lib::journal_dates(w.kv()).unwrap().is_empty());
}

#[test]
fn unchanged_journal_day_navigation_does_not_write() {
    let mut w = w();
    home_to(&mut w, 1);
    w.kv().fail = 2; // any write would fail and show "Not saved"
    keys(&mut w, &[F1, Key::Down, Key::Enter]);
    // the load itself used one injected failure; no "Not saved" message
    assert!(!w.status().starts_with("Not saved"));
}

#[test]
fn search_accepts_q_and_opens_result() {
    // Audit: 'q' on an empty query left search, so "quiet" was unsearchable.
    let mut w = w();
    lib::save_entry(w.kv(), "2026-01-05", "a quiet day").unwrap();
    home_to(&mut w, 1);
    keys(&mut w, &[F1, Key::Down, Key::Down, Key::Down, Key::Down, Key::Enter]);
    assert_eq!(w.screen(), ScreenId::Search);
    typ(&mut w, "quiet");
    assert_eq!(w.query(), "quiet");
    w.on_key(Key::Enter);
    assert_eq!(w.results().len(), 1);
    w.on_key(Key::Enter);
    assert_eq!(w.screen(), ScreenId::Journal);
    assert_eq!(w.journal_date(), "2026-01-05");
}

#[test]
fn typewriter_filters_arrows_and_keeps_draft() {
    // Audit: arrows typed literal glyphs; the session was lost to one key or a crash.
    let mut w = w();
    home_to(&mut w, 2);
    typ(&mut w, "free");
    keys(&mut w, &[Key::Left, Key::Up, Key::Backspace, Key::Char('\u{F701}')]);
    assert_eq!(w.buffer().text(), "free");
    w.on_background();
    assert_eq!(lib::load_draft(w.kv()).unwrap().as_deref(), Some("free"));
    // a fresh app resumes the draft
    let kv = std::mem::take(w.kv());
    let mut w2 = Writer::new(kv);
    home_to(&mut w2, 2);
    assert_eq!(w2.buffer().text(), "free");
    assert!(w2.status().contains("Resumed"));
    typ(&mut w2, "!");
    assert_eq!(w2.buffer().text(), "free!");
    // summary: discard asks first
    keys(&mut w2, &[F4, Key::Char('d')]);
    assert!(w2.confirm().is_some());
    keys(&mut w2, &[Key::Char('n')]);
    assert_eq!(w2.screen(), ScreenId::Summary);
    keys(&mut w2, &[Key::Char('s')]);
    assert_eq!(w2.screen(), ScreenId::Home);
    assert_eq!(lib::load_doc(w2.kv(), "Freewrite").unwrap().as_deref(), Some("free!"));
    assert_eq!(lib::load_draft(w2.kv()).unwrap(), None);
}

#[test]
fn autosave_only_when_modified() {
    // Audit: background autosave wrote and synced even when nothing changed.
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "x");
    w.on_background();
    assert!(!w.buffer().modified);
    w.on_key(Key::Left); // clears the status line, doesn't modify
    w.kv().fail = 1;
    w.on_background();
    assert!(w.status().is_empty(), "no write attempted: {}", w.status());
}

#[test]
fn autosave_off_leaves_edits_unsaved() {
    let mut w = w();
    home_to(&mut w, 3);
    w.on_key(Key::Enter); // autosave off
    assert!(!w.config().autosave);
    assert!(!lib::load_config(w.kv()).unwrap().autosave);
    w.on_key(F4);
    new_doc(&mut w);
    typ(&mut w, "x");
    w.on_background();
    assert!(w.buffer().modified);
}

#[test]
fn settings_cycle_and_persist() {
    let mut w = w();
    home_to(&mut w, 3);
    keys(&mut w, &[Key::Down, Key::Enter, Key::Down, Key::Right, Key::Right]);
    let c = lib::load_config(w.kv()).unwrap();
    assert!(c.show_line_numbers);
    assert_eq!(c.default_mode, 2);
    let w2 = Writer::new(std::mem::take(w.kv()));
    assert_eq!(w2.home_selected(), 2, "starts on the configured mode");
}

#[test]
fn word_goal_shows_and_old_settings_still_load() {
    let mut kv = MemKv::default();
    lib::Kv::put(&mut kv, lib::SETTINGS, "config", br#"{"version":1,"default_mode":1,"autosave":false,"show_line_numbers":true}"#).unwrap();
    let mut w = Writer::new(kv);
    w.set_today(Some("2026-11-20".into()));
    assert!(!w.config().autosave, "a record without a goal still loads");
    home_to(&mut w, 3);
    keys(&mut w, &[Key::Down, Key::Down, Key::Down, Key::Down, Key::Right, F4]);
    home_to(&mut w, 1);
    typ(&mut w, "three words here");
    assert_eq!(w.progress(), Some((3, Some(100))));
    w.on_key(F4);
    assert!(w.home_items()[1].1.contains("3 of 100 words"), "{:?}", w.home_items()[1]);
}

/// F1 and a letter, on the editor.
fn menu(w: &mut Writer<MemKv>, c: char) {
    w.on_key(F1);
    w.on_key(Key::Char(c));
}

#[test]
fn menu_letters_are_unique_and_undo_works() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "one two");
    menu(&mut w, 'u');
    assert_eq!(w.buffer().text(), "one ");
    menu(&mut w, 'r');
    assert_eq!(w.buffer().text(), "one two");
    menu(&mut w, 'f');
    typ(&mut w, "o");
    w.on_key(Key::Enter);
    w.on_key(F1);
    let mut l = w.menu().unwrap().letters();
    assert_eq!(l.len(), 15);
    l.sort_unstable();
    l.dedup();
    assert_eq!(l.len(), 15);
    w.on_key(Key::Char('q'));
    assert!(w.menu().is_some(), "other letters do nothing");
    w.on_key(Key::Backspace);
    assert!(w.menu().is_none());
}

#[test]
fn find_goes_round_and_replaces() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "Cat one\ncat two\nconcat");
    menu(&mut w, 'f');
    w.on_key(Key::Enter);
    assert_eq!(w.screen(), ScreenId::Find, "nothing typed yet");
    typ(&mut w, "cat");
    assert_eq!(w.find_count(), 3);
    w.on_key(Key::Enter);
    assert_eq!(w.screen(), ScreenId::Editor);
    assert!(w.status().starts_with("1 of 3"), "starts again from the top: {}", w.status());
    assert_eq!(w.edit_rows()[0].found, Some((0, 3)));
    menu(&mut w, 'g');
    menu(&mut w, 'g');
    assert_eq!(w.edit_rows()[2].found, Some((3, 6)));
    menu(&mut w, 'g');
    assert!(w.status().starts_with("1 of 3"));
    menu(&mut w, 'f');
    w.on_key(Key::Down);
    typ(&mut w, "bird");
    w.on_key(Key::Enter);
    menu(&mut w, 'e');
    menu(&mut w, 'e');
    menu(&mut w, 'e');
    assert!(w.status().contains("last"));
    let once = w.buffer().text();
    assert_eq!(once.matches("bird").count(), 3, "{once}");
    for _ in 0..3 {
        menu(&mut w, 'u');
    }
    menu(&mut w, 'f');
    w.on_key(F3);
    assert_eq!(w.buffer().text(), "bird one\nbird two\nconbird");
    menu(&mut w, 'u');
    assert_eq!(w.buffer().text(), "Cat one\ncat two\nconcat");
}

/// The menu and Save did nothing in the preview.
#[test]
fn menu_and_save_work_in_the_preview() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "# A\nhi");
    keys(&mut w, &[F2, F3]);
    assert_eq!((w.screen(), w.status()), (ScreenId::Preview, "Saved"));
    assert_eq!(lib::load_doc(w.kv(), "Untitled").unwrap().as_deref(), Some("# A\nhi"));
    w.on_key(F1);
    assert_eq!(w.menu().unwrap().labels()[1], "Edit");
    keys(&mut w, &[Key::Down, Key::Enter]);
    assert_eq!(w.screen(), ScreenId::Editor);
    for (c, screen) in [('s', ScreenId::Preview), ('u', ScreenId::Editor), ('f', ScreenId::Find), ('h', ScreenId::Outline), ('x', ScreenId::Export), ('m', ScreenId::Rename), ('?', ScreenId::Help)] {
        w.on_key(F2);
        menu(&mut w, c);
        assert_eq!(w.screen(), screen, "{c}");
        if c != 'u' {
            w.on_key(F4);
        }
        if c == 's' || c == 'u' || c == '?' {
            while w.screen() == ScreenId::Preview {
                w.on_key(F2);
            }
        }
        if w.confirm().is_some() {
            w.on_key(F4);
        }
        assert_eq!(w.screen(), ScreenId::Editor, "{c}");
    }
    keys(&mut w, &[F3, F4, F4]);
    home_to(&mut w, 1);
    typ(&mut w, "day");
    keys(&mut w, &[F2, F1, Key::Enter]);
    assert_eq!(w.status(), "Saved");
    assert_eq!(lib::load_entry(w.kv(), "2026-11-20").unwrap().as_deref(), Some("day"));
}

#[test]
fn outline_jumps_to_headings() {
    let mut w = w();
    w.set_geometry(30, 4);
    new_doc(&mut w);
    typ(&mut w, "# A\nx\nx\nx\nx\nx\n## B **b**\n```\n# not\n```\ny\nz\nz");
    menu(&mut w, 'h');
    assert_eq!(w.outline(), (vec!["Top", "A", "   B b", "End"], 2));
    w.on_key(Key::Enter);
    assert_eq!((w.screen(), w.edit_rows()[0].text.as_str()), (ScreenId::Editor, "## B **b**"));
    menu(&mut w, 'h');
    w.on_key(Key::Down);
    w.on_key(Key::Enter);
    typ(&mut w, "!");
    assert!(w.buffer().text().ends_with("z!"));
}

#[test]
fn list_shows_how_a_document_begins() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "# Untitled\n\n- one\n- **two**");
    keys(&mut w, &[F3, F4]);
    assert!(w.docs_peek().is_none() && w.waiting(), "read when the marker rests");
    w.look();
    assert!(!w.waiting());
    assert_eq!(w.docs_peek(), Some((6, "\u{2022} one\n\u{2022} two")));
}

/// Any keys in any order, with a store that fails or is full, never panic,
/// and what was said to be saved is there.
#[test]
fn random_keys_never_panic() {
    let ks = [
        Key::Up, Key::Down, Key::Left, Key::Right, Key::Enter, Key::Enter, Key::Backspace, F1, F2, F3, F4, Key::Char('a'),
        Key::Char('y'), Key::Char('n'), Key::Char('#'), Key::Char(' '), Key::Char('u'), Key::Char('f'), Key::Char('h'),
        Key::Char('g'), Key::Char('e'), Key::Char('\u{1f600}'), Key::Char('`'), Key::Char('d'),
    ];
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    let mut w = w();
    for n in 0..8_000usize {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let r = (x >> 20) as usize;
        match r % 997 {
            0 => w.kv().fail = r % 4,
            1 => w.kv().room = Some(r % 3000),
            2 => w.kv().room = None,
            3 => w.reload(),
            4 => w.on_background(),
            5 => w.set_geometry(r % 50, r % 9),
            6 => {
                // Damage a record.
                let i = r / 997 % w.kv().map.len().max(1);
                if let Some(v) = w.kv().map.values_mut().nth(i) {
                    v.truncate(r % (v.len() + 1));
                }
            }
            _ => {}
        }
        w.on_key(ks[r / 1000 % ks.len()]);
        if w.status() == "Saved" && w.screen() == ScreenId::Editor {
            let (name, text) = (w.doc_name().to_string(), w.buffer().text());
            w.kv().fail = 0;
            // "Saved" can also be about the document left for a new, empty one.
            assert_eq!(lib::load_doc(w.kv(), &name).unwrap().unwrap_or_default(), text);
        }
        if n % 5 == 0 {
            let _ = (w.edit_rows(), w.preview_lines(), w.docs_peek().map(|p| p.0), w.outline().1, w.find_count(), w.progress());
        }
    }
}

#[test]
fn newer_settings_are_not_overwritten_but_damaged_ones_are() {
    let mut kv = MemKv::default();
    lib::Kv::put(&mut kv, lib::SETTINGS, "config", b"{bad json").unwrap();
    let mut w = Writer::new(kv);
    assert!(w.status().contains("Settings"));
    home_to(&mut w, 3);
    w.on_key(Key::Enter);
    assert!(!lib::load_config(w.kv()).unwrap().autosave, "a damaged record can't lock settings for good");

    let mut kv = MemKv::default();
    let newer = br#"{"version":99,"default_mode":0,"autosave":true,"show_line_numbers":false}"#;
    lib::Kv::put(&mut kv, lib::SETTINGS, "config", newer).unwrap();
    let mut w = Writer::new(kv);
    assert!(w.status().contains("Settings"));
    home_to(&mut w, 3);
    w.on_key(Key::Enter);
    assert!(w.status().contains("not saved"));
}

#[test]
fn enter_never_deletes() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "keep me");
    keys(&mut w, &[F3, F4, Key::Char('d'), Key::Enter, Key::Enter]);
    assert!(w.confirm().is_some(), "Enter is not an answer to that");
    w.on_key(Key::Char('n'));
    assert_eq!(w.docs(), ["Untitled"]);
}

#[test]
fn home_says_what_is_inside() {
    let mut w = w();
    let details = |w: &Writer<MemKv>| w.home_items().iter().map(|(_, d)| d.to_string()).collect::<Vec<_>>();
    assert_eq!(details(&w)[1], "Fri 20 November: a good day to start");
    new_doc(&mut w);
    typ(&mut w, "x");
    keys(&mut w, &[F3, F4, F4]);
    home_to(&mut w, 1);
    typ(&mut w, "two words");
    w.on_key(F4);
    home_to(&mut w, 2);
    typ(&mut w, "one");
    keys(&mut w, &[F4, Key::Char('k')]);
    let d = details(&w);
    assert_eq!(d[0], "1 document, in markdown");
    assert_eq!(d[1], "Fri 20 November: 2 words so far");
    assert_eq!(d[2], "1 word waiting to go on");
}

#[test]
fn soft_wrap_and_line_numbers() {
    let mut w = w();
    w.set_geometry(10, 5);
    new_doc(&mut w);
    typ(&mut w, "the quick brown fox jumps");
    let rows = w.edit_rows();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].text, "the quick ");
    assert_eq!(rows[2].cursor, Some(5));
    // enable line numbers: gutter narrows the text
    let mut w = w_with_numbers();
    w.set_geometry(15, 5);
    new_doc(&mut w);
    typ(&mut w, "the quick brown fox\nb");
    let rows = w.edit_rows();
    assert_eq!(rows[0].line_no, Some(1));
    assert_eq!(rows[1].line_no, None, "continuation row");
    assert_eq!(rows.last().unwrap().line_no, Some(2));
}

fn w_with_numbers() -> Writer<MemKv> {
    let mut kv = MemKv::default();
    lib::save_config(&mut kv, &lib::Config { show_line_numbers: true, ..lib::Config::default() }).unwrap();
    let mut w = Writer::new(kv);
    w.set_today(Some("2026-11-20".into()));
    w
}

#[test]
fn viewport_follows_cursor() {
    let mut w = w();
    w.set_geometry(20, 3);
    new_doc(&mut w);
    for i in 0..10 {
        typ(&mut w, &format!("{i}\n"));
    }
    let rows = w.edit_rows();
    assert_eq!(rows.len(), 3);
    assert!(rows.last().unwrap().cursor.is_some());
    for _ in 0..10 {
        w.on_key(Key::Up);
    }
    assert_eq!(w.edit_rows()[0].text, "0");
}

#[test]
fn tcp_export_flow_and_cancel() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "body");
    keys(&mut w, &[F1, Key::Down, Key::Down, Key::Enter]);
    assert_eq!(w.screen(), ScreenId::Export);
    assert_eq!(w.on_key(Key::Enter), Effect::StartTcpExport("body".into()));
    assert_eq!(w.screen(), ScreenId::Exporting);
    w.export_started("123456".into());
    assert_eq!(w.export_code(), Some("123456"));
    assert_eq!(w.on_key(F4), Effect::CancelExport);
    assert_eq!(w.screen(), ScreenId::Editor);
    assert_eq!(w.export_code(), None);
    // a late result after cancel only reports
    w.export_finished(Err("cancelled".into()));
    assert_eq!(w.screen(), ScreenId::Editor);
}

#[test]
fn usb_export_warns_about_untypable_text() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "café");
    keys(&mut w, &[F1, Key::Down, Key::Down, Key::Enter, Key::Down]);
    assert_eq!(w.on_key(Key::Enter), Effect::None);
    assert!(w.confirm().unwrap().text.starts_with("1 characters"));
    assert_eq!(w.on_key(Key::Char('y')), Effect::UsbType("café".into()));
    w.export_finished(Ok(4));
    assert_eq!(w.status(), "Exported 4 bytes");
}

#[test]
fn opening_unreadable_document_does_not_open_blank() {
    // Audit: a failed load showed an empty buffer under the same name with autosave on.
    let mut w = w();
    lib::save_doc(w.kv(), "Broken", "x").unwrap();
    lib::Kv::put(w.kv(), lib::DOCS, "doc_Broken", b"{\"version\":99,\"title\":\"\",\"content\":\"\"}").unwrap();
    keys(&mut w, &[Key::Enter, Key::Enter]);
    assert_eq!(w.screen(), ScreenId::Docs);
    assert!(w.status().contains("newer"));
}

#[test]
fn reload_after_basis_change() {
    let mut w = w();
    lib::save_doc(w.kv(), "A", "one").unwrap();
    keys(&mut w, &[Key::Enter, Key::Enter]);
    assert_eq!(w.buffer().text(), "one");
    // the basis holding "A" is locked
    *w.kv() = MemKv::default();
    w.reload();
    assert_eq!(w.screen(), ScreenId::Docs);
    assert!(w.docs().is_empty());
    // with unsaved edits the buffer stays
    lib::save_doc(w.kv(), "B", "two").unwrap();
    w.reload();
    keys(&mut w, &[Key::Enter]);
    typ(&mut w, "!");
    *w.kv() = MemKv::default();
    w.reload();
    assert_eq!(w.screen(), ScreenId::Editor);
    assert!(w.status().contains("Storage changed"));
}

#[test]
fn help_reachable_and_closes() {
    let mut w = w();
    new_doc(&mut w);
    w.on_key(F1);
    for _ in 0..20 {
        w.on_key(Key::Down);
    }
    w.on_key(Key::Enter);
    assert_eq!(w.screen(), ScreenId::Help);
    assert!(w.help_text().starts_with("EDITOR"));
    assert!(!w.help_text().contains("Esc"));
    w.on_key(Key::Backspace);
    assert_eq!(w.screen(), ScreenId::Editor);
}

#[test]
fn pausing_saves_and_says_nothing() {
    let mut w = w();
    new_doc(&mut w);
    assert!(!w.waiting());
    typ(&mut w, "a sentence");
    assert!(w.waiting());
    w.save_quietly();
    assert!(!w.waiting() && w.status().is_empty() && !w.buffer().modified);
    assert_eq!(lib::load_doc(w.kv(), "Untitled").unwrap().as_deref(), Some("a sentence"));
    // A store that fails is worth mentioning, and it is tried again.
    typ(&mut w, "!");
    w.kv().fail = 1;
    w.save_quietly();
    assert!(w.status().starts_with("Not saved") && w.waiting());
    w.save_quietly();
    w.on_key(F4);
    assert!(w.confirm().is_none());
    assert_eq!(w.screen(), ScreenId::Docs);
}

#[test]
fn back_to_how_it_was() {
    let mut w = w();
    lib::save_doc(w.kv(), "A", "one two").unwrap();
    keys(&mut w, &[Key::Enter, Key::Enter]);
    typ(&mut w, "zero\n");
    w.save_quietly();
    menu(&mut w, 'b');
    assert_eq!(w.buffer().text(), "one two");
    w.on_key(F4);
    assert_eq!(lib::load_doc(w.kv(), "A").unwrap().as_deref(), Some("one two"));
}

#[test]
fn the_last_one_written_in_comes_first() {
    let mut w = w();
    for n in ["A", "B", "C"] {
        lib::save_doc(w.kv(), n, n).unwrap();
    }
    keys(&mut w, &[Key::Enter, Key::Down, Key::Down, Key::Enter, F4]);
    assert_eq!((w.docs().join(""), w.docs_selected()), ("ABC".into(), 2), "looking isn't writing");
    w.on_key(Key::Enter);
    typ(&mut w, "x");
    w.on_key(F4);
    assert_eq!((w.docs().join(""), w.docs_selected()), ("CAB".into(), 0));
}

#[test]
fn searching_documents_goes_to_the_line() {
    let mut w = w();
    lib::save_doc(w.kv(), "Trip", "# Trip\n\nthe pier\nthe Lighthouse\n").unwrap();
    lib::save_doc(w.kv(), "Lighthouse", "a\nb").unwrap();
    keys(&mut w, &[Key::Enter, Key::Char('/')]);
    assert!(w.searching_docs());
    typ(&mut w, "lighth");
    w.on_key(Key::Enter);
    assert_eq!(w.results(), [("Trip".into(), "the Lighthouse".into(), 3), ("Lighthouse".into(), "a".into(), 0)]);
    w.on_key(Key::Enter);
    assert_eq!((w.screen(), w.buffer().cursor().line), (ScreenId::Editor, 3));
    assert_eq!(w.edit_rows().iter().filter_map(|r| r.found).collect::<Vec<_>>(), [(4, 10)]);
    keys(&mut w, &[F4, Key::Char('/'), F4]);
    assert_eq!(w.screen(), ScreenId::Docs);
}

#[test]
fn words_count_for_the_day_once() {
    let mut w = w();
    new_doc(&mut w);
    typ(&mut w, "one two three");
    keys(&mut w, &[F3, F3]);
    typ(&mut w, " four");
    keys(&mut w, &[F4, F4]);
    home_to(&mut w, 1);
    typ(&mut w, "five");
    w.on_key(F4);
    assert_eq!(w.last_days(2), Some((vec![0, 4 + 1], 1)));
    // Opening something old isn't writing it.
    lib::save_doc(w.kv(), "Old", "a b c d e f").unwrap();
    keys(&mut w, &[Key::Up, Key::Enter, Key::Down, Key::Enter, Key::Char('z'), F4, F4]);
    assert_eq!(w.last_days(1), Some((vec![5], 1)), "one word longer is no new word");
    let mut again = Writer::new(std::mem::take(w.kv()));
    assert_eq!(again.last_days(1), None);
    again.set_today(Some("2026-11-21".into()));
    assert_eq!(again.last_days(2), Some((vec![5, 0], 1)));
}

#[test]
fn just_the_page() {
    let mut w = w_with_numbers();
    new_doc(&mut w);
    typ(&mut w, "x");
    assert!(w.edit_rows()[0].line_no.is_some() && !w.plain());
    menu(&mut w, 'w');
    assert!(w.plain() && w.edit_rows()[0].line_no.is_none());
    keys(&mut w, &[F4, F4]);
    assert!(!w.plain(), "lists keep their frame");
    assert!(lib::load_config(w.kv()).unwrap().plain);
}

/// A document longer than most, typed into: the work for a key must not grow
/// with the text (it is measured on Xous; here it only has to be right).
#[test]
fn a_long_document_scrolls_right() {
    let mut w = w();
    let text = (0..600).map(|i| format!("Line {i} is long enough to be wrapped twice on a narrow screen\n")).collect::<String>();
    lib::save_doc(w.kv(), "Long", &text).unwrap();
    w.set_geometry(30, 8);
    keys(&mut w, &[Key::Enter, Key::Enter]);
    for _ in 0..500 {
        w.on_key(Key::Down);
        assert_eq!(w.edit_rows().iter().filter(|r| r.cursor.is_some()).count(), 1);
    }
    typ(&mut w, "a b\nc");
    assert_eq!(w.edit_rows().iter().filter(|r| r.cursor.is_some()).count(), 1);
    assert_eq!(w.progress().unwrap().0, text.split_whitespace().count() + 2);
}

/// Storage that can't answer is not storage with nothing in it.
#[test]
fn a_failed_read_never_looks_empty() {
    // The list of documents fails: no new "Untitled" that could replace the old one.
    let mut w = w();
    lib::save_doc(w.kv(), "Untitled", "the real one").unwrap();
    keys(&mut w, &[Key::Enter]);
    w.kv().fail = 1;
    keys(&mut w, &[Key::Char('n')]);
    assert!(w.docs_unread() && w.docs().is_empty() && !w.status().is_empty());
    assert_eq!(w.screen(), ScreenId::Docs);
    keys(&mut w, &[Key::Char('n')]);
    typ(&mut w, "new");
    w.on_background();
    assert!(!w.docs_unread());
    assert_eq!(lib::load_doc(w.kv(), "Untitled").unwrap().as_deref(), Some("the real one"));
    assert_eq!(lib::list_docs(w.kv()).unwrap().len(), 2);

    // The words per day fail at the start: what comes since is added to them.
    let mut days = crate::days::Days::default();
    days.add(100, 40);
    let mut kv = MemKv::default();
    lib::save_days(&mut kv, &days).unwrap();
    kv.fail = 1000;
    let mut w = Writer::new(kv);
    w.kv().fail = 0;
    w.set_today(Some("2026-12-23".into()));
    keys(&mut w, &[Key::Enter, Key::Char('n')]);
    typ(&mut w, "two words");
    w.on_background();
    let kept = lib::load_days(w.kv()).unwrap();
    assert_eq!(kept.on(100), 40);
    assert_eq!(kept.streak((crate::dates::date_to_epoch_ms("2026-12-23").unwrap() / 86_400_000) as u32), 1);
}

#[test]
fn a_draft_or_entry_that_cannot_be_read_is_not_an_empty_page() {
    let mut w = w();
    lib::save_draft(w.kv(), "keep me").unwrap();
    home_to(&mut w, 2);
    assert_eq!(w.screen(), ScreenId::Typewriter);
    w.kv().fail = 1000;
    w.reload();
    w.kv().fail = 0;
    assert_eq!(w.screen(), ScreenId::Home);
    w.on_background();
    assert_eq!(lib::load_draft(w.kv()).unwrap().as_deref(), Some("keep me"));
}
