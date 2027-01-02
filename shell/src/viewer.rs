//! This PC as another PC's second screen: a full-screen window that plays its video with Windows'
//! own H.264 decoder on the graphics card, and sends this PC's mouse and fingers back. Esc leaves.
//!
//! Two threads: one has the window, one asks for the video, decodes and shows it.

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;

type R<T> = Result<T, String>;
type Wr<T> = windows::core::Result<T>;

/// The PC whose second screen this is, and its name.
static PEER: Mutex<Option<(String, String)>> = Mutex::new(None);
/// Its video, not shown yet (a payload of core's `Frame::Video`, see screen.rs `deliver`).
static VIDEO: Mutex<VecDeque<Vec<u8>>> = Mutex::new(VecDeque::new());
static CAME: Condvar = Condvar::new();
/// The window, and the one inside it that the video is drawn on (hidden while there's none).
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static PICTURE: AtomicIsize = AtomicIsize::new(0);
/// Shown in the window while there's no video.
static TEXT: Mutex<String> = Mutex::new(String::new());
/// The video's width and height.
static SIZE: Mutex<(u32, u32)> = Mutex::new((0, 0));
static CLOSING: AtomicBool = AtomicBool::new(false);

const CLOSE: u32 = WM_APP + 1;

fn hwnd(a: &AtomicIsize) -> HWND {
    HWND(a.load(Relaxed) as *mut _)
}

/// Video from a paired PC. Dropped unless this is its second screen.
pub fn on_video(peer: &str, d: Vec<u8>) {
    if PEER.lock().unwrap().as_ref().is_some_and(|p| p.0 == peer) {
        let mut q = VIDEO.lock().unwrap();
        if q.len() < 120 {
            q.push_back(d);
        }
        drop(q);
        CAME.notify_all();
    }
}

/// Become the second screen of `peer`, called `name`. One at a time.
pub fn open(peer: String, name: String) -> R<()> {
    let mut g = PEER.lock().unwrap();
    if let Some((p, n)) = g.as_ref() {
        if *p == peer {
            return Ok(());
        }
        return Err(format!("This PC is already a second screen for {n}."));
    }
    *g = Some((peer.clone(), name.clone()));
    drop(g);
    VIDEO.lock().unwrap().clear();
    *SIZE.lock().unwrap() = (0, 0);
    *TEXT.lock().unwrap() = format!("Starting the second screen of {name}\u{2026}");
    CLOSING.store(false, Relaxed);
    std::thread::spawn(move || {
        if let Err(e) = window(&peer) {
            eprintln!("second screen window: {e}");
        }
        let _ = crate::notify(&peer, json!({"op": "display_off"}));
        *PEER.lock().unwrap() = None;
        crate::emit_ui(json!({"type": "second_screen_view", "peer": null}));
    });
    Ok(())
}

