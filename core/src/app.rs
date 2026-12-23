//! The Writer state machine: keys in, screens and effects out.
//!
//! Commands are on F-keys (the device has no Escape key): **F1** opens the
//! menu for the current screen, **F2** toggles preview, **F3** saves, **F4**
//! goes back. On list and dialog screens Backspace also goes back; on text
//! screens it deletes. Storage goes through [`Kv`], so every flow here is
//! tested on the host with [`crate::library::MemKv`].

use precursor_appkit_core::keys::Key;

use crate::buffer::{Cursor, TextBuffer};
use crate::days::Days;
use crate::library::{self as lib, Config, Kv, LibError};
use crate::markdown::{preview, LineKind, PreviewLine};
use crate::text::{is_typable, untypable_over_usb};
use crate::wrap;

/// Journal search results kept.
pub const SEARCH_LIMIT: usize = 50;
/// Cells reserved for line numbers when they're shown.
pub const GUTTER: usize = 5;
/// Characters of a document shown under the list.
const PEEK: usize = 300;
/// Word goals to choose from; 0 is none.
const GOALS: [u32; 8] = [0, 100, 250, 500, 750, 1000, 1667, 2000];
/// Beginnings of documents remembered while looking down the list.
const PEEKS: usize = 24;
/// Longest rename / search input.
const MAX_FIELD: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenId {
    Home,
    Docs,
    Editor,
    Preview,
    Journal,
    Search,
    Typewriter,
    Summary,
    Settings,
    Help,
    Rename,
    Export,
    Exporting,
    /// Find and replace, in a document or a journal entry.
    Find,
    /// The document's headings, to jump to.
    Outline,
}

