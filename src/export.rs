//! Export workers. Nothing here blocks the main loop: the TCP export waits for
//! its client on its own thread and reports back with an `ExportDone` message.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use writer_core::export::{code_matches, MAX_ATTEMPTS, PORT, TIMEOUT_SECS};

const CANCELLED: usize = 2;
const TIMED_OUT: usize = 3;

/// How often the worker looks for a client, a cancel and the time.
const POLL: Duration = Duration::from_millis(200);

/// A running TCP export.
pub struct TcpExport {
    stop: Arc<AtomicBool>,
}

impl TcpExport {
    /// Listen on port 7879. The first line a client sends must be `code`;
    /// then it receives `content` and the connection closes.
    pub fn start(content: String, code: String, main_cid: xous::CID, opcode: usize) -> TcpExport {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            let (ok, value) = match serve(&content, &code, &flag) {
                Ok(n) => (1, n),
                Err(code) => (0, code),
            };
            // After a cancel the app has moved on.
            if value != CANCELLED || ok == 1 {
                xous::send_message(main_cid, xous::Message::new_scalar(opcode, ok, value, 0, 0)).ok();
            }
        });
        TcpExport { stop }
    }

    /// The worker sees it within a moment and stops listening. It needs no
    /// network for that.
    pub fn cancel(&self) { self.stop.store(true, Ordering::SeqCst); }
}

/// Returns bytes sent, or a failure code for `writer_core::export::failure_text`.
fn serve(content: &str, code: &str, stop: &AtomicBool) -> Result<usize, usize> {
    let bind = || TcpListener::bind(("0.0.0.0", PORT));
    // The export before this one may need a moment to let go of the port.
    let listener = bind()
        .or_else(|_| {
            std::thread::sleep(3 * POLL);
            bind()
        })
        .map_err(|e| {
            log::warn!("export: bind failed: {:?}", e);
            1usize
        })?;
    listener.set_nonblocking(true).map_err(|_| 1usize)?;
    let mut attempts = 0;
    for _ in 0..TIMEOUT_SECS * 1000 / POLL.as_millis() as u64 {
        if stop.load(Ordering::SeqCst) {
            return Err(CANCELLED);
        }
        let (mut stream, peer) = match listener.accept() {
            Ok(client) => client,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(POLL);
                continue;
            }
            Err(_) => return Err(4),
        };
        stream.set_read_timeout(Some(Duration::from_secs(15))).ok();
        let mut buf = [0u8; 32];
        let n = stream.read(&mut buf).unwrap_or(0);
        if stop.load(Ordering::SeqCst) {
            return Err(CANCELLED);
        }
        if code_matches(&buf[..n], code) {
            log::info!("export: sending to {:?}", peer);
            return stream.write_all(content.as_bytes()).map(|_| content.len()).map_err(|_| 4);
        }
        stream.write_all(b"wrong code\n").ok();
        attempts += 1;
        if attempts >= MAX_ATTEMPTS {
            return Err(5);
        }
    }
    Err(TIMED_OUT)
}

/// Type `text` as a USB keyboard. Blocks while typing.
pub fn usb_type(text: &str) -> Result<usize, String> {
    let usb = usb_device_xous::UsbHid::new();
    usb.set_autotype_delay_ms(30);
    usb.send_str(text).map_err(|e| format!("USB not ready ({e:?})"))
}
