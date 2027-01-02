//! A phone, tablet or laptop as this PC's second screen: when the driver's extra screen is on the
//! desktop, and for whom. The video itself is screen.rs, fingers are touch.rs.

use crate::{display, screen, store, touch};
use serde_json::{json, Value};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

type R<T> = Result<T, String>;

/// A device that lost its connection gets this long to come back before its windows move away.
const GRACE: Duration = Duration::from_secs(15);

/// There while the extra screen is on because of us: a start that finds it was preceded by a crash.
static MARK: OnceLock<PathBuf> = OnceLock::new();
/// The device the screen is on for. Held while the screen goes on or off, so only one of both happens.
static SHOWN: Mutex<Option<String>> = Mutex::new(None);
/// Stopped on this PC: this device has to start it again itself.
static STOPPED: Mutex<Option<String>> = Mutex::new(None);

/// The screen was on before, for another program with the same driver: shown as it is, and left on.
static THEIRS: AtomicBool = AtomicBool::new(false);

/// Kept while the screen is on for a device of this copy of Bun Connect, so that another copy on
/// this PC doesn't take it for unused. Windows lets go of it after a crash.
static HOLD: Mutex<Option<File>> = Mutex::new(None);

/// None: another copy has it.
fn hold() -> Option<File> {
    let f = File::create(std::env::temp_dir().join("bunc-second-screen.lock")).ok()?;
    f.try_lock().ok()?;
    Some(f)
}

/// The driver came with our own setup (driver/installer.nsi): nobody else uses its screen.
fn ours() -> bool {
    std::env::var_os("ProgramW6432").is_some_and(|p| Path::new(&p).join("Bun Connect Second Screen").join("device.txt").exists())
}

fn is_on() -> bool {
    display::extra().is_some_and(|e| e.at.is_some())
}

pub fn init(data: &Path) {
    let mark = MARK.get_or_init(|| data.join("second-screen-on")).clone();
    if store::packaged() {
        return;
    }
    std::thread::spawn(move || {
        // After a crash.
        let shown = SHOWN.lock().unwrap();
        if shown.is_none() && mark.exists() && display::detach().is_ok() {
            let _ = std::fs::remove_file(&mark);
        }
        drop(shown);
        // Win+P, Extend (for a projector, say) also turns on a screen that nobody sees: off again.
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let shown = SHOWN.lock().unwrap();
            if shown.is_none() && ours() && is_on() {
                if let Some(_hold) = hold() {
                    let _ = display::detach();
                }
            }
        }
    });
}

/// Why this PC can't add a screen, if it can't.
pub fn missing() -> Option<&'static str> {
    if store::packaged() {
        // Store policy 10.2.4: no dependency on a driver that isn't Microsoft's.
        Some("The Microsoft Store version of Bun Connect can't add a screen to the PC.")
    } else if display::extra().is_none() {
        Some("The second screen isn't set up on the PC yet. On the PC, open Bun Connect, pick this device and click Second screen.")
    } else {
        None
    }
}

/// Put the screen on for `peer`, in the size that suits it. `start`: its user opened it just now.
pub fn show(peer: &str, v: &Value) -> R<()> {
    let mut stopped = STOPPED.lock().unwrap();
    if v["start"].as_bool() == Some(true) {
        stopped.take_if(|p| p == peer);
    }
    if stopped.as_deref() == Some(peer) {
        return Err("Stopped on the PC.".into());
    }
    drop(stopped);
    if let Some(why) = missing() {
        // Tell the PC's user too, but not again with each try of the device.
        static TOLD: Mutex<Option<Instant>> = Mutex::new(None);
        let mut told = TOLD.lock().unwrap();
        if !store::packaged() && told.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            *told = Some(Instant::now());
            crate::emit_ui(json!({"type": "second_screen_setup", "peer": peer}));
        }
        return Err(why.into());
    }
    let mut shown = SHOWN.lock().unwrap();
    if shown.is_none() {
        *HOLD.lock().unwrap() = hold();
        THEIRS.store(!ours() && is_on() && MARK.get().is_none_or(|m| !m.exists()), Relaxed);
    }
    if !THEIRS.load(Relaxed) {
        if let Some(m) = MARK.get() {
            let _ = std::fs::write(m, "");
        }
        let side = |k: &str| v[k].as_u64().unwrap_or(0).min(16_384) as u32;
        if let Err(e) = display::fit(side("sw"), side("sh"), v["sharp"].as_bool() == Some(true)) {
            if shown.is_none() {
                *HOLD.lock().unwrap() = None;
            }
            return Err(e);
        }
    }
    if shown.as_deref() != Some(peer) {
        *shown = Some(peer.to_string());
        crate::emit_ui(json!({"type": "second_screen", "peer": peer}));
    }
    Ok(())
}

pub fn shown_for() -> Option<String> {
    SHOWN.lock().unwrap().clone()
}

/// Take the screen off; Windows moves its windows to the others.
fn hide(shown: &mut Option<String>) {
    touch::lift();
    if !THEIRS.load(Relaxed) {
        if let Err(e) = display::detach() {
            eprintln!("second screen: {e}"); // the marker stays: the next start tries again
        } else if let Some(m) = MARK.get() {
            let _ = std::fs::remove_file(m);
        }
    }
    *HOLD.lock().unwrap() = None;
    if shown.take().is_some() {
        crate::emit_ui(json!({"type": "second_screen", "peer": null}));
    }
}

/// `peer` left the page.
pub fn left(peer: &str) {
    let mut shown = SHOWN.lock().unwrap();
    if shown.as_deref() == Some(peer) {
        screen::stop_extra();
        hide(&mut shown);
    }
}

/// Stop, on this PC (or the app quits).
pub fn stop() {
    let mut shown = SHOWN.lock().unwrap();
    if let Some(p) = shown.clone() {
        let _ = crate::notify(&p, json!({"op": "display_closed"}));
        *STOPPED.lock().unwrap() = Some(p);
        screen::stop_extra();
        hide(&mut shown);
    }
}

/// The video ended by itself: nobody answers any more.
pub fn lost() {
    touch::lift();
    std::thread::spawn(|| {
        let step = Duration::from_millis(500);
        for _ in 0..GRACE.as_millis() / step.as_millis() {
            std::thread::sleep(step);
            if screen::extra_live() {
                return;
            }
        }
        let mut shown = SHOWN.lock().unwrap();
        if !screen::extra_live() && shown.is_some() {
            hide(&mut shown);
        }
    });
}
