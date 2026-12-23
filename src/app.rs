//! Glue: PDDB-backed `Kv`, clock, exports and drawing around `writer-core`.

use precursor_appkit::keys::Key;
use precursor_appkit::rng::Trng;
use precursor_appkit::screen::Screen;
use precursor_appkit::store::Store;
use writer_core::export::{failure_text, one_time_code};
use writer_core::library::{Kv, KvError, DOCS, JOURNAL, SETTINGS};
use writer_core::{Effect, Writer};

use crate::export::{usb_type, TcpExport};
use crate::AppOp;

/// The three Writer dictionaries, each through appkit's `Store`, whose
/// writes delete and recreate the key in its own basis (no stale tails).
pub struct PddbKv {
    docs: Store,
    journal: Store,
    settings: Store,
}

impl PddbKv {
    /// Blocks until the PDDB is mounted.
    pub fn open() -> Self { Self { docs: Store::open(DOCS), journal: Store::open(JOURNAL), settings: Store::open(SETTINGS) } }

    fn store(&self, dict: &str) -> &Store {
        match dict {
            JOURNAL => &self.journal,
            SETTINGS => &self.settings,
            _ => &self.docs,
        }
    }
}

fn kv_err(e: std::io::Error) -> KvError { KvError(format!("{:?}", e.kind())) }

impl Kv for PddbKv {
    fn get(&mut self, dict: &str, key: &str) -> Result<Option<Vec<u8>>, KvError> {
        self.store(dict).read_bytes(key).map_err(kv_err)
    }

    fn put(&mut self, dict: &str, key: &str, value: &[u8]) -> Result<(), KvError> {
        self.store(dict).write_bytes(key, value).map_err(kv_err)
    }

    fn delete(&mut self, dict: &str, key: &str) -> Result<(), KvError> { self.store(dict).delete(key).map_err(kv_err) }

    fn keys(&mut self, dict: &str) -> Result<Vec<String>, KvError> { self.store(dict).keys().map_err(kv_err) }
}

pub struct App {
    screen: Screen,
    writer: Writer<PddbKv>,
    trng: Option<Trng>,
    clock: llio::LocalTime,
    export: Option<TcpExport>,
    self_cid: xous::CID,
}

impl App {
    pub fn new(xns: &xous_names::XousNames, screen: Screen, kv: PddbKv, self_cid: xous::CID) -> Self {
        let trng = Trng::new(xns).ok();
        let mut app = Self { screen, writer: Writer::new(kv), trng, clock: llio::LocalTime::new(), export: None, self_cid };
        app.update_clock();
        app.draw();
        app
    }

    pub fn screen(&self) -> &Screen { &self.screen }

    fn update_clock(&mut self) {
        let today = self.clock.get_local_time_ms().map(writer_core::dates::epoch_ms_to_date);
        self.writer.set_today(today);
    }

    /// Returns true when the app should hand focus back.
    pub fn on_key(&mut self, key: Key) -> bool {
        self.update_clock();
        match self.writer.on_key(key) {
            Effect::None => false,
            Effect::Leave => {
                self.writer.on_background();
                true
            }
            Effect::StartTcpExport(text) => {
                self.start_tcp(text);
                false
            }
            Effect::CancelExport => {
                if let Some(e) = self.export.take() {
                    e.cancel();
                }
                false
            }
            Effect::UsbType(text) => {
                let r = usb_type(&text);
                self.writer.export_finished(r);
                false
            }
        }
    }

    fn start_tcp(&mut self, text: String) {
        if let Some(old) = self.export.take() {
            old.cancel();
        }
        let code = match self.trng.as_mut() {
            Some(t) => one_time_code(t).ok(),
            None => None,
        };
        let Some(code) = code else {
            // Fail closed: no code, no export.
            self.writer.export_finished(Err(failure_text(6).into()));
            return;
        };
        self.export = Some(TcpExport::start(text, code.clone(), self.self_cid, AppOp::ExportDone as usize));
        self.writer.export_started(code);
    }

    pub fn export_done(&mut self, ok: bool, value: usize) {
        self.export = None;
        let result = if ok { Ok(value) } else { Err(failure_text(value).to_string()) };
        self.writer.export_finished(result);
    }

    pub fn on_foreground(&mut self) {
        self.screen.refresh_size();
        self.update_clock();
        self.draw();
    }

    pub fn on_background(&mut self) { self.writer.on_background(); }

    pub fn reload(&mut self) { self.writer.reload(); }

    pub fn draw(&mut self) { crate::ui::draw(&self.screen, &mut self.writer); }
}
