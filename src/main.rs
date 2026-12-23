//! Writer for Precursor: markdown editor, daily journal and typewriter mode.
//!
//! Screens, keys and storage rules live in `writer-core` (host-tested). This
//! crate registers with GAM, routes messages, runs exports and draws.

mod app;
mod export;
mod ui;

use num_traits::{FromPrimitive, ToPrimitive};
use precursor_appkit::{app as kit, keys, pump, store};

/// xous-names server name. Any unique string; NOT the GAM app name.
const SERVER_NAME: &str = "_Writer_";

#[derive(Debug, num_derive::FromPrimitive, num_derive::ToPrimitive)]
pub(crate) enum AppOp {
    Redraw = 0,
    Rawkeys,
    FocusChange,
    BasisChanged,
    /// From the export worker: arg1 = 1 ok / 0 failed, arg2 = bytes or failure code.
    ExportDone,
    /// Blocking scalar from the pump; answered with `pump::ack`.
    Tick,
    Quit,
}

/// An app gets 512 KB, and a long text is held several times over while it is
/// saved. Ask for as much as the chat apps in xous-core do.
fn more_memory() {
    const WANTED: usize = 2 * 1024 * 1024;
    let limit = xous::Limits::HeapMaximum as usize;
    if let Ok(xous::Result::Scalar2(1, now)) = xous::rsyscall(xous::SysCall::AdjustProcessLimit(limit, 0, WANTED)) {
        if xous::rsyscall(xous::SysCall::AdjustProcessLimit(limit, now, WANTED)).is_err() {
            log::warn!("no extra memory; very long documents may not fit");
        }
    }
}

fn main() -> ! {
    log_server::init_wait().unwrap();
    log::set_max_level(log::LevelFilter::Info);
    log::info!("writer PID is {}", xous::process::id());

    let xns = xous_names::XousNames::new().unwrap();
    let sid = xns.register_name(SERVER_NAME, None).expect("can't register server");

    // GAM app name comes from apps/manifest.json key "writer".
    let reg = kit::register(
        &xns,
        sid,
        gam::APP_NAME_WRITER,
        gam::UxType::Framebuffer,
        kit::Opcodes {
            redraw: AppOp::Redraw.to_u32().unwrap(),
            rawkeys: Some(AppOp::Rawkeys.to_u32().unwrap()),
            focus_change: Some(AppOp::FocusChange.to_u32().unwrap()),
            got_input: None,
        },
    );

    more_memory();
    let kv = app::PddbKv::open();
    store::watch_bases(xous::connect(sid).unwrap(), AppOp::BasisChanged.to_usize().unwrap());
    let self_cid = xous::connect(sid).unwrap();
    let mut app = app::App::new(&xns, reg.screen.buffered(), kv, self_cid);
    app.attach_pump(pump::Pump::spawn(self_cid, AppOp::Tick.to_usize().unwrap(), app::TICK_MS));
    let mut foreground = true;

    loop {
        let msg = xous::receive_message(sid).unwrap();
        match FromPrimitive::from_usize(msg.body.id()) {
            Some(AppOp::Redraw) => {
                app.screen().invalidate();
                if foreground {
                    app.draw();
                }
            }
            Some(AppOp::Rawkeys) => xous::msg_scalar_unpack!(msg, k1, k2, k3, k4, {
                // Keys are not logged: they are the user's writing.
                for key in keys::decode_rawkeys([k1, k2, k3, k4]) {
                    if app.on_key(key) {
                        kit::leave(app.screen());
                    }
                }
                if foreground {
                    app.draw();
                }
            }),
            Some(AppOp::FocusChange) => xous::msg_scalar_unpack!(msg, code, _, _, _, {
                app.screen().invalidate();
                match kit::focus_state(code) {
                    gam::FocusState::Foreground => {
                        foreground = true;
                        app.on_foreground();
                    }
                    gam::FocusState::Background => {
                        foreground = false;
                        app.on_background();
                    }
                }
            }),
            Some(AppOp::BasisChanged) => {
                app.reload();
                if foreground {
                    app.draw();
                }
            }
            Some(AppOp::ExportDone) => xous::msg_scalar_unpack!(msg, ok, value, _, _, {
                app.export_done(ok != 0, value);
                if foreground {
                    app.draw();
                }
            }),
            Some(AppOp::Tick) => {
                if app.tick() && foreground {
                    app.draw();
                }
                pump::ack(&msg);
            }
            Some(AppOp::Quit) => break,
            None => log::warn!("unknown opcode {:?}", msg.body.id()),
        }
    }
    app.on_background();
    kit::shutdown(&xns, sid)
}
