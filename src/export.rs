//! Export workers. Nothing here blocks the main loop: the TCP export waits for
//! its client on its own thread and reports back with an `ExportDone` message.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use writer_core::export::{code_matches, MAX_ATTEMPTS, PORT, TIMEOUT_SECS};

const RUNNING: usize = 0;
const CANCELLED: usize = 2;
const TIMED_OUT: usize = 3;
const DONE: usize = 9;

/// A running TCP export.
pub struct TcpExport {
    stop: Arc<AtomicUsize>,
}

impl TcpExport {
    /// Listen on port 7879. The first line a client sends must be `code`;
    /// then it receives `content` and the connection closes.
    pub fn start(content: String, code: String, main_cid: xous::CID, opcode: usize) -> TcpExport {
        let stop = Arc::new(AtomicUsize::new(RUNNING));
        let flag = stop.clone();
        std::thread::spawn(move || {
            let result = serve(&content, &code, &flag);
            flag.store(DONE, Ordering::SeqCst); // the timeout thread then does nothing
            let (ok, value) = match result {
                Ok(n) => (1, n),
                Err(code) => (0, code),
            };
            xous::send_message(main_cid, xous::Message::new_scalar(opcode, ok, value, 0, 0)).ok();
        });
        // Timeout: wake the blocking accept by connecting to ourselves.
        let flag = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(TIMEOUT_SECS));
            if flag.compare_exchange(RUNNING, TIMED_OUT, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                wake();
            }
        });
        TcpExport { stop }
    }

    pub fn cancel(&self) {
        if self.stop.compare_exchange(RUNNING, CANCELLED, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            wake();
        }
    }
}

fn wake() { TcpStream::connect(("127.0.0.1", PORT)).ok(); }

/// Returns bytes sent, or a failure code for `writer_core::export::failure_text`.
fn serve(content: &str, code: &str, stop: &AtomicUsize) -> Result<usize, usize> {
    let listener = TcpListener::bind(("0.0.0.0", PORT)).map_err(|e| {
        log::warn!("export: bind failed: {:?}", e);
        1usize
    })?;
    let mut attempts = 0;
    loop {
        let accepted = listener.accept();
        match stop.load(Ordering::SeqCst) {
            RUNNING => {}
            reason => return Err(reason),
        }
        let Ok((mut stream, peer)) = accepted else { return Err(4) };
        stream.set_read_timeout(Some(Duration::from_secs(15))).ok();
        let mut buf = [0u8; 32];
        let n = stream.read(&mut buf).unwrap_or(0);
        if code_matches(&buf[..n], code) {
            log::info!("export: sending to {:?}", peer);
            return stream.write_all(content.as_bytes()).map(|_| content.len()).map_err(|_| 4);
        }
        stream.write_all(b"wrong code\n").ok();
        attempts += 1;
        if attempts >= MAX_ATTEMPTS {
            stop.store(CANCELLED, Ordering::SeqCst);
            return Err(5);
        }
    }
}

/// Type `text` as a USB keyboard. Blocks while typing.
pub fn usb_type(text: &str) -> Result<usize, String> {
    let usb = usb_device_xous::UsbHid::new();
    usb.set_autotype_delay_ms(30);
    usb.send_str(text).map_err(|e| format!("USB not ready ({e:?})"))
}
