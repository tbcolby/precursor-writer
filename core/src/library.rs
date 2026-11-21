//! Documents, journal entries, settings and the typewriter draft on top of a
//! simple key-value store (the PDDB in the app, a `HashMap` in tests).
//!
//! Records are versioned JSON. Each `put` must replace the whole value (the
//! app's `Kv` is `precursor_appkit::store::Store`, which deletes and rewrites),
//! so a shorter record never keeps the old tail. Version 0.2 binary records
//! still load.

use serde::{Deserialize, Serialize};

pub const DOCS: &str = "writer.docs";
pub const JOURNAL: &str = "writer.journal";
pub const SETTINGS: &str = "writer.settings";
const INDEX: &str = "_index";
const CONFIG: &str = "config";
const DRAFT: &str = "typewriter_draft";
pub const RECORD_VERSION: u32 = 1;

/// Longest document name, in characters (PDDB keys are limited to 94 bytes).
pub const MAX_NAME_CHARS: usize = 40;
const MAX_NAME_BYTES: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KvError(pub String);

/// Whole-value key-value storage.
pub trait Kv {
    fn get(&mut self, dict: &str, key: &str) -> core::result::Result<Option<Vec<u8>>, KvError>;
    /// Replace the value completely.
    fn put(&mut self, dict: &str, key: &str, value: &[u8]) -> core::result::Result<(), KvError>;
    /// Missing keys are not an error.
    fn delete(&mut self, dict: &str, key: &str) -> core::result::Result<(), KvError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibError {
    Storage(String),
    /// A record exists but can't be decoded; don't overwrite it.
    Unreadable(&'static str),
    /// Written by a newer version of the app.
    Newer,
    NameTaken,
    BadName(&'static str),
}

impl From<KvError> for LibError {
    fn from(e: KvError) -> Self { LibError::Storage(e.0) }
}

impl LibError {
    pub fn message(&self) -> String {
        match self {
            LibError::Storage(e) => format!("Storage error: {e}"),
            LibError::Unreadable(what) => format!("Can't read {what}"),
            LibError::Newer => "Saved by a newer Writer".into(),
            LibError::NameTaken => "A document with that name exists".into(),
            LibError::BadName(why) => (*why).into(),
        }
    }
}

pub type Result<T> = core::result::Result<T, LibError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub version: u32,
    /// 0 = documents, 1 = journal, 2 = typewriter (initial selection on Home).
    pub default_mode: u8,
    pub autosave: bool,
    pub show_line_numbers: bool,
}

impl Default for Config {
    fn default() -> Self { Self { version: RECORD_VERSION, default_mode: 0, autosave: true, show_line_numbers: false } }
}

#[derive(Serialize, Deserialize)]
struct DocRecord {
    version: u32,
    title: String,
    content: String,
}

#[derive(Serialize, Deserialize)]
struct TextRecord {
    version: u32,
    text: String,
}

#[derive(Serialize, Deserialize)]
struct ListRecord {
    version: u32,
    items: Vec<String>,
}

fn json<T: Serialize>(v: &T) -> Vec<u8> { serde_json::to_vec(v).expect("plain structs always serialize") }

fn check_version(v: u32) -> Result<()> {
    if v > RECORD_VERSION {
        Err(LibError::Newer)
    } else {
        Ok(())
    }
}

/// Is this a JSON object (current format) rather than a 0.2 binary record?
fn is_json(bytes: &[u8]) -> bool { bytes.first() == Some(&b'{') }

// ---- names ----

/// Trim and validate a document name.
pub fn validate_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(LibError::BadName("Name can't be empty"));
    }
    if n.chars().count() > MAX_NAME_CHARS || n.len() > MAX_NAME_BYTES {
        return Err(LibError::BadName("Name is too long"));
    }
    if n.chars().any(|c| c.is_control()) {
        return Err(LibError::BadName("Name has control characters"));
    }
    Ok(n.to_string())
}

fn doc_key(name: &str) -> String { format!("doc_{name}") }

/// `prefix`, or `prefix 2`, `prefix 3`… whichever isn't taken.
pub fn next_name(existing: &[String], prefix: &str) -> String {
    (1..)
        .map(|n| if n == 1 { prefix.to_string() } else { format!("{prefix} {n}") })
        .find(|c| !existing.iter().any(|e| e == c))
        .expect("unbounded")
}