/// The other PC stopped it.
pub fn close(peer: &str) {
    if PEER.lock().unwrap().as_ref().is_some_and(|p| p.0 == peer) {
        unsafe {
            let _ = PostMessageW(Some(hwnd(&WINDOW)), CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

// ---------------------------------------------------------------- the window

fn window(peer: &str) -> Wr<()> {
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(PCWSTR::null())?.into();
        let class = |name, f: WNDPROC| {
            let c = WNDCLASSW { lpfnWndProc: f, hInstance: inst, lpszClassName: name, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
            RegisterClassW(&c); // again on the next open: fails, and the first one stays
        };
        class(w!("BunConnectSecondScreen"), Some(on_window));
        class(w!("BunConnectSecondScreenPicture"), Some(on_picture));
        // The screen the user is working on.
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
        let m = mi.rcMonitor;
        let (cw, ch) = (m.right - m.left, m.bottom - m.top);
        let win = CreateWindowExW(WS_EX_APPWINDOW, w!("BunConnectSecondScreen"), w!("Second screen - Bun Connect"), WS_POPUP | WS_CLIPCHILDREN, m.left, m.top, cw, ch, None, None, Some(inst), None)?;
        WINDOW.store(win.0 as isize, Relaxed);
        let pic = CreateWindowExW(WINDOW_EX_STYLE(0), w!("BunConnectSecondScreenPicture"), w!(""), WS_CHILD, 0, 0, cw, ch, Some(win), None, Some(inst), None)?;
        PICTURE.store(pic.0 as isize, Relaxed);
        SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED);
        let _ = ShowWindow(win, SW_SHOW);
        // To the front even when the other PC opened it, and this one is busy with another program.
        for z in [HWND_TOPMOST, HWND_NOTOPMOST] {
            let _ = SetWindowPos(win, Some(z), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        }
        let _ = SetForegroundWindow(win);
        let p = peer.to_string();
        let player = std::thread::spawn(move || play(&p, (cw as u32, ch as u32)));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetThreadExecutionState(ES_CONTINUOUS);
        CLOSING.store(true, Relaxed);
        CAME.notify_all();
        let _ = player.join();
        Ok(())
    }
}

/// Where the picture is in a window `w`x`h`: as big as fits, centered.
fn fit((w, h): (i32, i32), (pw, ph): (u32, u32)) -> RECT {
    let (pw, ph) = (pw.max(1) as f32, ph.max(1) as f32);
    let k = (w as f32 / pw).min(h as f32 / ph);
    let (fw, fh) = ((pw * k).round() as i32, (ph * k).round() as i32);
    let (l, t) = ((w - fw) / 2, (h - fh) / 2);
    RECT { left: l, top: t, right: l + fw, bottom: t + fh }
}

/// A spot of the window as one of the picture, 0 to 1 each way. Off it: its nearest edge.
fn spot(r: RECT, x: i32, y: i32) -> (f64, f64) {
    let to = |v: i32, a: i32, b: i32| ((v - a) as f64 / (b - a - 1).max(1) as f64).clamp(0.0, 1.0);
    (to(x, r.left, r.right), to(y, r.top, r.bottom))
}

fn here(win: HWND, x: i32, y: i32) -> Option<(f64, f64)> {
    let size = *SIZE.lock().unwrap();
    let mut c = RECT::default();
    unsafe { GetClientRect(win, &mut c) }.ok()?;
    (size.0 > 0).then(|| spot(fit((c.right, c.bottom), size), x, y))
}

fn send(v: Value) {
    if let Some((p, _)) = PEER.lock().unwrap().as_ref() {
        let _ = crate::notify(p, v);
    }
}

unsafe extern "system" fn on_window(win: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pos = || ((lp.0 & 0xffff) as i16 as i32, (lp.0 >> 16 & 0xffff) as i16 as i32);
    let point = |more: Value| {
        let (x, y) = pos();
        if let Some((x, y)) = here(win, x, y) {
            let mut v = json!({"op": "point", "x": x, "y": y});
            v.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
            send(v);
        }
    };
    match msg {
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            SetCapture(win);
            point(json!({"b": button(msg), "d": "down"}));
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            let _ = ReleaseCapture();
            point(json!({"b": button(msg), "d": "up"}));
        }
        WM_MOUSEMOVE => point(json!({})),
        WM_MOUSEWHEEL => {
            // ponytail: whole notches only; a touchpad's fine scrolling arrives as touch of its own where it matters
            let n = (wp.0 >> 16) as i16 as i32 / 120;
            let (x, y) = pos();
            let mut p = POINT { x, y };
            let _ = ScreenToClient(win, &mut p);
            if let Some((x, y)) = here(win, p.x, p.y).filter(|_| n != 0) {
                send(json!({"op": "point", "x": x, "y": y, "sy": -n}));
            }
        }
        // Fingers, as they are. Answered here, or Windows would turn them into a mouse as well.
        WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP => {
            use windows::Win32::UI::Input::Pointer::GetPointerInfo;
            let id = (wp.0 & 0xffff) as u32;
            let mut i = Default::default();
            if GetPointerInfo(id, &mut i).is_ok() {
                let mut p = i.ptPixelLocation;
                let _ = ScreenToClient(win, &mut p);
                let s = match msg {
                    WM_POINTERDOWN => "down",
                    WM_POINTERUP => "up",
                    _ => "move",
                };
                if let Some((x, y)) = here(win, p.x, p.y) {
                    send(json!({"op": "touch", "p": [{"id": id, "x": x, "y": y, "s": s}]}));
                }
            }
        }
        WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
            let _ = DestroyWindow(win);
        }
        CLOSE => {
            let _ = DestroyWindow(win);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(win, &mut ps);
            let mut r = RECT::default();
            let _ = GetClientRect(win, &mut r);
            FillRect(dc, &r, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0xdddddd));
            let size = (r.bottom / 36).max(18);
            let font = CreateFontW(-size, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
            let old = SelectObject(dc, font.into());
            let mut t: Vec<u16> = format!("{}\n\nPress Esc to leave", TEXT.lock().unwrap()).encode_utf16().collect();
            let mut box_ = RECT { left: r.right / 8, top: r.bottom / 2 - size * 2, right: r.right * 7 / 8, bottom: r.bottom };
            DrawTextW(dc, &mut t, &mut box_, DT_CENTER | DT_WORDBREAK | DT_NOPREFIX);
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            let _ = EndPaint(win, &ps);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(win, msg, wp, lp),
    }
    LRESULT(0)
}

fn button(msg: u32) -> &'static str {
    match msg {
        WM_RBUTTONDOWN | WM_RBUTTONUP => "right",
        WM_MBUTTONDOWN | WM_MBUTTONUP => "middle",
        _ => "left",
    }
}

/// The picture takes no input: it all goes to the window behind it.
unsafe extern "system" fn on_picture(win: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => DefWindowProcW(win, msg, wp, lp),
    }
}

/// Words instead of the picture; None: the picture.
fn say(text: Option<String>) {
    let picture = text.is_none();
    if let Some(t) = text {
        let mut g = TEXT.lock().unwrap();
        if *g == t {
            return;
        }
        *g = t;
    }
    unsafe {
        let _ = ShowWindowAsync(hwnd(&PICTURE), if picture { SW_SHOWNA } else { SW_HIDE });
        let _ = InvalidateRect(Some(hwnd(&WINDOW)), None, false);
    }
}

// ---------------------------------------------------------------- the video

fn play(peer: &str, (sw, sh): (u32, u32)) {
    crate::winmedia::com();
    let _ = unsafe { MFStartup(MF_VERSION, 0) };
    let (mut player, mut key, mut start, mut shown) = (None::<Player>, true, true, false);
    while !CLOSING.load(Relaxed) {
        if key {
            VIDEO.lock().unwrap().clear();
        }
        let ask = json!({"op": "display", "start": start, "key": key, "sharp": true, "w": 1920.max(sw), "sw": sw, "sh": sh});
        let r = crate::runtime().block_on(crate::call("ext_request", json!({"peer": peer, "v": ask})));
        if let Err(e) = r {
            say(Some(if e == crate::TOO_OLD { "Update Bun Connect on the other PC first.".into() } else { e }));
            (key, shown) = (true, false);
            wait(Duration::from_secs(2));
            continue;
        }
        (key, start) = (false, false);
        // A silent second: nothing moved there, or that PC is gone. Asking again tells which.
        while let Some(d) = next(Duration::from_secs(1)) {
            let (Some(head), Some(data)) = (d.get(..13), d.get(13..)) else { continue };
            let (whole, t) = (head[0] == 1, u64::from_be_bytes(head[1..9].try_into().unwrap()));
            let size = (u16::from_be_bytes([head[9], head[10]]) as u32, u16::from_be_bytes([head[11], head[12]]) as u32);
            if player.as_ref().is_some_and(|p| p.size != size) {
                player = None;
            }
            if player.is_none() && whole {
                match Player::new(size) {
                    Ok(p) => {
                        *SIZE.lock().unwrap() = size;
                        player = Some(p);
                    }
                    Err(e) => say(Some(format!("This PC can't play the video: {}", e.message()))),
                }
            }
            key = match player.as_mut() {
                None => true, // can't start in the middle
                Some(p) => match p.show(data, t) {
                    Ok(new) => {
                        if new && !shown {
                            shown = true;
                            say(None);
                        }
                        false
                    }
                    Err(e) => {
                        eprintln!("second screen video: {}", e.message());
                        player = None;
                        true
                    }
                },
            };
            let _ = crate::notify(peer, json!({"op": "video_ack", "t": t, "key": key}));
            key = false; // asked for with the answer
        }
    }
}

fn wait(d: Duration) {
    let until = Instant::now() + d;
    while Instant::now() < until && !CLOSING.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn next(d: Duration) -> Option<Vec<u8>> {
    let g = VIDEO.lock().unwrap();
    let (mut g, _) = CAME.wait_timeout_while(g, d, |q| q.is_empty() && !CLOSING.load(Relaxed)).unwrap();
    if CLOSING.load(Relaxed) { None } else { g.pop_front() }
}

/// Windows' decoder, and the window's picture, on one graphics card.
struct Player {
    size: (u32, u32),
    mft: IMFTransform,
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    sizes: ID3D11VideoProcessorEnumerator,
    proc_: ID3D11VideoProcessor,
    chain: IDXGISwapChain1,
    /// The decoder draws on this card; kept for as long as it may.
    _mgr: IMFDXGIDeviceManager,
}

impl Player {
    fn new(size: (u32, u32)) -> Wr<Self> {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.unwrap(), ctx.unwrap());
            let _ = dev.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let (mut token, mut mgr) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
            let mgr = mgr.unwrap();
            mgr.ResetDevice(&dev, token)?;

            let mft: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, mgr.as_raw() as usize)?;
            if let Ok(api) = mft.cast::<ICodecAPI>() {
                let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true)); // a picture in, that picture out
            }
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, (size.0 as u64) << 32 | size.1 as u64)?;
            mft.SetInputType(0, &t, 0)?;
            output(&mft)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;

            let win = hwnd(&PICTURE);
            let mut c = RECT::default();
            GetClientRect(win, &mut c)?;
            let (w, h) = (c.right.max(1) as u32, c.bottom.max(1) as u32);
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            };
            let factory: IDXGIFactory2 = dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let chain = factory.CreateSwapChainForHwnd(&dev, win, &desc, None, None)?;

            let (vdev, vctx): (ID3D11VideoDevice, ID3D11VideoContext) = (dev.cast()?, ctx.cast()?);
            let rate = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
            let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: size.0,
                InputHeight: size.1,
                OutputFrameRate: rate,
                OutputWidth: w,
                OutputHeight: h,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            };
            let sizes = vdev.CreateVideoProcessorEnumerator(&content)?;
            let proc_ = vdev.CreateVideoProcessor(&sizes, 0)?;
            // As the other PC made it (screen.rs Pipe): BT.601, studio range.
            vctx.VideoProcessorSetStreamColorSpace(&proc_, 0, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 4 });
            vctx.VideoProcessorSetOutputColorSpace(&proc_, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 });
            // The decoder's pictures are a little higher than the video (whole blocks of 16).
            vctx.VideoProcessorSetStreamSourceRect(&proc_, 0, true, Some(&RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 }));
            vctx.VideoProcessorSetStreamDestRect(&proc_, 0, true, Some(&fit((w as i32, h as i32), size)));
            Ok(Self { size, mft, vdev, vctx, sizes, proc_, chain, _mgr: mgr })
        }
    }

    /// One picture's video in; shows what comes out. True: something did.
    fn show(&mut self, data: &[u8], t: u64) -> Wr<bool> {
        unsafe {
            let buf = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            buf.Unlock()?;
            buf.SetCurrentLength(data.len() as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buf)?;
            s.SetSampleTime(t as i64 * 10)?;
            self.mft.ProcessInput(0, &s, 0)?;
            let mut last = None;
            loop {
                let mut db = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(None), dwStatus: 0, pEvents: ManuallyDrop::new(None) }];
                let mut status = 0;
                let r = self.mft.ProcessOutput(0, &mut db, &mut status);
                let got = ManuallyDrop::take(&mut db[0].pSample);
                drop(ManuallyDrop::take(&mut db[0].pEvents));
                match r {
                    Ok(()) => last = got.or(last),
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => output(&self.mft)?,
                    Err(e) => return Err(e),
                }
            }
            match last {
                Some(s) => self.draw(&s).map(|_| true),
                None => Ok(false),
            }
        }
    }

    unsafe fn draw(&self, s: &IMFSample) -> Wr<()> {
        let b: IMFDXGIBuffer = s.GetBufferByIndex(0)?.cast()?;
        let mut tex = None::<ID3D11Texture2D>;
        b.GetResource(&ID3D11Texture2D::IID, &mut tex as *mut _ as *mut _)?;
        let (tex, slice) = (tex.unwrap(), b.GetSubresourceIndex()?);
        let mut from_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
        from_desc.Anonymous.Texture2D = D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: slice };
        let to_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
        let (mut from, mut to) = (None, None);
        self.vdev.CreateVideoProcessorInputView(&tex, &self.sizes, &from_desc, Some(&mut from))?;
        let back: ID3D11Texture2D = self.chain.GetBuffer(0)?;
        self.vdev.CreateVideoProcessorOutputView(&back, &self.sizes, &to_desc, Some(&mut to))?;
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(from), ..Default::default() };
        let r = self.vctx.VideoProcessorBlt(&self.proc_, to.as_ref().unwrap(), 0, std::slice::from_ref(&stream));
        ManuallyDrop::drop(&mut stream.pInputSurface);
        r?;
        self.chain.Present(0, DXGI_PRESENT(0)).ok()
    }
}

/// Pictures come out as NV12.
unsafe fn output(mft: &IMFTransform) -> Wr<()> {
    for i in 0.. {
        let t = mft.GetOutputAvailableType(0, i)?; // none left: an error
        if t.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12 {
            return mft.SetOutputType(0, &t, 0);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_lands_on_the_picture() {
        let r = fit((1920, 1200), (1920, 1080)); // black bars above and below
        assert_eq!((r.left, r.top, r.right, r.bottom), (0, 60, 1920, 1140));
        assert_eq!(spot(r, 0, 60), (0.0, 0.0));
        assert_eq!(spot(r, 1919, 1139), (1.0, 1.0));
        assert_eq!(spot(r, 960, 5), (960.0 / 1919.0, 0.0)); // on a bar: its edge
    }
}