/// Something the shell must do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// Hand focus back to the system.
    Leave,
    /// Serve this text over TCP to a client that sends the one-time code.
    /// The shell answers with [`Writer::export_started`] / [`Writer::export_finished`].
    StartTcpExport(String),
    CancelExport,
    /// Type this text as a USB keyboard; answer with [`Writer::export_finished`].
    UsbType(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAction {
    Help,
    Save,
    Preview,
    Export,
    Rename,
    DeleteCurrent,
    NewDoc,
    OpenDoc,
    DeleteSelected,
    PrevDay,
    NextDay,
    Today,
    Search,
    Done,
    Undo,
    Redo,
    Find,
    FindNext,
    ReplaceNext,
    Outline,
    Plain,
    AsOpened,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    items: Vec<(&'static str, char, MenuAction)>,
    pub selected: usize,
}

impl Menu {
    pub fn labels(&self) -> Vec<&'static str> { self.items.iter().map(|(l, _, _)| *l).collect() }

    /// The letter that picks each item without moving to it.
    pub fn letters(&self) -> Vec<char> { self.items.iter().map(|(_, c, _)| *c).collect() }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ConfirmKind {
    DeleteDoc(String),
    DiscardDraft,
    /// y saves, n discards, F4 cancels.
    LeaveEditor,
    UsbAnyway,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub text: String,
    pub hint: &'static str,
    kind: ConfirmKind,
}

/// One visual row of an editing screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowView {
    pub text: String,
    /// 1-based line number on the first row of each line, when enabled.
    pub line_no: Option<usize>,
    /// Cursor cell on this row, if the cursor is here.
    pub cursor: Option<usize>,
    pub kind: LineKind,
    /// Cells of this row that Find found last.
    pub found: Option<(usize, usize)>,
}

/// The day's line on the home screen: `Saturday 16 January`.
fn long_date(date: &str) -> String {
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
        "December",
    ];
    let month = date.get(5..7).and_then(|m| m.parse::<usize>().ok()).unwrap_or(1);
    let day = date.get(8..10).unwrap_or("").trim_start_matches('0');
    format!("{} {day} {}", crate::dates::weekday_of(date), MONTHS[(month.max(1) - 1).min(11)])
}

fn count(n: usize, one: &str) -> String {
    format!("{} {one}{}", crate::text::group_thousands(n), if n == 1 { "" } else { "s" })
}

pub struct Writer<K: Kv> {
    kv: K,
    screen: ScreenId,
    help_return: ScreenId,
    preview_return: ScreenId,
    config: Config,
    /// Settings couldn't be read; don't overwrite them.
    config_locked: bool,
    home_sel: usize,
    /// What's in each home item, read when the home screen opens.
    home_details: [String; 5],
    docs: Vec<String>,
    docs_sel: usize,
    settings_sel: usize,
    editor: TextBuffer,
    doc_name: String,
    journal: TextBuffer,
    journal_date: String,
    query: String,
    results: Vec<lib::Hit>,
    /// Searching the documents, not the journal.
    search_docs: bool,
    results_sel: usize,
    searched: bool,
    typewriter: TextBuffer,
    rename: String,
    export_sel: usize,
    export_code: Option<String>,
    menu: Option<Menu>,
    confirm: Option<Confirm>,
    status: String,
    today: Option<String>,
    cols: usize,
    rows: usize,
    top: usize,
    preview: Vec<PreviewLine>,
    preview_top: usize,
    /// Where the preview was opened.
    preview_from: usize,
    /// Preview lines that fit on the screen, told by the shell.
    preview_shown: usize,
    /// Screen that Find or the outline goes back to.
    tool_return: ScreenId,
    find: String,
    replace: String,
    /// Which of the two is being typed: 0 = find, 1 = replace.
    find_field: usize,
    /// The match the cursor was put on: its start and end column.
    found: Option<(Cursor, usize)>,
    outline: Vec<(String, usize)>,
    outline_sel: usize,
    /// Documents looked at in the list: name, words and beginning, newest last.
    peeks: Vec<(String, usize, String)>,
    /// Words written per day.
    days: Days,
    days_changed: bool,
    /// The words per day couldn't be read: `days` has only what came since.
    days_unread: bool,
    /// The list of documents couldn't be read, which is not the same as empty.
    docs_unread: bool,
    /// Words already counted in the document, the journal entry and the draft.
    counted: [usize; 3],
}

pub const HOME_ITEMS: [&str; 5] = ["Documents", "Journal", "Typewriter", "Settings", "Help"];
pub const EXPORT_ITEMS: [&str; 2] = ["TCP (one-time code)", "USB keyboard (autotype)"];

impl<K: Kv> Writer<K> {
    pub fn new(mut kv: K) -> Self {
        let (config, config_locked, status) = match lib::load_config(&mut kv) {
            Ok(c) => (c, false, String::new()),
            Err(e) => (Config::default(), e == LibError::Newer, format!("Settings: {}", e.message())),
        };
        let mut w = Self {
            kv,
            screen: ScreenId::Home,
            help_return: ScreenId::Home,
            preview_return: ScreenId::Editor,
            home_details: Default::default(),
            home_sel: (config.default_mode as usize).min(2),
            config,
            config_locked,
            docs: Vec::new(),
            docs_sel: 0,
            settings_sel: 0,
            editor: TextBuffer::new(),
            doc_name: String::new(),
            journal: TextBuffer::new(),
            journal_date: String::new(),
            query: String::new(),
            results: Vec::new(),
            search_docs: false,
            results_sel: 0,
            searched: false,
            typewriter: TextBuffer::new(),
            rename: String::new(),
            export_sel: 0,
            export_code: None,
            menu: None,
            confirm: None,
            status,
            today: None,
            cols: 40,
            rows: 12,
            top: 0,
            preview: Vec::new(),
            preview_top: 0,
            preview_from: 0,
            preview_shown: 10,
            tool_return: ScreenId::Editor,
            find: String::new(),
            replace: String::new(),
            find_field: 0,
            found: None,
            outline: Vec::new(),
            outline_sel: 0,
            peeks: Vec::new(),
            days: Days::default(),
            days_changed: false,
            days_unread: false,
            docs_unread: false,
            counted: [0; 3],
        };
        w.load_days();
        w.refresh_home();
        w
    }

    pub fn kv(&mut self) -> &mut K { &mut self.kv }

    // ---------------------------------------------------------------- view

    pub fn screen(&self) -> ScreenId { self.screen }

    pub fn menu(&self) -> Option<&Menu> { self.menu.as_ref() }

    pub fn confirm(&self) -> Option<&Confirm> { self.confirm.as_ref() }

    pub fn status(&self) -> &str { &self.status }

    pub fn config(&self) -> Config { self.config }

    pub fn home_selected(&self) -> usize { self.home_sel }

    /// Name and a line about what's in it, for each home item.
    pub fn home_items(&self) -> Vec<(&'static str, &str)> {
        HOME_ITEMS.iter().zip(&self.home_details).map(|(n, d)| (*n, d.as_str())).collect()
    }

    pub fn docs(&self) -> &[String] { &self.docs }

    pub fn docs_selected(&self) -> usize { self.docs_sel }

    pub fn doc_name(&self) -> &str { &self.doc_name }

    pub fn journal_date(&self) -> &str { &self.journal_date }

    pub fn query(&self) -> &str { &self.query }

    pub fn results(&self) -> &[lib::Hit] { &self.results }

    pub fn searching_docs(&self) -> bool { self.search_docs }

    /// Has the search been run since the last letter was typed?
    pub fn searched(&self) -> bool { self.searched }

    pub fn results_selected(&self) -> usize { self.results_sel }

    pub fn rename_input(&self) -> &str { &self.rename }

    pub fn export_selected(&self) -> usize { self.export_sel }

    pub fn export_code(&self) -> Option<&str> { self.export_code.as_deref() }

    pub fn settings_selected(&self) -> usize { self.settings_sel }

    pub fn settings_rows(&self) -> Vec<String> {
        let mode = ["Documents", "Journal", "Typewriter"][(self.config.default_mode as usize).min(2)];
        vec![
            format!("Save by itself: {}", if self.config.autosave { "on" } else { "off" }),
            format!("Line numbers: {}", if self.config.show_line_numbers { "on" } else { "off" }),
            format!("Start on: {mode}"),
            format!("Just the page: {}", if self.config.plain { "on" } else { "off" }),
            match self.config.goal {
                0 => "Word goal: off".into(),
                n => format!("Word goal: {} words", crate::text::group_thousands(n as usize)),
            },
        ]
    }

    /// The buffer shown on the current editing (or preview) screen.
    pub fn buffer(&self) -> &TextBuffer {
        match self.screen {
            ScreenId::Journal => &self.journal,
            ScreenId::Search if !self.search_docs => &self.journal,
            ScreenId::Typewriter | ScreenId::Summary => &self.typewriter,
            ScreenId::Preview if self.preview_return == ScreenId::Journal => &self.journal,
            ScreenId::Find | ScreenId::Outline if self.tool_return == ScreenId::Journal => &self.journal,
            _ => &self.editor,
        }
    }

    /// Words written, and the goal if there is one, on screens for writing.
    pub fn progress(&self) -> Option<(usize, Option<usize>)> {
        matches!(self.screen, ScreenId::Editor | ScreenId::Journal | ScreenId::Typewriter | ScreenId::Summary)
            .then(|| (self.buffer().word_count(), Some(self.config.goal as usize).filter(|&g| g > 0)))
    }

    /// `(find, replace, which is being typed)`.
    pub fn find_fields(&self) -> (&str, &str, usize) { (&self.find, &self.replace, self.find_field) }

    /// How often the text to find occurs.
    pub fn find_count(&self) -> usize { self.buffer().find_all(&self.find).len() }

    /// Headings of the document, and the one marked.
    pub fn outline(&self) -> (Vec<&str>, usize) { (self.outline.iter().map(|(t, _)| t.as_str()).collect(), self.outline_sel) }

    /// Words in the marked document of the list, and how it begins.
    /// `None` until it has been read: see [`look`](Self::look).
    pub fn docs_peek(&self) -> Option<(usize, &str)> {
        let name = self.docs.get(self.docs_sel)?;
        self.peeks.iter().find(|p| p.0 == *name).map(|p| (p.1, p.2.as_str()))
    }

    /// Words written on each of the last `n` days, today last, and how many
    /// days in a row there were. `None` if the clock isn't set.
    pub fn last_days(&self, n: u32) -> Option<(Vec<u32>, u32)> {
        let today = self.day()?;
        Some((self.days.last(today, n), self.days.streak(today)))
    }

    /// Today as a day number.
    fn day(&self) -> Option<u32> { Some((crate::dates::date_to_epoch_ms(self.today.as_ref()?)? / 86_400_000) as u32) }

    /// Only the text on the screen?
    pub fn plain(&self) -> bool {
        self.config.plain && matches!(self.screen, ScreenId::Editor | ScreenId::Journal | ScreenId::Typewriter)
    }

    /// Words, characters, lines of the typewriter session.
    pub fn summary(&self) -> (usize, usize, usize) {
        (self.typewriter.word_count(), self.typewriter.char_count(), self.typewriter.line_count())
    }

    fn wrap_width(&self) -> usize {
        let gutter = if self.numbers() { GUTTER } else { 0 };
        self.cols.saturating_sub(gutter).max(4)
    }

    /// Line numbers on this screen?
    pub fn numbers(&self) -> bool { self.config.show_line_numbers && self.screen != ScreenId::Typewriter && !self.plain() }

    /// Visible rows of the current editing screen.
    pub fn edit_rows(&self) -> Vec<RowView> {
        let buf = self.buffer();
        let rows = wrap::window(buf, self.wrap_width(), self.top, self.rows);
        let (crow, ccell) = wrap::position(buf, self.wrap_width());
        let numbers = self.numbers();
        rows.iter()
            .enumerate()
            .map(|(i, r)| {
                let line = &buf.lines()[r.line];
                let found = self.found.filter(|(at, end)| at.line == r.line && at.col < r.end && *end > r.start).map(|(at, end)| {
                    let cell = |col: usize| crate::text::cells(&line[r.start..col.clamp(r.start, r.end)]);
                    (cell(at.col), cell(end))
                });
                RowView {
                    found,
                    text: line[r.start..r.end].to_string(),
                    line_no: (numbers && r.start == 0).then_some(r.line + 1),
                    cursor: (self.top + i == crow).then_some(ccell),
                    kind: LineKind::classify(line),
                }
            })
            .collect()
    }

    /// Preview lines from the current scroll position.
    pub fn preview_lines(&self) -> &[PreviewLine] { &self.preview[self.preview_top.min(self.preview.len())..] }

    /// Words in the text being read.
    pub fn preview_words(&self) -> usize { self.buffer().word_count() }

    /// How much of the text is above the bottom of the preview, in percent.
    pub fn preview_percent(&self) -> usize { (self.preview_top + self.preview_shown).min(self.preview.len()) * 100 / self.preview.len().max(1) }

    /// The shell says how many preview lines fitted, for turning whole pages.
    pub fn set_preview_shown(&mut self, n: usize) { self.preview_shown = n.max(1); }

    pub fn preview_of_journal(&self) -> bool { self.preview_return == ScreenId::Journal }

    pub fn preview_top(&self) -> usize { self.preview_top }

    pub fn help_text(&self) -> &'static str { help(self.help_return) }

    // ------------------------------------------------------------- inputs

    /// Today's date (`YYYY-MM-DD`), or `None` if the clock isn't set.
    pub fn set_today(&mut self, today: Option<String>) {
        if self.today != today {
            self.today = today;
            self.refresh_home();
        }
    }

    /// Editing area size in monospace cells and rows.
    pub fn set_geometry(&mut self, cols: usize, rows: usize) {
        self.cols = cols.max(4);
        self.rows = rows.max(1);
        self.ensure_visible();
    }

    pub fn on_key(&mut self, key: Key) -> Effect {
        self.status.clear();
        let effect = if self.confirm.is_some() {
            self.confirm_key(key)
        } else if self.menu.is_some() {
            self.menu_key(key)
        } else {
            match self.screen {
                ScreenId::Home => self.home_key(key),
                ScreenId::Docs => self.docs_key(key),
                ScreenId::Editor => self.editor_key(key),
                ScreenId::Preview => self.preview_key(key),
                ScreenId::Journal => self.journal_key(key),
                ScreenId::Search => self.search_key(key),
                ScreenId::Typewriter => self.typewriter_key(key),
                ScreenId::Summary => self.summary_key(key),
                ScreenId::Settings => self.settings_key(key),
                ScreenId::Help => {
                    if matches!(key, Key::Enter | Key::Backspace | Key::F(1) | Key::F(4)) {
                        self.screen = self.help_return;
                    }
                    Effect::None
                }
                ScreenId::Rename => self.rename_key(key),
                ScreenId::Find => self.find_key(key),
                ScreenId::Outline => self.outline_key(key),
                ScreenId::Export => self.export_key(key),
                ScreenId::Exporting => {
                    if key.is_back() {
                        self.screen = ScreenId::Editor;
                        self.export_code = None;
                        self.status = "Export cancelled".into();
                        Effect::CancelExport
                    } else {
                        Effect::None
                    }
                }
            }
        };
        self.ensure_visible();
        effect
    }

    /// Is there something to do when no key comes for a moment? Then the shell
    /// calls [`look`](Self::look) soon and [`save_quietly`](Self::save_quietly) a little later.
    pub fn waiting(&self) -> bool { self.needs_look() || self.unsaved() }

    fn needs_look(&self) -> bool { self.screen == ScreenId::Docs && !self.docs.is_empty() && self.docs_peek().is_none() }

    fn unsaved(&self) -> bool {
        self.typewriter.modified || (self.config.autosave && ((self.editor.modified && !self.doc_name.is_empty()) || (self.journal.modified && !self.journal_date.is_empty())))
    }

    /// Nobody is typing: save, so that a flat battery costs a sentence at most.
    /// Says nothing unless it fails.
    pub fn save_quietly(&mut self) {
        if self.unsaved() {
            let status = core::mem::take(&mut self.status);
            self.save_all();
            if self.status == "Saved" || self.status.is_empty() {
                self.status = status;
            }
        }
    }

    /// Focus lost: autosave edits (if enabled) and always keep the typewriter draft.
    pub fn on_background(&mut self) {
        self.save_all();
        self.save_days();
    }

    fn save_all(&mut self) {
        if self.config.autosave {
            if self.editor.modified && !self.doc_name.is_empty() {
                self.save_doc();
            }
            if self.journal.modified && !self.journal_date.is_empty() {
                self.save_journal();
            }
        }
        self.save_draft();
    }

    /// The set of open PDDB bases changed: drop anything that may have come
    /// from a basis that just closed, unless it has unsaved edits.
    pub fn reload(&mut self) {
        match lib::load_config(&mut self.kv) {
            Ok(c) => {
                self.config = c;
                self.config_locked = false;
            }
            Err(e) => {
                self.config_locked = e == LibError::Newer;
                self.status = format!("Settings: {}", e.message());
            }
        }
        if matches!(self.screen, ScreenId::Find | ScreenId::Outline) {
            self.screen = self.tool_return;
        }
        self.found = None;
        self.peeks.clear();
        if !self.days_changed {
            self.load_days();
        }
        self.refresh_docs();
        self.refresh_home();
        let editing_doc = matches!(
            self.screen,
            ScreenId::Editor | ScreenId::Rename | ScreenId::Export
        ) || (self.screen == ScreenId::Preview && self.preview_return == ScreenId::Editor);
        if editing_doc {
            if self.editor.modified {
                self.status = "Storage changed; F3 saves to the open basis".into();
            } else if self.docs.contains(&self.doc_name) {
                let name = self.doc_name.clone();
                self.open_doc(&name);
            } else {
                self.screen = ScreenId::Docs;
            }
        }
        if !self.journal.modified && !self.journal_date.is_empty() {
            self.journal = match lib::load_entry(&mut self.kv, &self.journal_date) {
                Ok(t) => TextBuffer::from_text(&t.unwrap_or_default()),
                Err(e) => {
                    // An empty page here would be saved over the entry.
                    self.status = format!("Journal: {}", e.message());
                    self.journal_date.clear();
                    if self.screen == ScreenId::Journal || (self.screen == ScreenId::Preview && self.preview_return == ScreenId::Journal) {
                        self.screen = ScreenId::Home;
                    }
                    TextBuffer::new()
                }
            };
        }
        if !self.typewriter.modified && matches!(self.screen, ScreenId::Typewriter | ScreenId::Summary) {
            self.typewriter = match lib::load_draft(&mut self.kv) {
                Ok(t) => TextBuffer::from_text(&t.unwrap_or_default()),
                Err(e) => {
                    self.status = format!("Draft: {}", e.message());
                    self.screen = ScreenId::Home;
                    TextBuffer::new()
                }
            };
        }
        self.counted = [self.editor.word_count(), self.journal.word_count(), self.typewriter.word_count()];
        if self.screen == ScreenId::Preview {
            self.preview = preview(&self.buffer().text());
        }
        self.ensure_visible();
    }

    pub fn export_started(&mut self, code: String) {
        if self.screen == ScreenId::Exporting {
            self.export_code = Some(code);
        }
    }

    pub fn export_finished(&mut self, result: Result<usize, String>) {
        if self.screen == ScreenId::Exporting {
            self.screen = ScreenId::Editor;
        }
        self.export_code = None;
        self.status = match result {
            Ok(n) => format!("Exported {n} bytes"),
            Err(e) => format!("Export failed: {e}"),
        };
    }

    // ----------------------------------------------------------- helpers

    fn ensure_visible(&mut self) {
        if !matches!(self.screen, ScreenId::Editor | ScreenId::Journal | ScreenId::Typewriter) {
            return;
        }
        let width = self.wrap_width();
        match self.screen {
            ScreenId::Journal => self.journal.measure(width),
            ScreenId::Typewriter => self.typewriter.measure(width),
            _ => self.editor.measure(width),
        }
        let buf = self.buffer();
        let (crow, _) = wrap::position(buf, width);
        self.top = wrap::scroll_to(self.top.min(wrap::total(buf, width).saturating_sub(1)), crow, self.rows);
    }

    fn open_menu(&mut self, items: Vec<(&'static str, char, MenuAction)>) { self.menu = Some(Menu { items, selected: 0 }); }

    fn show_help(&mut self) {
        self.help_return = self.screen;
        self.screen = ScreenId::Help;
    }

    fn set_screen(&mut self, s: ScreenId) {
        self.screen = s;
        self.top = 0;
        self.found = None;
        self.preview = Vec::new();
        if s == ScreenId::Home {
            self.save_days();
            self.refresh_home();
        }
    }

    fn refresh_home(&mut self) {
        let docs = lib::list_docs(&mut self.kv).map(|d| d.len());
        let days = lib::journal_dates(&mut self.kv).map(|d| d.len());
        let words = |t: &str| t.split_whitespace().count();
        let journal = match &self.today {
            None => "Set the device's clock first".into(),
            Some(d) => match lib::load_entry(&mut self.kv, d) {
                Ok(Some(t)) if self.config.goal > 0 => {
                    let goal = crate::text::group_thousands(self.config.goal as usize);
                    format!("{}: {} of {goal} words", long_date(d), crate::text::group_thousands(words(&t)))
                }
                Ok(Some(t)) => format!("{}: {} so far", long_date(d), count(words(&t), "word")),
                Err(e) => e.message(),
                Ok(None) if days == Ok(0) => format!("{}: a good day to start", long_date(d)),
                Ok(None) => format!("{}: not written yet", long_date(d)),
            },
        };
        let draft = if self.typewriter.is_blank() {
            lib::load_draft(&mut self.kv).map(|t| t.map_or(0, |t| words(&t)))
        } else {
            Ok(self.typewriter.word_count())
        };
        self.home_details = [
            match docs {
                Ok(0) => "Markdown, with a preview".into(),
                Ok(n) => format!("{}, in markdown", count(n, "document")),
                Err(_) => "Couldn't read them just now".into(),
            },
            journal,
            match draft {
                Ok(0) => "Forward only. No going back to fix it.".into(),
                Ok(n) => format!("{} waiting to go on", count(n, "word")),
                Err(e) => e.message(),
            },
            if self.config.autosave { "Saves by itself when you pause" } else { "Saves only when you say so" }.into(),
            "What every key does".into(),
        ];
    }

    fn refresh_docs(&mut self) {
        match lib::list_docs(&mut self.kv) {
            Ok(d) => {
                self.docs = d;
                self.docs_unread = false;
            }
            Err(e) => {
                self.docs.clear();
                self.docs_unread = true;
                self.status = format!("Couldn't read the list: {}", e.message());
            }
        }
        self.docs_sel = self.docs_sel.min(self.docs.len().saturating_sub(1));
        self.peeks.retain(|p| self.docs.contains(&p.0) && p.0 != self.doc_name);
    }

    /// Read the beginning of the marked document. A long one takes a moment,
    /// so the shell calls this when the marker has stopped moving.
    pub fn look(&mut self) {
        if !self.needs_look() {
            return;
        }
        let name = self.docs[self.docs_sel].clone();
        let peek = match lib::load_doc(&mut self.kv, &name) {
            Ok(text) => {
                let text = text.unwrap_or_default();
                let mut start = String::new();
                // The first lines will do, not the whole of a long document.
                let head = text.char_indices().nth(6 * PEEK).map_or(text.as_str(), |(i, _)| &text[..i]);
                for l in preview(head) {
                    // The title usually says the name again.
                    if l.text.trim().is_empty() || (start.is_empty() && l.text.trim() == name) {
                        continue;
                    }
                    if !start.is_empty() {
                        start.push('\n');
                    }
                    if let Some(m) = l.marker {
                        start.push_str(&m);
                        start.push(' ');
                    }
                    start.push_str(l.text.trim());
                    if start.chars().count() > PEEK {
                        break;
                    }
                }
                (name, text.split_whitespace().count(), crate::text::truncate_chars(&start, PEEK))
            }
            Err(e) => (name, 0, e.message()),
        };
        if self.peeks.len() >= PEEKS {
            self.peeks.remove(0);
        }
        self.peeks.push(peek);
    }

    /// Count what was written since the last save towards today.
    fn count_words(&mut self, which: usize) {
        let now = [&self.editor, &self.journal, &self.typewriter][which].word_count();
        let more = now as i64 - self.counted[which] as i64;
        self.counted[which] = now;
        if let Some(day) = self.day().filter(|_| more != 0) {
            self.days.add(day, more);
            self.days_changed = true;
        }
    }

    fn load_days(&mut self) {
        let read = lib::load_days(&mut self.kv);
        self.days_unread = read.is_err();
        self.days = read.unwrap_or_default();
    }

    /// Is the list of documents empty only because it couldn't be read?
    pub fn docs_unread(&self) -> bool { self.docs_unread }

    fn save_days(&mut self) {
        if self.days_changed && self.days_unread {
            // Add what came since to what is there, never put it in its place.
            let Ok(mut all) = lib::load_days(&mut self.kv) else { return };
            all.join(&self.days);
            self.days = all;
            self.days_unread = false;
        }
        if self.days_changed && lib::save_days(&mut self.kv, &self.days).is_ok() {
            self.days_changed = false;
        }
    }

    fn report(&mut self, r: Result<(), LibError>, ok: &str) -> bool {
        match r {
            Ok(()) => {
                if !ok.is_empty() {
                    self.status = ok.into();
                }
                true
            }
            Err(e) => {
                self.status = format!("Not saved: {}", e.message());
                false
            }
        }
    }

    fn save_doc(&mut self) -> bool {
        let r = lib::save_doc(&mut self.kv, &self.doc_name, &self.editor.text());
        let ok = self.report(r, "Saved");
        if ok {
            self.editor.modified = false;
            self.count_words(0);
        }
        ok
    }

    fn save_journal(&mut self) -> bool {
        let r = lib::save_entry(&mut self.kv, &self.journal_date, &self.journal.text());
        let ok = self.report(r, "Saved");
        if ok {
            self.journal.modified = false;
            self.count_words(1);
        }
        ok
    }

    /// Save what is being edited or previewed.
    fn save_shown(&mut self) -> bool {
        let journal = self.screen == ScreenId::Journal
            || (self.screen == ScreenId::Preview && self.preview_return == ScreenId::Journal);
        if journal {
            self.save_journal()
        } else {
            self.save_doc()
        }
    }

    fn save_draft(&mut self) {
        if self.typewriter.modified {
            let r = lib::save_draft(&mut self.kv, &self.typewriter.text());
            if self.report(r, "") {
                self.typewriter.modified = false;
                self.count_words(2);
            }
        }
    }

    fn save_config(&mut self) {
        if self.config_locked {
            self.status = "Settings unreadable; change not saved".into();
            return;
        }
        let r = lib::save_config(&mut self.kv, &self.config);
        self.report(r, "");
    }

    fn new_doc(&mut self) {
        self.refresh_docs();
        if self.docs_unread {
            // "Untitled" could be there already.
            return;
        }
        self.doc_name = lib::next_name(&self.docs, "Untitled");
        self.editor = TextBuffer::new();
        self.counted[0] = 0;
        self.set_screen(ScreenId::Editor);
    }

    fn open_doc(&mut self, name: &str) {
        match lib::load_doc(&mut self.kv, name) {
            Ok(text) => {
                self.editor = TextBuffer::from_text(&text.unwrap_or_default());
                self.counted[0] = self.editor.word_count();
                self.doc_name = name.to_string();
                self.set_screen(ScreenId::Editor);
            }
            Err(e) => self.status = e.message(),
        }
    }

    fn open_journal(&mut self, date: &str) -> bool {
        match lib::load_entry(&mut self.kv, date) {
            Ok(text) => {
                self.journal = TextBuffer::from_text(&text.unwrap_or_default());
                // Carry on from where the entry stops.
                self.journal.set_cursor(usize::MAX, usize::MAX);
                self.counted[1] = self.journal.word_count();
                self.journal_date = date.to_string();
                self.set_screen(ScreenId::Journal);
                true
            }
            Err(e) => {
                self.status = e.message();
                false
            }
        }
    }

    /// Save the journal if needed, then go to `date`.
    fn journal_goto(&mut self, date: String) {
        if self.journal.modified && !self.save_journal() {
            return;
        }
        self.open_journal(&date);
    }

    /// Menu items for changing text, on both editing screens.
    fn edit_items(&self) -> Vec<(&'static str, char, MenuAction)> {
        let mut items = vec![
            ("Undo", 'u', MenuAction::Undo),
            ("Redo", 'r', MenuAction::Redo),
            ("Find and replace", 'f', MenuAction::Find),
        ];
        if !self.find.is_empty() {
            items.push(("Find next", 'g', MenuAction::FindNext));
        }
        if self.found.is_some() {
            items.push(("Replace this one", 'e', MenuAction::ReplaceNext));
        }
        if self.buffer().can_undo() {
            items.push(("Back to how it was", 'b', MenuAction::AsOpened));
        }
        items.push((self.plain_label(), 'w', MenuAction::Plain));
        items
    }

    fn plain_label(&self) -> &'static str { if self.config.plain { "Show the frame" } else { "Just the page" } }

    fn editor_items(&self) -> Vec<(&'static str, char, MenuAction)> {
        let mut items = vec![("Save", 's', MenuAction::Save), ("Preview", 'p', MenuAction::Preview)];
        items.extend([
            ("Export", 'x', MenuAction::Export),
            ("Rename", 'm', MenuAction::Rename),
            ("Delete document", 'd', MenuAction::DeleteCurrent),
            ("New document", 'n', MenuAction::NewDoc),
        ]);
        items.extend(self.edit_items());
        items.extend([("Go to a heading", 'h', MenuAction::Outline), ("Help", '?', MenuAction::Help)]);
        items
    }

    fn journal_items(&self) -> Vec<(&'static str, char, MenuAction)> {
        let mut items = vec![
            ("Save", 's', MenuAction::Save),
            ("Previous day", '[', MenuAction::PrevDay),
            ("Next day", ']', MenuAction::NextDay),
            ("Today", 't', MenuAction::Today),
            ("Search all days", '/', MenuAction::Search),
            ("Preview", 'p', MenuAction::Preview),
        ];
        items.extend(self.edit_items());
        items.push(("Help", '?', MenuAction::Help));
        items
    }

    /// The text being edited, also from Find and the outline.
    fn text_mut(&mut self) -> &mut TextBuffer {
        let on = if matches!(self.screen, ScreenId::Find | ScreenId::Outline) { self.tool_return } else { self.screen };
        if on == ScreenId::Journal {
            &mut self.journal
        } else {
            &mut self.editor
        }
    }

    /// Put the cursor on the next match, from the top again after the last.
    fn find_next(&mut self) {
        let all = self.buffer().find_all(&self.find);
        let Some(first) = all.first().copied() else {
            self.found = None;
            self.status = if self.find.is_empty() { "Nothing to find yet".into() } else { "Not found".into() };
            return;
        };
        let here = self.text_mut().cursor();
        // The match under the cursor counts the first time only.
        let after = |at: Cursor| (at.line, at.col) >= (here.line, here.col) && self.found.map(|f| f.0) != Some(at);
        let (i, hit) = all.iter().copied().enumerate().find(|(_, m)| after(m.0)).unwrap_or((0, first));
        self.text_mut().set_cursor(hit.0.line, hit.1);
        self.found = Some(hit);
        if matches!(self.screen, ScreenId::Find) {
            self.screen = self.tool_return;
        }
        self.status = format!("{} of {}: F1 g next, F1 e replaces it", i + 1, all.len());
    }

    fn replace_next(&mut self) {
        let Some((at, end)) = self.found.take() else { return };
        let with = self.replace.clone();
        self.text_mut().replace(at, Cursor { line: at.line, col: end }, &with);
        if self.buffer().find_all(&self.find).is_empty() {
            self.status = "Replaced. That was the last one.".into();
        } else {
            self.find_next();
        }
    }

    fn find_key(&mut self, key: Key) -> Effect {
        let field = if self.find_field == 0 { &mut self.find } else { &mut self.replace };
        match key {
            Key::Up => self.find_field = 0,
            Key::Down => self.find_field = 1,
            Key::Enter => {
                self.found = None;
                self.find_next();
            }
            Key::F(3) => {
                let all = self.buffer().find_all(&self.find);
                if all.is_empty() {
                    self.status = "Not found: nothing replaced".into();
                } else {
                    let with = self.replace.clone();
                    self.text_mut().replace_all(&all, &with);
                    self.found = None;
                    self.screen = self.tool_return;
                    self.status = format!("Replaced {}. F1 u takes it back.", all.len());
                }
            }
            Key::Backspace if !field.is_empty() => {
                field.pop();
            }
            Key::Backspace if self.find_field == 1 => self.find_field = 0,
            Key::Backspace | Key::F(4) => self.screen = self.tool_return,
            Key::Char(c) if is_typable(c) && field.chars().count() < MAX_FIELD => field.push(c),
            _ => {}
        }
        Effect::None
    }

    fn open_outline(&mut self) {
        let mut items = vec![("Top".to_string(), 0)];
        let mut fence = false;
        for (i, line) in self.editor.lines().iter().enumerate() {
            if line.trim_start().starts_with("```") {
                fence = !fence;
            }
            let kind = LineKind::classify(line);
            let indent = match kind {
                LineKind::Heading1 => 0,
                LineKind::Heading2 => 1,
                LineKind::Heading3 => 2,
                _ => continue,
            };
            if !fence {
                let text = crate::markdown::inline(LineKind::strip_prefix(line, kind));
                items.push((format!("{}{}", "   ".repeat(indent), text.trim()), i));
            }
        }
        items.push(("End".to_string(), usize::MAX));
        let here = self.editor.cursor().line;
        self.outline_sel = items.iter().rposition(|&(_, l)| l <= here).unwrap_or(0);
        self.outline = items;
        self.tool_return = self.screen;
        self.screen = ScreenId::Outline;
    }

    fn outline_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Up => self.outline_sel = self.outline_sel.saturating_sub(1),
            Key::Down => self.outline_sel = (self.outline_sel + 1).min(self.outline.len().saturating_sub(1)),
            Key::Enter => {
                let line = self.outline.get(self.outline_sel).map_or(0, |o| o.1);
                let col = if line == usize::MAX { usize::MAX } else { 0 };
                self.text_mut().set_cursor(line, col);
                self.screen = self.tool_return;
                // Show what follows the heading, not just the heading.
                if line != usize::MAX {
                    self.top = usize::MAX;
                }
                self.found = None;
            }
            k if k.is_back() => self.screen = self.tool_return,
            _ => {}
        }
        Effect::None
    }

    fn edit_key(&mut self, key: Key) {
        self.found = None;
        let width = self.wrap_width();
        let buf = match self.screen {
            ScreenId::Journal => &mut self.journal,
            _ => &mut self.editor,
        };
        match key {
            Key::Up => wrap::move_vertical(buf, width, -1),
            Key::Down => wrap::move_vertical(buf, width, 1),
            Key::Left => buf.move_left(),
            Key::Right => buf.move_right(),
            Key::Enter => buf.newline(),
            Key::Backspace => buf.delete_back(),
            Key::Char(c) if is_typable(c) => buf.insert_char(c),
            _ => {}
        }
    }

    // ---------------------------------------------------------- screens

    fn home_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Up => self.home_sel = self.home_sel.saturating_sub(1),
            Key::Down => self.home_sel = (self.home_sel + 1).min(HOME_ITEMS.len() - 1),
            Key::Enter => match self.home_sel {
                0 => {
                    self.refresh_docs();
                    self.set_screen(ScreenId::Docs);
                }
                1 => match self.today.clone() {
                    Some(d) => {
                        self.open_journal(&d);
                    }
                    None => self.status = "Clock not set: set the time before using the journal".into(),
                },
                2 => {
                    if self.typewriter.is_blank() && !self.typewriter.modified {
                        match lib::load_draft(&mut self.kv) {
                            Ok(Some(t)) => {
                                self.typewriter = TextBuffer::from_text(&t);
                                self.typewriter.set_cursor(usize::MAX, usize::MAX);
                                self.counted[2] = self.typewriter.word_count();
                                self.status = "Resumed your draft".into();
                            }
                            Ok(None) => self.typewriter = TextBuffer::new(),
                            Err(e) => {
                                self.status = format!("Draft: {}", e.message());
                                return Effect::None;
                            }
                        }
                    }
                    self.set_screen(ScreenId::Typewriter);
                }
                3 => self.set_screen(ScreenId::Settings),
                _ => self.show_help(),
            },
            Key::F(1) => self.open_menu(vec![("Help", '?', MenuAction::Help)]),
            k if k.is_back() => return Effect::Leave,
            _ => {}
        }
        Effect::None
    }

    fn docs_key(&mut self, key: Key) -> Effect {
        let n = self.docs.len();
        match key {
            Key::Up => self.docs_sel = self.docs_sel.saturating_sub(1),
            Key::Down => self.docs_sel = (self.docs_sel + 1).min(n.saturating_sub(1)),
            Key::Enter if n > 0 => {
                let name = self.docs[self.docs_sel].clone();
                self.open_doc(&name);
            }
            Key::Char('n') => self.new_doc(),
            Key::Char('/' | 's') if n > 0 => self.open_search(true),
            Key::Char('d') if n > 0 => self.ask_delete(self.docs[self.docs_sel].clone()),
            Key::F(1) => self.open_menu(vec![
                ("Open", 'o', MenuAction::OpenDoc),
                ("New document", 'n', MenuAction::NewDoc),
                ("Search them all", '/', MenuAction::Search),
                ("Delete selected", 'd', MenuAction::DeleteSelected),
                ("Help", '?', MenuAction::Help),
            ]),
            k if k.is_back() => self.set_screen(ScreenId::Home),
            _ => {}
        }
        Effect::None
    }

    fn open_search(&mut self, docs: bool) {
        self.search_docs = docs;
        self.query.clear();
        self.results.clear();
        self.searched = false;
        self.screen = ScreenId::Search;
    }

    fn ask_delete(&mut self, name: String) {
        self.confirm = Some(Confirm {
            text: format!("Delete \"{name}\"? This can't be undone."),
            hint: "y delete   n / F4 keep",
            kind: ConfirmKind::DeleteDoc(name),
        });
    }

    fn editor_key(&mut self, key: Key) -> Effect {
        match key {
            Key::F(1) => self.open_menu(self.editor_items()),
            Key::F(2) => self.enter_preview(),
            Key::F(3) => {
                self.save_doc();
            }
            Key::F(4) => self.leave_editor(),
            k => self.edit_key(k),
        }
        Effect::None
    }

    fn leave_editor(&mut self) {
        // What saves by itself needn't ask.
        if self.editor.modified && (!self.config.autosave || !self.save_doc()) {
            self.confirm = Some(Confirm {
                text: format!("Save changes to \"{}\"?", self.doc_name),
                hint: "y save   n discard   F4 cancel",
                kind: ConfirmKind::LeaveEditor,
            });
        } else {
            self.leave_doc();
        }
    }

    /// Back to the list, with this document first if it was written in.
    fn leave_doc(&mut self) {
        if self.editor.can_undo() && lib::doc_to_front(&mut self.kv, &self.doc_name).is_ok() {
            self.docs_sel = 0;
        }
        self.refresh_docs();
        self.docs_sel = self.docs.iter().position(|d| *d == self.doc_name).unwrap_or(self.docs_sel);
        self.set_screen(ScreenId::Docs);
    }

    fn enter_preview(&mut self) {
        self.preview = preview(&self.buffer().text());
        self.preview_return = self.screen;
        self.screen = ScreenId::Preview;
        // Start reading where the writing is.
        let line = self.buffer().cursor().line;
        let here = self.preview.iter().rposition(|p| p.line <= line).unwrap_or(0);
        // With about half a page before it, to know where one is.
        let mut rows = 0;
        self.preview_top = here;
        while self.preview_top > 0 && rows < 11 {
            self.preview_top -= 1;
            rows += 1 + self.preview[self.preview_top].text.chars().count() / 44;
        }
        self.preview_from = self.preview_top;
    }

    /// Back to writing, at the place read last if the page was turned.
    fn leave_preview(&mut self) {
        self.screen = self.preview_return;
        if let Some(line) = self.preview.get(self.preview_top).map(|p| p.line).filter(|_| self.preview_top != self.preview_from) {
            self.text_mut().set_cursor(line, 0);
            self.top = usize::MAX;
        }
        self.preview = Vec::new();
    }

    fn preview_key(&mut self, key: Key) -> Effect {
        let len = self.preview.len();
        // Turn a page, keeping one line of it.
        let page = self.preview_shown.saturating_sub(1).max(1);
        match key {
            Key::Up => self.preview_top = self.preview_top.saturating_sub(1),
            Key::Down => self.preview_top = (self.preview_top + 1).min(len.saturating_sub(1)),
            Key::Left => self.preview_top = self.preview_top.saturating_sub(page),
            Key::Right | Key::Char(' ') => self.preview_top = (self.preview_top + page).min(len.saturating_sub(1)),
            Key::F(1) => {
                let mut items = if self.preview_return == ScreenId::Journal { self.journal_items() } else { self.editor_items() };
                // Here the same place in the menu goes the other way.
                for i in items.iter_mut().filter(|i| i.2 == MenuAction::Preview) {
                    i.0 = "Edit";
                }
                self.open_menu(items);
            }
            Key::F(3) => {
                self.save_shown();
            }
            Key::F(2) | Key::F(4) | Key::Backspace => self.leave_preview(),
            _ => {}
        }
        Effect::None
    }

    fn journal_key(&mut self, key: Key) -> Effect {
        match key {
            Key::F(1) => self.open_menu(self.journal_items()),
            Key::F(2) => self.enter_preview(),
            Key::F(3) => {
                self.save_journal();
            }
            Key::F(4) => {
                if !self.journal.modified || self.save_journal() {
                    self.set_screen(ScreenId::Home);
                }
            }
            k => self.edit_key(k),
        }
        Effect::None
    }

    fn search_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Up => self.results_sel = self.results_sel.saturating_sub(1),
            Key::Down => self.results_sel = (self.results_sel + 1).min(self.results.len().saturating_sub(1)),
            Key::Enter => {
                if !self.searched {
                    let search = if self.search_docs { lib::search_docs } else { lib::search_journal };
                    match search(&mut self.kv, &self.query, SEARCH_LIMIT) {
                        Ok(r) => {
                            self.results = r;
                            self.results_sel = 0;
                            self.searched = true;
                            if self.results.is_empty() {
                                self.status = "No matches".into();
                            }
                        }
                        Err(e) => self.status = e.message(),
                    }
                } else if let Some((place, _, line)) = self.results.get(self.results_sel).cloned() {
                    if self.search_docs {
                        self.open_doc(&place);
                    } else {
                        self.journal_goto(place);
                    }
                    // On the very line.
                    if matches!(self.screen, ScreenId::Editor | ScreenId::Journal) {
                        self.text_mut().set_cursor(line, 0);
                        self.find = self.query.clone();
                        self.find_next();
                    }
                }
            }
            Key::Backspace if self.query.is_empty() => self.leave_search(),
            Key::Backspace => {
                self.query.pop();
                self.searched = false;
                self.results.clear();
            }
            Key::F(4) => self.leave_search(),
            Key::Char(c) if is_typable(c) && self.query.chars().count() < MAX_FIELD => {
                self.query.push(c);
                self.searched = false;
                self.results.clear();
            }
            _ => {}
        }
        Effect::None
    }

    fn leave_search(&mut self) { self.screen = if self.search_docs { ScreenId::Docs } else { ScreenId::Journal }; }

    fn typewriter_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Enter => self.typewriter.append_newline(),
            Key::Char(c) if is_typable(c) => self.typewriter.append_char(c),
            Key::F(1) => self.open_menu(vec![("Done (summary)", 'd', MenuAction::Done), (self.plain_label(), 'w', MenuAction::Plain), ("Help", '?', MenuAction::Help)]),
            Key::F(4) if self.typewriter.is_blank() => {
                // Nothing written: nothing to sum up.
                let _ = lib::delete_draft(&mut self.kv);
                self.typewriter = TextBuffer::new();
                self.set_screen(ScreenId::Home);
            }
            Key::F(4) => {
                self.save_draft();
                self.screen = ScreenId::Summary;
            }
            _ => {} // no backspace, no cursor movement: that's the point
        }
        Effect::None
    }

    fn summary_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Enter | Key::Char('s') => {
                self.refresh_docs();
                if self.docs_unread {
                    // The draft stays; "Freewrite" could be there already.
                    return Effect::None;
                }
                let name = lib::next_name(&self.docs, "Freewrite");
                let r = lib::save_doc(&mut self.kv, &name, &self.typewriter.text());
                if self.report(r, "") {
                    let _ = lib::delete_draft(&mut self.kv);
                    self.typewriter = TextBuffer::new();
                    self.status = format!("Saved as \"{name}\"");
                    self.set_screen(ScreenId::Home);
                }
            }
            Key::Char('d') => {
                self.confirm = Some(Confirm {
                    text: "Discard this session? This can't be undone.".into(),
                    hint: "y discard   n / F4 keep",
                    kind: ConfirmKind::DiscardDraft,
                })
            }
            Key::Char('k') => self.set_screen(ScreenId::Home), // draft stays saved
            k if k.is_back() => self.screen = ScreenId::Typewriter,
            _ => {}
        }
        Effect::None
    }

    fn settings_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Up => self.settings_sel = self.settings_sel.saturating_sub(1),
            Key::Down => self.settings_sel = (self.settings_sel + 1).min(4),
            Key::Enter | Key::Left | Key::Right => {
                match self.settings_sel {
                    0 => self.config.autosave = !self.config.autosave,
                    1 => self.config.show_line_numbers = !self.config.show_line_numbers,
                    3 => self.config.plain = !self.config.plain,
                    4 => {
                        let i = GOALS.iter().position(|&g| g == self.config.goal).unwrap_or(0);
                        let step = if key == Key::Left { GOALS.len() - 1 } else { 1 };
                        self.config.goal = GOALS[(i + step) % GOALS.len()];
                    }
                    _ => {
                        let step = if key == Key::Left { 2 } else { 1 };
                        self.config.default_mode = (self.config.default_mode + step) % 3;
                    }
                }
                self.save_config();
            }
            k if k.is_back() => self.set_screen(ScreenId::Home),
            _ => {}
        }
        Effect::None
    }

    fn rename_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Enter => {
                let saved = self.docs.contains(&self.doc_name);
                let result = if saved {
                    lib::rename_doc(&mut self.kv, &self.doc_name, &self.rename, &self.editor.text())
                } else {
                    // Never saved: only the name changes, but it must be free.
                    lib::validate_name(&self.rename).and_then(|n| {
                        if self.docs.contains(&n) {
                            Err(LibError::NameTaken)
                        } else {
                            Ok(n)
                        }
                    })
                };
                match result {
                    Ok(name) => {
                        if saved {
                            self.editor.modified = false;
                        }
                        self.doc_name = name;
                        self.refresh_docs();
                        self.screen = ScreenId::Editor;
                    }
                    Err(e) => self.status = e.message(),
                }
            }
            Key::Backspace => {
                self.rename.pop();
            }
            Key::F(4) => self.screen = ScreenId::Editor,
            Key::Char(c) if is_typable(c) && self.rename.chars().count() < lib::MAX_NAME_CHARS => self.rename.push(c),
            _ => {}
        }
        Effect::None
    }

    fn export_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Up => self.export_sel = 0,
            Key::Down => self.export_sel = 1,
            Key::Enter if self.export_sel == 0 => {
                self.screen = ScreenId::Exporting;
                self.export_code = None;
                return Effect::StartTcpExport(self.editor.text());
            }
            Key::Enter => {
                let text = self.editor.text();
                let bad = untypable_over_usb(&text);
                if bad > 0 {
                    self.confirm = Some(Confirm {
                        text: format!("{bad} characters can't be typed by a USB keyboard and will be lost. Type anyway?"),
                        hint: "y type   n / F4 cancel",
                        kind: ConfirmKind::UsbAnyway,
                    });
                } else {
                    self.screen = ScreenId::Editor;
                    return Effect::UsbType(text);
                }
            }
            k if k.is_back() => self.screen = ScreenId::Editor,
            _ => {}
        }
        Effect::None
    }

    fn menu_key(&mut self, key: Key) -> Effect {
        let menu = self.menu.as_mut().expect("menu open");
        match key {
            Key::Up => menu.selected = menu.selected.saturating_sub(1),
            Key::Down => menu.selected = (menu.selected + 1).min(menu.items.len() - 1),
            Key::Enter => {
                let action = menu.items[menu.selected].2;
                self.menu = None;
                return self.menu_action(action);
            }
            Key::Char(c) => {
                if let Some(&(_, _, action)) = menu.items.iter().find(|i| i.1 == c.to_ascii_lowercase()) {
                    self.menu = None;
                    return self.menu_action(action);
                }
            }
            Key::F(1) | Key::F(4) | Key::Backspace => self.menu = None,
            _ => {}
        }
        Effect::None
    }

    fn menu_action(&mut self, action: MenuAction) -> Effect {
        // From the preview, everything but these happens in the editor.
        let previewing = self.screen == ScreenId::Preview;
        if previewing && !matches!(action, MenuAction::Save | MenuAction::Help) {
            self.leave_preview();
        }
        match action {
            MenuAction::Help => self.show_help(),
            MenuAction::Save => {
                self.save_shown();
            }
            MenuAction::Preview if previewing => {}
            MenuAction::Preview => self.enter_preview(),
            MenuAction::Export => {
                self.export_sel = 0;
                self.screen = ScreenId::Export;
            }
            MenuAction::Rename => {
                self.refresh_docs();
                self.rename = self.doc_name.clone();
                self.screen = ScreenId::Rename;
            }
            MenuAction::DeleteCurrent => self.ask_delete(self.doc_name.clone()),
            MenuAction::NewDoc => {
                if self.screen == ScreenId::Editor && self.editor.modified && !self.save_doc() {
                    return Effect::None;
                }
                self.new_doc();
            }
            MenuAction::OpenDoc => return self.docs_key(Key::Enter),
            MenuAction::DeleteSelected => return self.docs_key(Key::Char('d')),
            MenuAction::PrevDay => self.journal_goto(crate::dates::prev_day(&self.journal_date)),
            MenuAction::NextDay => self.journal_goto(crate::dates::next_day(&self.journal_date)),
            MenuAction::Today => match self.today.clone() {
                Some(d) => self.journal_goto(d),
                None => self.status = "Clock not set".into(),
            },
            MenuAction::Search => self.open_search(self.screen == ScreenId::Docs),
            MenuAction::Plain => {
                self.config.plain = !self.config.plain;
                self.save_config();
                if self.config.plain && self.status.is_empty() {
                    self.status = "F1 is still the menu, and F4 goes back.".into();
                }
            }
            MenuAction::AsOpened => {
                self.found = None;
                self.text_mut().undo_all();
                self.status = "As it was when you opened it. F1 r brings a change back.".into();
            }
            MenuAction::Done => return self.typewriter_key(Key::F(4)),
            MenuAction::Undo | MenuAction::Redo => {
                self.found = None;
                let undo = action == MenuAction::Undo;
                let buf = self.text_mut();
                let did = if undo { buf.undo() } else { buf.redo() };
                if !did {
                    self.status = if undo { "Nothing to undo" } else { "Nothing to redo" }.into();
                }
            }
            MenuAction::Find => {
                self.tool_return = self.screen;
                self.find_field = 0;
                self.screen = ScreenId::Find;
            }
            MenuAction::FindNext => self.find_next(),
            MenuAction::ReplaceNext => self.replace_next(),
            MenuAction::Outline => self.open_outline(),
        }
        Effect::None
    }

    fn confirm_key(&mut self, key: Key) -> Effect {
        let kind = self.confirm.as_ref().expect("confirm open").kind.clone();
        // Enter saves, but never deletes: it is too easy to press twice.
        let yes = matches!(key, Key::Char('y') | Key::Char('Y')) || (key == Key::Enter && kind == ConfirmKind::LeaveEditor);
        let no = matches!(key, Key::Char('n') | Key::Char('N'));
        let cancel = matches!(key, Key::F(4) | Key::Backspace);
        if !(yes || no || cancel) {
            return Effect::None;
        }
        self.confirm = None;
        match kind {
            ConfirmKind::DeleteDoc(name) if yes => {
                let r = lib::delete_doc(&mut self.kv, &name);
                if let Err(e) = r {
                    self.status = e.message();
                } else {
                    self.status = format!("Deleted \"{name}\"");
                    self.peeks.retain(|p| p.0 != name);
                    if name == self.doc_name {
                        self.editor = TextBuffer::new();
                        self.doc_name.clear();
                    }
                    self.refresh_docs();
                    self.set_screen(ScreenId::Docs);
                }
            }
            ConfirmKind::DiscardDraft if yes => {
                let _ = lib::delete_draft(&mut self.kv);
                self.typewriter = TextBuffer::new();
                self.set_screen(ScreenId::Home);
            }
            ConfirmKind::LeaveEditor if yes => {
                if self.save_doc() {
                    self.leave_doc();
                }
            }
            ConfirmKind::LeaveEditor if no => {
                self.editor.modified = false;
                self.refresh_docs();
                self.set_screen(ScreenId::Docs);
            }
            ConfirmKind::UsbAnyway if yes => {
                self.screen = ScreenId::Editor;
                return Effect::UsbType(self.editor.text());
            }
            _ => {}
        }
        Effect::None
    }
}