// ---- legacy (0.2) decoders ----

fn legacy_index(bytes: &[u8]) -> Option<Vec<String>> {
    let count = u32::from_le_bytes(bytes.get(0..4)?.try_into().ok()?) as usize;
    let mut names = Vec::new();
    let mut off = 4;
    for _ in 0..count {
        let len = u16::from_le_bytes(bytes.get(off..off + 2)?.try_into().ok()?) as usize;
        off += 2;
        names.push(String::from_utf8_lossy(bytes.get(off..off + len)?).into_owned());
        off += len;
    }
    Some(names)
}

fn legacy_doc(bytes: &[u8]) -> Option<String> {
    let title_len = u16::from_le_bytes(bytes.get(0..2)?.try_into().ok()?) as usize;
    let content = bytes.get(2 + title_len..)?;
    Some(String::from_utf8_lossy(content).into_owned())
}

// ---- lists ----

fn load_list(kv: &mut impl Kv, dict: &str, legacy_newlines: bool) -> Result<Vec<String>> {
    let Some(bytes) = kv.get(dict, INDEX)? else { return Ok(Vec::new()) };
    if is_json(&bytes) {
        let r: ListRecord = serde_json::from_slice(&bytes).map_err(|_| LibError::Unreadable("the index"))?;
        check_version(r.version)?;
        return Ok(r.items);
    }
    if legacy_newlines {
        let text = String::from_utf8_lossy(&bytes);
        return Ok(text.lines().filter(|l| crate::dates::date_to_epoch_ms(l).is_some()).map(String::from).collect());
    }
    legacy_index(&bytes).ok_or(LibError::Unreadable("the document list"))
}

fn save_list(kv: &mut impl Kv, dict: &str, items: &[String]) -> Result<()> {
    Ok(kv.put(dict, INDEX, &json(&ListRecord { version: RECORD_VERSION, items: items.to_vec() }))?)
}

// ---- documents ----

pub fn list_docs(kv: &mut impl Kv) -> Result<Vec<String>> { load_list(kv, DOCS, false) }

/// `Ok(None)` if the document doesn't exist.
pub fn load_doc(kv: &mut impl Kv, name: &str) -> Result<Option<String>> {
    let Some(bytes) = kv.get(DOCS, &doc_key(name))? else { return Ok(None) };
    if is_json(&bytes) {
        if let Ok(r) = serde_json::from_slice::<DocRecord>(&bytes) {
            check_version(r.version)?;
            return Ok(Some(r.content));
        }
    }
    legacy_doc(&bytes).map(Some).ok_or(LibError::Unreadable("the document"))
}

pub fn save_doc(kv: &mut impl Kv, name: &str, content: &str) -> Result<()> {
    let name = validate_name(name)?;
    let rec = DocRecord { version: RECORD_VERSION, title: name.clone(), content: content.to_string() };
    kv.put(DOCS, &doc_key(&name), &json(&rec))?;
    let mut names = list_docs(kv)?;
    if !names.contains(&name) {
        names.push(name);
        save_list(kv, DOCS, &names)?;
    }
    Ok(())
}

pub fn delete_doc(kv: &mut impl Kv, name: &str) -> Result<()> {
    kv.delete(DOCS, &doc_key(name))?;
    let mut names = list_docs(kv)?;
    names.retain(|n| n != name);
    save_list(kv, DOCS, &names)
}

/// Save `content` under `new` and remove `old`. Refuses an existing name.
pub fn rename_doc(kv: &mut impl Kv, old: &str, new: &str, content: &str) -> Result<String> {
    let new = validate_name(new)?;
    if new == old {
        return Ok(new);
    }
    if list_docs(kv)?.contains(&new) {
        return Err(LibError::NameTaken);
    }
    save_doc(kv, &new, content)?;
    delete_doc(kv, old)?;
    Ok(new)
}

// ---- journal ----

pub fn journal_dates(kv: &mut impl Kv) -> Result<Vec<String>> { load_list(kv, JOURNAL, true) }

