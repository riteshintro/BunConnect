//! Windows bits: one copy per data folder, start with Windows, the Explorer menu, placing the
//! notch, a last-resort error box.

use crate::shell;
use crate::Msg;
use futures::channel::mpsc::UnboundedSender;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::{Duration, Instant};

const NO_WINDOW: u32 = 0x0800_0000;
const HELLO: &str = "BUNC1";

/// This copy owns the data folder: held for the life of the process.
pub struct Instance {
    _lock: File,
    listener: TcpListener,
}

/// The first copy on this data folder gets it; a later one hands its arguments to that one (which
/// shows itself or takes the files) and gets none.
pub fn claim_instance(dir: &Path, args: &[String]) -> Option<Instance> {
    let lock = File::options().create(true).truncate(false).write(true).open(dir.join("instance.lock")).ok()?;
    if lock.try_lock().is_ok() {
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        let port = listener.local_addr().ok()?.port();
        std::fs::write(dir.join("instance.port"), port.to_string()).ok()?;
        return Some(Instance { _lock: lock, listener });
    }
    // The other copy may still be starting: give it a few seconds to listen.
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if forward(dir, args).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    None
}

fn forward(dir: &Path, args: &[String]) -> Option<()> {
    let port: u16 = std::fs::read_to_string(dir.join("instance.port")).ok()?.trim().parse().ok()?;
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(1)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    writeln!(s, "{HELLO}\n{}", serde_json::to_string(args).ok()?).ok()?;
    let mut ok = String::new();
    BufReader::new(s).read_line(&mut ok).ok()?;
    (ok.trim() == "ok").then_some(())
}

/// Later copies' arguments arrive here.
pub fn serve_instance(inst: Instance, tx: UnboundedSender<Msg>) {
    std::thread::spawn(move || {
        let inst = inst; // all of it, lock included (a closure would take only the listener)
        for s in inst.listener.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
            let mut r = BufReader::new(&s);
            let (mut hello, mut args) = (String::new(), String::new());
            if r.read_line(&mut hello).is_err() || hello.trim() != HELLO || r.read_line(&mut args).is_err() {
                continue;
            }
            let Ok(args) = serde_json::from_str::<Vec<String>>(args.trim()) else { continue };
            let _ = (&s).write_all(b"ok\n");
            let _ = tx.unbounded_send(Msg::Args(args));
        }
    });
}

pub fn fatal(msg: &str) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    eprintln!("{msg}");
    unsafe { MessageBoxW(None, &HSTRING::from(msg), &HSTRING::from("Bun Connect"), MB_ICONERROR) };
}

/// Closing the window leaves the app in the tray, unless turned off.
pub fn keep_running(dir: &Path) -> bool {
    !dir.join("quit-on-close").exists()
}

pub fn set_keep_running(dir: &Path, on: bool) {
    let f = dir.join("quit-on-close");
    let _ = if on { std::fs::remove_file(f) } else { std::fs::write(f, "") };
}

/// The Microsoft Store copy.
pub fn packaged() -> bool {
    shell::store::packaged()
}

/// Windows started the Store copy at sign-in (the installer's copy gets `--hidden` instead).
pub fn at_signin() -> bool {
    packaged() && shell::store::started_at_signin()
}

pub fn explorer_menu_on() -> bool {
    shell::explorer_menu_on()
}

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "Bun Connect";

fn reg(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("reg").args(args).creation_flags(NO_WINDOW).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Start with Windows: read it (`None`) or set it. The Store copy asks Windows (StartupTask).
pub fn autostart(on: Option<bool>) -> Result<bool, String> {
    if packaged() {
        return shell::store::autostart(on);
    }
    match on {
        Some(true) => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
            let cmd = format!("\"{exe}\" --hidden");
            reg(&["add", RUN, "/v", NAME, "/d", &cmd, "/f"]).ok_or("Couldn't turn on start with Windows")?;
            // Clear a "disabled" left by Task Manager.
            reg(&["add", APPROVED, "/v", NAME, "/t", "REG_BINARY", "/d", "020000000000000000000000", "/f"]);
        }
        Some(false) => {
            reg(&["delete", RUN, "/v", NAME, "/f"]);
        }
        None => {}
    }
    let set = reg(&["query", RUN, "/v", NAME]).is_some();
    // Task Manager's "Disabled" is an odd first byte in StartupApproved.
    let disabled = reg(&["query", APPROVED, "/v", NAME]).is_some_and(|o| o.lines().any(|l| l.contains("REG_BINARY") && l.trim_end().split_whitespace().last().is_some_and(|v| v.starts_with("03"))));
    Ok(set && !disabled)
}

/// At start (installed copy only): turn on start with Windows and the Explorer menu the first time,
/// and write them again later if on (so they follow the app if it moves).
pub fn integrate(dir: &Path, test: bool) {
    if test || cfg!(debug_assertions) || packaged() {
        return;
    }
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        let chosen = dir.join("autostart-chosen");
        if !chosen.exists() || autostart(None) == Ok(true) {
            let _ = autostart(Some(true));
        }
        let _ = std::fs::write(chosen, "");
        let chosen = dir.join("explorer-menu-chosen");
        if !chosen.exists() || shell::explorer_menu_on() {
            let _ = shell::explorer_menu_set(true);
        }
        let _ = std::fs::write(chosen, "");
    });
}

/// The main window closed: return freed heap to Windows and let go of pages nothing uses now
/// (they come back from the page file if touched).
pub fn trim() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
    use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        if let Ok(h) = GetProcessHeap() {
            HeapCompact(h, HEAP_FLAGS(0));
        }
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

pub fn hwnd_of(window: &gpui_kit::Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// The notch: `w`×`h` (logical pixels) at the top of the main screen, `pos` from left (0) to right (1).
pub fn place_top(hwnd: isize, w: f32, h: f32, pos: f32) {
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE};
    if hwnd == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(hwnd as *mut _);
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return;
        }
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.;
        let (w, h) = ((w * scale).ceil() as i32, (h * scale).ceil() as i32);
        let r = mi.rcMonitor;
        let x = r.left + ((r.right - r.left - w) as f32 * pos.clamp(0., 1.)) as i32;
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, r.top, w, h, SWP_NOACTIVATE);
    }
}