fn help(screen: ScreenId) -> &'static str {
    match screen {
        ScreenId::Editor => {
            "EDITOR\n\nF1  Menu: undo, find, headings, export...\n    Each item shows a letter: F1 u undoes\nF2  Read it. Scroll on, and F2 again\n    puts you there to write\nF3  Save\nF4  Back to documents\n\nWhen you pause, it saves by itself. F1 b goes back to how the text was when you opened it.\n\nF1 w leaves nothing but the page."
        }
        ScreenId::Docs => {
            "DOCUMENTS\n\nThe one you wrote in last is on top.\n\nUp/Down  Choose\nEnter  Open\nn  New document\n/  Search them all\nd  Delete (asks first)\nF1  Menu\nF4 / Backspace  Back"
        }
        ScreenId::Journal => {
            "JOURNAL\n\nOne entry per day.\nF1  Menu: days, search, undo, find...\n    F1 [ and F1 ] change the day\nF2  Read it\nF3  Save\nF4  Back (saves)\n\nA cleared entry is deleted."
        }
        ScreenId::Typewriter => {
            "TYPEWRITER\n\nType freely: no backspace,\nno cursor movement.\nThe draft is kept if you leave.\n\nF1  Menu\nF4  Finish (summary)"
        }
        ScreenId::Preview => {
            "PREVIEW\n\nUp/Down  Scroll\nLeft/Right  A page back or on\nF1  Menu\nF2, F4 or Backspace  Write here\nF3  Save"
        }
        _ => {
            "WRITER\n\nDocuments: markdown editor\nJournal: one entry per day\nTypewriter: forward-only\n\nThe bars at the bottom are the words you wrote on each day.\n\nF1  Menu\nF2  Preview (editor, journal)\nF3  Save\nF4  Back\nBackspace  Back on lists"
        }
    }
}
