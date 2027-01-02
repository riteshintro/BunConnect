//! The tray icon, on a thread of its own: click opens the window; its menu has Open and Quit, and
//! Stop while another device is a second screen of this PC.
//! A hidden window gets its clicks, and Explorer's "TaskbarCreated" (Explorer restarted: add the
//! icon again).

use crate::Msg;
use futures::channel::mpsc::UnboundedSender;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::*;

const CALLBACK: u32 = WM_APP + 1;
const OPEN: usize = 1;
const QUIT: usize = 2;
const STOP_SCREEN: usize = 3;

static SECOND_SCREEN: AtomicBool = AtomicBool::new(false);
static TX: OnceLock<UnboundedSender<Msg>> = OnceLock::new();
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub fn create(tx: UnboundedSender<Msg>) {
    if TX.set(tx).is_err() {
        return;
    }
    std::thread::spawn(|| unsafe {
        let Ok(module) = GetModuleHandleW(PCWSTR::null()) else { return };
        let inst = HINSTANCE(module.0);
        let class = w!("BunConnectTray");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: class, ..Default::default() });
        let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Bun Connect"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(inst), None) else { return };
        WINDOW.store(hwnd.0 as isize, Relaxed);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        add(hwnd, inst);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

/// Whether a second screen is on.
pub fn second_screen(on: bool) {
    SECOND_SCREEN.store(on, Relaxed);
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() }
}

unsafe fn add(hwnd: HWND, inst: HINSTANCE) {
    let mut d = data(hwnd);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = CALLBACK;
    // The exe's icon (resource 1), at the tray's size.
    let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
    if let Ok(h) = LoadImageW(Some(inst), PCWSTR(1 as _), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) {
        d.hIcon = HICON(h.0);
    }
    for (i, c) in "Bun Connect".encode_utf16().enumerate() {
        d.szTip[i] = c;
    }
    let _ = Shell_NotifyIconW(NIM_ADD, &d);
}

/// At quit: take the icon away now (else it lingers until hovered).
pub fn remove() {
    let hwnd = WINDOW.load(Relaxed);
    if hwnd != 0 {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data(HWND(hwnd as *mut _)));
        }
    }
}

fn send(m: Msg) {
    if let Some(tx) = TX.get() {
        let _ = tx.unbounded_send(m);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == CALLBACK {
        match lp.0 as u32 {
            WM_LBUTTONUP => send(Msg::ShowMain),
            WM_RBUTTONUP => menu(hwnd),
            _ => {}
        }
        return LRESULT(0);
    }
    if msg == TASKBAR_CREATED.load(Relaxed) && msg != 0 {
        if let Ok(m) = GetModuleHandleW(PCWSTR::null()) {
            add(hwnd, HINSTANCE(m.0));
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

unsafe fn menu(hwnd: HWND) {
    let Ok(m) = CreatePopupMenu() else { return };
    let _ = AppendMenuW(m, MF_STRING, OPEN, w!("Open Bun Connect"));
    if SECOND_SCREEN.load(Relaxed) {
        let _ = AppendMenuW(m, MF_STRING, STOP_SCREEN, w!("Stop the second screen"));
    }
    let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(m, MF_STRING, QUIT, w!("Quit"));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    // So the menu closes when clicked away from.
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, None, hwnd, None).0 as usize;
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(m);
    match cmd {
        OPEN => send(Msg::ShowMain),
        QUIT => send(Msg::Quit),
        STOP_SCREEN => {
            let _ = crate::shell::call("second_screen_stop", serde_json::json!({}));
        }
        _ => {}
    }
}