pub fn load_entry(kv: &mut impl Kv, date: &str) -> Result<Option<String>> {
    let Some(bytes) = kv.get(JOURNAL, date)? else { return Ok(None) };
    if is_json(&bytes) {
        if let Ok(r) = serde_json::from_slice::<TextRecord>(&bytes) {
            check_version(r.version)?;
            return Ok(Some(r.text));
        }
    }
    // 0.2 stored raw UTF-8; a stale tail may start mid-character, so decode lossily.
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// Save an entry; a blank entry deletes the key and its index line.
pub fn save_entry(kv: &mut impl Kv, date: &str, text: &str) -> Result<()> {
    let mut dates = journal_dates(kv)?;
    if text.trim().is_empty() {
        kv.delete(JOURNAL, date)?;
        if dates.iter().any(|d| d == date) {
            dates.retain(|d| d != date);
            save_list(kv, JOURNAL, &dates)?;
        }
        return Ok(());
    }
    kv.put(JOURNAL, date, &json(&TextRecord { version: RECORD_VERSION, text: text.to_string() }))?;
    if !dates.iter().any(|d| d == date) {
        dates.push(date.to_string());
        dates.sort();
        save_list(kv, JOURNAL, &dates)?;
    }
    Ok(())
}

/// Case-insensitive search, newest entries first; every matching line, up to `limit`.
pub fn search_journal(kv: &mut impl Kv, query: &str, limit: usize) -> Result<Vec<(String, String)>> {
    let q = query.to_lowercase();
    let mut hits = Vec::new();
    if q.is_empty() {
        return Ok(hits);
    }
    let mut dates = journal_dates(kv)?;
    dates.reverse();
    for date in dates {
        let Ok(Some(text)) = load_entry(kv, &date) else { continue };
        for line in text.split('\n').filter(|l| l.to_lowercase().contains(&q)) {
            hits.push((date.clone(), line.to_string()));
            if hits.len() >= limit {
                return Ok(hits);
            }
        }
    }
    Ok(hits)
}

// ---- settings and draft ----

pub fn load_config(kv: &mut impl Kv) -> Result<Config> {
    let Some(bytes) = kv.get(SETTINGS, CONFIG)? else { return Ok(Config::default()) };
    if is_json(&bytes) {
        let c: Config = serde_json::from_slice(&bytes).map_err(|_| LibError::Unreadable("settings"))?;
        check_version(c.version)?;
        return Ok(c);
    }
    match bytes.as_slice() {
        [mode, autosave, lines, ..] => Ok(Config {
            version: RECORD_VERSION,
            default_mode: (*mode).min(2),
            autosave: *autosave != 0,
            show_line_numbers: *lines != 0,
        }),
        _ => Err(LibError::Unreadable("settings")),
    }
}

pub fn save_config(kv: &mut impl Kv, c: &Config) -> Result<()> { Ok(kv.put(SETTINGS, CONFIG, &json(c))?) }

pub fn load_draft(kv: &mut impl Kv) -> Result<Option<String>> {
    let Some(bytes) = kv.get(SETTINGS, DRAFT)? else { return Ok(None) };
    let r: TextRecord = serde_json::from_slice(&bytes).map_err(|_| LibError::Unreadable("the draft"))?;
    check_version(r.version)?;
    Ok(Some(r.text))
}

pub fn save_draft(kv: &mut impl Kv, text: &str) -> Result<()> {
    Ok(kv.put(SETTINGS, DRAFT, &json(&TextRecord { version: RECORD_VERSION, text: text.to_string() }))?)
}

pub fn delete_draft(kv: &mut impl Kv) -> Result<()> { Ok(kv.delete(SETTINGS, DRAFT)?) }

/// In-memory `Kv` for tests. `put` replaces values, like the app's store.
#[derive(Default, Debug)]
pub struct MemKv {
    pub map: std::collections::BTreeMap<(String, String), Vec<u8>>,
    /// Make the next N operations fail.
    pub fail: usize,
}

impl MemKv {
    fn check(&mut self) -> core::result::Result<(), KvError> {
        if self.fail > 0 {
            self.fail -= 1;
            return Err(KvError("injected".into()));
        }
        Ok(())
    }
}

impl Kv for MemKv {
    fn get(&mut self, dict: &str, key: &str) -> core::result::Result<Option<Vec<u8>>, KvError> {
        self.check()?;
        Ok(self.map.get(&(dict.to_string(), key.to_string())).cloned())
    }

    fn put(&mut self, dict: &str, key: &str, value: &[u8]) -> core::result::Result<(), KvError> {
        self.check()?;
        self.map.insert((dict.to_string(), key.to_string()), value.to_vec());
        Ok(())
    }

    fn delete(&mut self, dict: &str, key: &str) -> core::result::Result<(), KvError> {
        self.check()?;
        self.map.remove(&(dict.to_string(), key.to_string()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortened_document_has_no_stale_tail() {
        // Audit: save "long content here", shorten to "short", reopen ->
        // "shortcontent here". Saves now replace the whole record.
        let mut kv = MemKv::default();
        save_doc(&mut kv, "Notes", "long content here").unwrap();
        save_doc(&mut kv, "Notes", "short").unwrap();
        assert_eq!(load_doc(&mut kv, "Notes").unwrap().as_deref(), Some("short"));
        assert_eq!(list_docs(&mut kv).unwrap(), ["Notes"]);
    }

    #[test]
    fn cleared_journal_entry_is_deleted() {
        // Audit: an entry could never be cleared; the old text came back.
        let mut kv = MemKv::default();
        save_entry(&mut kv, "2026-11-20", "dear diary").unwrap();
        assert_eq!(journal_dates(&mut kv).unwrap(), ["2026-11-20"]);
        save_entry(&mut kv, "2026-11-20", "  \n").unwrap();
        assert_eq!(load_entry(&mut kv, "2026-11-20").unwrap(), None);
        assert!(journal_dates(&mut kv).unwrap().is_empty());
    }

    #[test]
    fn legacy_entry_with_broken_utf8_tail_still_loads() {
        // Audit: read_to_string failed on a tail starting mid-character and
        // the entry looked absent, so the next save overwrote it.
        let mut kv = MemKv::default();
        let mut bytes = "short".as_bytes().to_vec();
        bytes.extend_from_slice(&"日記".as_bytes()[1..]);
        kv.put(JOURNAL, "2026-01-01", &bytes).unwrap();
        let text = load_entry(&mut kv, "2026-01-01").unwrap().unwrap();
        assert!(text.starts_with("short"));
    }

    #[test]
    fn legacy_formats_load() {
        let mut kv = MemKv::default();
        // 0.2 index: [u32 count][u16 len][name]...
        let mut idx = 2u32.to_le_bytes().to_vec();
        for n in ["a", "my notes"] {
            idx.extend_from_slice(&(n.len() as u16).to_le_bytes());
            idx.extend_from_slice(n.as_bytes());
        }
        kv.put(DOCS, INDEX, &idx).unwrap();
        assert_eq!(list_docs(&mut kv).unwrap(), ["a", "my notes"]);
        // 0.2 doc: [u16 title_len][title][content]
        let mut doc = 1u16.to_le_bytes().to_vec();
        doc.extend_from_slice(b"aHello\nWorld");
        kv.put(DOCS, "doc_a", &doc).unwrap();
        assert_eq!(load_doc(&mut kv, "a").unwrap().as_deref(), Some("Hello\nWorld"));
        // 0.2 config: 3 bytes
        kv.put(SETTINGS, CONFIG, &[1, 0, 1]).unwrap();
        let c = load_config(&mut kv).unwrap();
        assert_eq!((c.default_mode, c.autosave, c.show_line_numbers), (1, false, true));
        // 0.2 journal index: newline-separated dates
        kv.put(JOURNAL, INDEX, b"2026-01-01\n2026-01-02").unwrap();
        assert_eq!(journal_dates(&mut kv).unwrap().len(), 2);
        // A new save rewrites the index as JSON and keeps old names
        save_doc(&mut kv, "b", "x").unwrap();
        assert_eq!(list_docs(&mut kv).unwrap(), ["a", "my notes", "b"]);
    }

    #[test]
    fn unreadable_index_is_reported_not_replaced() {
        let mut kv = MemKv::default();
        kv.put(DOCS, INDEX, &[9, 0, 0, 0, 5]).unwrap();
        assert_eq!(list_docs(&mut kv), Err(LibError::Unreadable("the document list")));
        assert!(save_doc(&mut kv, "x", "y").is_err(), "must not overwrite the index");
        assert_eq!(kv.map[&(DOCS.to_string(), INDEX.to_string())], vec![9, 0, 0, 0, 5]);
    }

    #[test]
    fn newer_records_refused() {
        let mut kv = MemKv::default();
        kv.put(DOCS, "doc_x", br#"{"version":9,"title":"x","content":"y"}"#).unwrap();
        assert_eq!(load_doc(&mut kv, "x"), Err(LibError::Newer));
        kv.put(SETTINGS, CONFIG, br#"{"version":9,"default_mode":0,"autosave":true,"show_line_numbers":false}"#).unwrap();
        assert_eq!(load_config(&mut kv), Err(LibError::Newer));
    }

    #[test]
    fn rename_refuses_existing_name() {
        // Audit: renaming onto an existing document overwrote it.
        let mut kv = MemKv::default();
        save_doc(&mut kv, "Notes", "mine").unwrap();
        save_doc(&mut kv, "Other", "theirs").unwrap();
        assert_eq!(rename_doc(&mut kv, "Notes", "Other", "mine"), Err(LibError::NameTaken));
        assert_eq!(load_doc(&mut kv, "Other").unwrap().as_deref(), Some("theirs"));
        assert_eq!(rename_doc(&mut kv, "Notes", " Fresh ", "mine").unwrap(), "Fresh");
        assert_eq!(list_docs(&mut kv).unwrap(), ["Other", "Fresh"]);
        assert_eq!(load_doc(&mut kv, "Notes").unwrap(), None);
    }

    #[test]
    fn names_validated() {
        assert!(validate_name("").is_err());
        assert!(validate_name("   ").is_err());
        assert!(validate_name(&"x".repeat(41)).is_err());
        assert!(validate_name(&"福".repeat(30)).is_err(), "byte limit");
        assert!(validate_name("a\tb").is_err());
        assert_eq!(validate_name(" ok ").unwrap(), "ok");
        assert_eq!(next_name(&["Untitled".into(), "Untitled 2".into()], "Untitled"), "Untitled 3");
    }

    #[test]
    fn search_returns_every_matching_line_newest_first() {
        let mut kv = MemKv::default();
        save_entry(&mut kv, "2026-01-01", "Apple pie\nnothing\napple tart").unwrap();
        save_entry(&mut kv, "2026-01-02", "APPLES").unwrap();
        let hits = search_journal(&mut kv, "apple", 10).unwrap();
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].0, "2026-01-02");
        assert_eq!(search_journal(&mut kv, "apple", 2).unwrap().len(), 2);
        assert!(search_journal(&mut kv, "", 10).unwrap().is_empty());
    }

    #[test]
    fn delete_removes_payload_and_index() {
        let mut kv = MemKv::default();
        save_doc(&mut kv, "a", "1").unwrap();
        delete_doc(&mut kv, "a").unwrap();
        assert!(list_docs(&mut kv).unwrap().is_empty());
        assert_eq!(load_doc(&mut kv, "a").unwrap(), None);
    }

    #[test]
    fn config_and_draft_round_trip() {
        let mut kv = MemKv::default();
        assert_eq!(load_config(&mut kv).unwrap(), Config::default());
        let c = Config { default_mode: 2, autosave: false, show_line_numbers: true, ..Config::default() };
        save_config(&mut kv, &c).unwrap();
        assert_eq!(load_config(&mut kv).unwrap(), c);
        save_draft(&mut kv, "free").unwrap();
        assert_eq!(load_draft(&mut kv).unwrap().as_deref(), Some("free"));
        delete_draft(&mut kv).unwrap();
        assert_eq!(load_draft(&mut kv).unwrap(), None);
    }

    #[test]
    fn storage_errors_propagate() {
        let mut kv = MemKv { fail: 1, ..MemKv::default() };
        assert!(matches!(save_doc(&mut kv, "a", "b"), Err(LibError::Storage(_))));
    }
}
