//! The PC screen on a phone, to use the PC from it: pictures of the screen go out, and the phone
//! moves the mouse to exact spots (clicks, drags and keys use the remote's usual messages).
//! The same video shows the extra screen to a device that is this PC's second screen (second.rs).

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::second;

type R<T> = Result<T, String>;

fn es(e: windows::core::Error) -> String {
    e.message().to_string()
}

/// The main screen as a JPEG, at most `max_w` pixels wide (for phones that can't play video).
pub fn frame(max_w: u64) -> R<Value> {
    let (px, w, h) = grab(max_w)?;
    let jpg = jpeg(&px, w as u32, h as u32).map_err(es)?;
    Ok(json!({"jpg": B64.encode(jpg), "w": w, "h": h}))
}

/// The main screen's pixels (BGRA, top row first), at most `max_w` wide, sides even (for video).
fn grab(max_w: u64) -> R<(Vec<u8>, i32, i32)> {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    if w <= 0 || h <= 0 {
        return Err("No screen".into());
    }
    let scale = (max_w.clamp(320, 3840) as f64 / w as f64).min(1.0);
    let (sw, sh) = (((w as f64 * scale) as i32 & !1).max(2), ((h as f64 * scale) as i32 & !1).max(2));
    // ponytail: the main screen only
    let px = unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: sw,
                biHeight: -sh, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let r = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).map(|dib| {
            let old = SelectObject(mem, dib.into());
            // CAPTUREBLT: include see-through windows too.
            let rop = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
            let ok = if (sw, sh) == (w, h) {
                BitBlt(mem, 0, 0, w, h, Some(screen), 0, 0, rop).is_ok()
            } else {
                SetStretchBltMode(mem, HALFTONE);
                StretchBlt(mem, 0, 0, sw, sh, Some(screen), 0, 0, w, h, rop).as_bool()
            };
            let px = ok.then(|| std::slice::from_raw_parts(bits as *const u8, (sw * sh * 4) as usize).to_vec());
            SelectObject(mem, old);
            let _ = DeleteObject(dib.into());
            px
        });
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        r.map_err(es)?.ok_or("Can't read the screen")?
    };
    Ok((px, sw, sh))
}

fn jpeg(px: &[u8], w: u32, h: u32) -> windows::core::Result<Vec<u8>> {
    use windows::core::HSTRING;
    use windows::Foundation::{PropertyType, PropertyValue};
    use windows::Graphics::Imaging::*;
    use windows::Storage::Streams::*;
    crate::winmedia::com();
    let stream = InMemoryRandomAccessStream::new()?;
    let opts = BitmapPropertySet::new()?;
    opts.Insert(&HSTRING::from("ImageQuality"), &BitmapTypedValue::Create(&PropertyValue::CreateSingle(0.6)?, PropertyType::Single)?)?;
    let enc = BitmapEncoder::CreateWithEncodingOptionsAsync(BitmapEncoder::JpegEncoderId()?, &stream, &opts)?.join()?;
    enc.SetPixelData(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore, w, h, 96.0, 96.0, px)?;
    enc.FlushAsync()?.join()?;
    let n = stream.Size()? as u32;
    let r = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    r.LoadAsync(n)?.join()?;
    let mut out = vec![0u8; n as usize];
    r.ReadBytes(&mut out)?;
    Ok(out)
}

/// The pixel of the main screen (`extra`: of the extra one) at x and y, each from 0 to 1 across it.
pub fn spot(v: &Value) -> R<(i32, i32)> {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let at = |k: &str| v[k].as_f64().filter(|n| (0.0..=1.0).contains(n)).ok_or("Bad request");
    let (x, y) = (at("x")?, at("y")?);
    if v["extra"].as_bool() == Some(true) {
        let (l, t, w, h) = crate::display::extra().and_then(|e| e.at).ok_or("The extra screen is off")?;
        return Ok((l + (x * (w - 1) as f64).round() as i32, t + (y * (h - 1) as f64).round() as i32));
    }
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    Ok(((x * (w - 1) as f64).round() as i32, (y * (h - 1) as f64).round() as i32))
}

// ---- Live video: the screen as H.264, made by Windows' own encoder, played by the phone's. ----

const FPS: u64 = 60;
/// Bits a second for the slower ways below: fixed, 30 pictures a second.
const BITRATE: u32 = 6_000_000;
/// After a change, the same picture is sent this many more times (it sharpens meanwhile).
const SETTLE: u32 = 15;
/// Stop making video this long after the phone stops asking.
const IDLE: Duration = Duration::from_secs(3);

struct Chunk {
    key: bool,
    t: u64, // microseconds
    data: Vec<u8>,
}
struct Live {
    /// Which run of the video this is: an older one's thread, still on its way out, leaves it alone.
    id: u64,
    /// The extra screen, not the main one.
    extra: bool,
    q: Vec<Chunk>,
    want_key: bool,
    asked: Instant,
    size: (i32, i32),
    ms: (u32, u32), // time the PC took for the last picture: converting, encoding
    push: Option<Push>,
}

/// A viewer that gets the video as it is made, instead of asking for it again and again. Its
/// answers hold the video back, so old pictures never pile up on the way.
struct Push {
    peer: String,
    /// Pictures it hasn't answered yet.
    sent: VecDeque<Sent>,
    last: Second,
}

struct Sent {
    /// Stream time.
    t: u64,
    at: Instant,
    /// How long it took to make.
    made: Duration,
    key: bool,
}

/// This many pictures in the encoder and on their way together; after that the next one waits
/// (and is then the newest). It allows 60 a second up to about 65 ms from encoder to answer.
const AHEAD: usize = 4;

impl Live {
    fn room(&self, encoding: usize) -> bool {
        self.push.as_ref().is_none_or(|p| p.sent.len() + encoding < AHEAD)
    }
}

/// The last second of pushed video, added up.
#[derive(Default)]
struct Second {
    pictures: u32,
    bytes: usize,
    answers: u32,
    /// The fastest answer, in milliseconds.
    quick: Option<f32>,
    /// From sent to answered, and from taken to answered.
    net: Duration,
    lag: Duration,
    /// Converting and encoding.
    work: Duration,
    /// New pictures that had to wait for an answer.
    held: u32,
}

/// How big and how good the pictures are: less while the connection can't keep up.
struct Pace {
    step: usize,
    bad: u32,
    good: u32,
    /// Good seconds before trying better pictures again; longer each time that didn't last.
    patience: u32,
    /// The fastest answer so far, in milliseconds: what this connection can do.
    best: f32,
}
/// The pictures' width and bitrate, each of what the viewer's size asks for.
// Not for a busy PC: smaller video was no quicker to make there (`Urgent` is what helped).
const STEPS: [(f32, f32); 4] = [(1.0, 1.0), (1.0, 0.5), (0.75, 0.5), (0.5, 0.5)];

impl Pace {
    fn new() -> Self {
        Self { step: 0, bad: 0, good: 0, patience: 10, best: f32::MAX }
    }

    /// After each second with video in it: the average and the fastest answer, in milliseconds.
    /// Much slower than the connection can do means video is piling up on it. True: another step.
    fn next(&mut self, net: f32, quick: f32) -> bool {
        // ponytail: fixed limits, chosen on one laptop; measure more connections before tuning.
        self.best = self.best.min(quick);
        if net > self.best + 45.0 {
            (self.bad, self.good) = (self.bad + 1, 0);
            if self.bad >= 3 && self.step + 1 < STEPS.len() {
                (self.step, self.bad) = (self.step + 1, 0);
                self.patience = (self.patience * 2).min(80);
                return true;
            }
        } else {
            (self.good, self.bad) = (self.good + 1, 0);
            if self.good >= self.patience && self.step > 0 {
                (self.step, self.good) = (self.step - 1, 0);
                return true;
            }
        }
        false
    }

    /// For a screen `sw` wide and a viewer that wants at most `max_w`.
    fn width(&self, sw: u32, max_w: u64) -> u32 {
        (sw.min(max_w as u32) as f32 * STEPS[self.step].0) as u32 & !1
    }

    fn bitrate(&self, w: u32, h: u32) -> u32 {
        ((w * h * 6) as f32 * STEPS[self.step].1) as u32 // 1080p: 12 Mbit/s, 1600x720: 7
    }
}

/// While this lives, this program goes ahead of others. On a full processor that tripled the
/// pictures a second (14-28 to 54-55); the video itself takes only a few percent of it.
struct Urgent(u32);

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> isize;
    fn GetPriorityClass(process: isize) -> u32;
    fn SetPriorityClass(process: isize, class: u32) -> i32;
}

impl Urgent {
    fn new() -> Self {
        unsafe {
            let was = GetPriorityClass(GetCurrentProcess());
            SetPriorityClass(GetCurrentProcess(), 0x80); // HIGH_PRIORITY_CLASS
            Self(was)
        }
    }
}

impl Drop for Urgent {
    fn drop(&mut self) {
        unsafe { SetPriorityClass(GetCurrentProcess(), if self.0 == 0 { 0x20 } else { self.0 }) };
    }
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static FRESH: Condvar = Condvar::new();

/// Video of the extra screen is being made.
pub fn extra_live() -> bool {
    LIVE.lock().unwrap().as_ref().is_some_and(|l| l.extra)
}

/// Stop it now.
pub fn stop_extra() {
    LIVE.lock().unwrap().take_if(|l| l.extra);
}

/// The video of run `id`, unless that one is over.
fn mine(g: &mut Option<Live>, id: u64) -> Option<&mut Live> {
    g.as_mut().filter(|l| l.id == id)
}

/// The video made since the last ask (waits up to a second for some). `key`: start over from a
/// whole picture (a new viewer, or a decoder that lost track). One viewer at a time.
/// `push`: from now on send the video as it is made (`deliver`) and answer at once; the viewer
/// answers each picture (`answer`) and asks again now and then while the screen stands still.
/// `extra`: the extra screen, put on for it; such a viewer always takes pushed video.
pub fn video(peer: &str, v: &Value, extra: bool) -> R<Value> {
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let max_w = v["w"].as_u64().unwrap_or(1920);
    let push = extra || v["push"].as_bool() == Some(true);
    let taken = |l: &Live| l.asked.elapsed() < IDLE && l.push.as_ref().is_some_and(|p| !push || p.peer != peer);
    if LIVE.lock().unwrap().as_ref().is_some_and(taken) {
        return Err("Another device is showing this PC's screen".into());
    }
    if extra && (v["key"].as_bool() == Some(true) || second::shown_for().as_deref() != Some(peer)) {
        second::show(peer, v)?;
    }
    let mut g = LIVE.lock().unwrap();
    g.take_if(|l| l.extra != extra); // the same viewer, now looking at the other screen
    if g.is_none() {
        let id = RUNS.fetch_add(1, Relaxed);
        *g = Some(Live { id, extra, q: vec![], want_key: true, asked: Instant::now(), size: (0, 0), ms: (0, 0), push: None });
        std::thread::spawn(move || {
            if let Err(e) = run(id, max_w, extra, push) {
                eprintln!("Bun Connect video stopped: {e}");
            }
            LIVE.lock().unwrap().take_if(|l| l.id == id);
            FRESH.notify_all();
            if extra {
                second::lost();
            }
        });
    }
    let live = g.as_mut().unwrap();
    live.asked = Instant::now();
    if v["key"].as_bool() == Some(true) {
        live.want_key = true;
        live.q.clear();
        live.push = None;
    }
    if push {
        if live.push.is_none() {
            live.push = Some(Push { peer: peer.into(), sent: VecDeque::new(), last: Second::default() });
            live.want_key = true;
        }
        return Ok(json!({"push": true}));
    }
    let (mut g, _) = FRESH.wait_timeout_while(g, Duration::from_secs(1), |l| l.as_ref().is_some_and(|l| l.q.is_empty())).unwrap();
    let Some(live) = g.as_mut() else { return Err("The video stopped. Try again.".into()) };
    let chunks: Vec<Value> = live.q.drain(..).map(|c| json!({"k": c.key, "t": c.t, "d": B64.encode(&c.data)})).collect();
    Ok(json!({"w": live.size.0, "h": live.size.1, "ms": live.ms, "chunks": chunks}))
}

/// A viewer got the picture of stream time `t` (and all before it). `key`: it lost track, and needs
/// a whole picture.
pub fn answer(peer: &str, v: &Value) {
    let mut g = LIVE.lock().unwrap();
    let Some(l) = g.as_mut() else { return };
    let Some(p) = l.push.as_mut().filter(|p| p.peer == peer) else { return };
    l.asked = Instant::now();
    let t = v["t"].as_u64().unwrap_or(0);
    while let Some(Sent { at, made, .. }) = p.sent.pop_front_if(|s| s.t <= t) {
        p.last.answers += 1;
        p.last.net += at.elapsed();
        let ms = at.elapsed().as_secs_f32() * 1000.0;
        p.last.quick = Some(p.last.quick.map_or(ms, |q| q.min(ms)));
        p.last.lag += at.elapsed() + made;
    }
    // Unless one is on its way already.
    l.want_key |= v["key"].as_bool() == Some(true) && !p.sent.iter().any(|s| s.key);
}

/// New video: sent at once to a viewer that takes it as it comes, else kept until it asks.
/// `n` counts 60ths of a second of stream time, `every` of them a picture. False: nobody is
/// watching any more.
fn deliver(id: u64, out: Vec<(bool, Vec<u8>)>, (w, h): (u32, u32), conv: Duration, enc: Duration, n: &mut u64, every: u64) -> bool {
    let mut g = LIVE.lock().unwrap();
    let Some(l) = mine(&mut g, id) else { return false };
    l.size = (w as i32, h as i32);
    l.ms = (conv.as_millis() as u32, enc.as_millis() as u32);
    for (key, data) in out {
        let t = *n * 1_000_000 / FPS;
        *n += every;
        let Some(p) = l.push.as_mut() else {
            l.q.push(Chunk { key, t, data });
            continue;
        };
        let mut d = Vec::with_capacity(13 + data.len());
        d.push(key as u8);
        d.extend(t.to_be_bytes());
        d.extend((w as u16).to_be_bytes());
        d.extend((h as u16).to_be_bytes());
        d.extend(&data);
        p.last.pictures += 1;
        p.last.bytes += d.len();
        p.last.work += conv + enc;
        p.sent.push_back(Sent { t, at: Instant::now(), made: conv + enc, key });
        if crate::send_video(&p.peer, d).is_err() {
            return false; // it left
        }
    }
    // The phone fell behind: drop what it hasn't taken and start again from a whole picture.
    if l.q.len() > 2 * FPS as usize {
        l.q.clear();
        l.want_key = true;
    }
    drop(g);
    FRESH.notify_all();
    true
}

/// The graphics card's encoder didn't work on this PC: don't try it again.
static NO_CARD: AtomicBool = AtomicBool::new(false);

/// `run` with the pictures never leaving the graphics card. Fails at once if the card has no
/// encoder, and after a few seconds if its screen can't be read.
fn run_card(id: u64, max_w: u64, extra: bool) -> R<()> {
    let tick = Duration::from_micros(1_000_000 / FPS);
    let since = Instant::now();
    let mut worked = false;
    let mut card = None::<Card>;
    let (mut still, mut n, mut seen, mut dirty, mut key) = (SETTLE, 0u64, false, false, false);
    let (mut last, mut conv) = (Instant::now(), Duration::ZERO);
    let (mut pace, mut second, mut held) = (Pace::new(), Instant::now(), false);
    loop {
        let (room, done) = {
            let mut g = LIVE.lock().unwrap();
            let Some(l) = mine(&mut g, id) else { return Ok(()) };
            if l.asked.elapsed() > IDLE {
                return Ok(());
            }
            key |= std::mem::take(&mut l.want_key);
            let done = (second.elapsed() >= Duration::from_secs(1)).then(|| l.push.as_mut().map(|p| std::mem::take(&mut p.last))).flatten();
            (l.room(card.as_ref().map_or(0, |c| c.pipe.enc.sent.len())), done)
        };
        if let (Some(s), Some(c)) = (done.filter(|s| s.answers > 0), card.as_mut()) {
            let avg = |d: Duration, n: u32| d.as_secs_f32() * 1000.0 / n.max(1) as f32;
            let (net, took) = (avg(s.net, s.answers), second.elapsed().as_secs_f32());
            if stats() {
                eprintln!(
                    "{:.0} a second, {} held back, {}x{}, {:.1} of {:.1} Mbit/s, made in {:.0} ms, answered in {net:.0} ms, {:.0} ms after it was on the PC's screen",
                    s.pictures as f32 / took, s.held, c.pipe.w, c.pipe.h, s.bytes as f32 * 8e-6 / took,
                    pace.bitrate(c.pipe.w, c.pipe.h) as f32 * 1e-6, avg(s.work, s.pictures), avg(s.lag, s.answers)
                );
            }
            if pace.next(net, s.quick.unwrap_or(net)) {
                // A new encoder also for just another bitrate: Intel's ignores a change while it runs.
                c.pipe = Pipe::new(&c.dev, &c.ctx, &c.bgra, c.size, pace.width(c.size.0, max_w), &pace).map_err(es)?;
                (dirty, key) = (true, true);
            }
        }
        if second.elapsed() >= Duration::from_secs(1) {
            second = Instant::now();
        }
        if card.is_none() {
            match Card::new(max_w, &pace, extra) {
                Ok(c) => (card, worked) = (Some(c), true),
                // A secure screen, or an extra one still on its way: again in a moment.
                Err(e) if worked || (e.code() != NO_ENCODER && since.elapsed() < Duration::from_secs(4)) => {
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                }
                Err(e) => {
                    NO_CARD.fetch_or(e.code() == NO_ENCODER, Relaxed);
                    return Err(es(e));
                }
            }
            (seen, dirty, key) = (false, false, true);
        }
        let c = card.as_mut().unwrap();
        // Look for a new picture, but not for long while video is on its way out of the encoder.
        let wait = if !c.pipe.enc.sent.is_empty() || dirty { 1 } else if still < SETTLE && seen { 8 } else { 100 };
        let mut out = vec![];
        let r = c.next(wait).and_then(|ch| {
            while c.pipe.enc.pump(&mut out)? {}
            Ok(ch)
        });
        let changed = match r {
            Ok(ch) => ch,
            Err(e) => {
                if stats() {
                    eprintln!("the screen went away: {}", es(e));
                }
                card = None; // changed size, sleep, a secure screen: start over
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
        };
        seen |= changed;
        dirty |= changed;
        // Time for the next one? Never more than a few on their way: the newest picture is worth more.
        let due = seen && last.elapsed() >= tick - Duration::from_millis(3) && c.pipe.enc.sent.len() < 3;
        if due && dirty && !room && !held {
            held = true;
            if let Some(p) = mine(&mut LIVE.lock().unwrap(), id).and_then(|l| l.push.as_mut()) {
                p.last.held += 1;
            }
        }
        if due && room {
            still = if dirty { 0 } else { still + 1 };
            if still <= SETTLE || key {
                last = Instant::now();
                let t = c.pipe.nv12(&c.dev).map_err(es)?;
                conv = last.elapsed();
                let first = c.pipe.enc.n == 0;
                out.extend(c.pipe.enc.encode_card(&t, key || first).map_err(es)?);
                (dirty, key, held) = (false, false, false);
            }
        }
        if !out.is_empty() && !deliver(id, out, (c.pipe.w, c.pipe.h), conv, c.pipe.enc.took, &mut n, 1) {
            return Ok(());
        }
    }
}

/// BUNC_VIDEO_STATS: print how the video does, every second.
fn stats() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BUNC_VIDEO_STATS").is_some())
}

/// A screen's pictures, on the graphics card that draws it.
struct Card {
    dev: windows::Win32::Graphics::Direct3D11::ID3D11Device,
    ctx: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    dup: windows::Win32::Graphics::Dxgi::IDXGIOutputDuplication,
    bgra: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
    size: (u32, u32),
    pipe: Pipe,
}

impl Card {
    fn new(max_w: u64, pace: &Pace, extra: bool) -> windows::core::Result<Self> {
        use windows::core::Interface;
        use windows::Win32::Graphics::{Direct3D::*, Direct3D11::*, Dxgi::Common::*, Dxgi::*};
        unsafe {
            let (adapter, out) = output(extra)?;
            let (mut dev, mut ctx) = (None, None);
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
            D3D11CreateDevice(Some(&adapter), D3D_DRIVER_TYPE_UNKNOWN, Default::default(), flags, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.unwrap(), ctx.unwrap());
            let _ = dev.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true); // the encoder uses it too
            let dup = out.cast::<IDXGIOutput1>()?.DuplicateOutput(&dev)?;
            let m = dup.GetDesc().ModeDesc;
            if stats() {
                let name = adapter.GetDesc()?.Description;
                eprintln!("{}x{} drawn by {}", m.Width, m.Height, String::from_utf16_lossy(&name).trim_end_matches('\0'));
            }
            let desc = D3D11_TEXTURE2D_DESC {
                Width: m.Width,
                Height: m.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let mut bgra = None;
            dev.CreateTexture2D(&desc, None, Some(&mut bgra))?;
            let bgra = bgra.unwrap();
            let size = (m.Width, m.Height);
            let pipe = Pipe::new(&dev, &ctx, &bgra, size, pace.width(size.0, max_w), pace)?;
            Ok(Self { dev, ctx, dup, bgra, size, pipe })
        }
    }

    /// Waits up to `ms` for the screen to change, then keeps the new picture.
    fn next(&mut self, ms: u32) -> windows::core::Result<bool> {
        use windows::core::Interface;
        use windows::Win32::Graphics::{Direct3D11::*, Dxgi::*};
        unsafe {
            let (mut info, mut res) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.dup.AcquireNextFrame(ms, &mut info, &mut res) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                r => r?,
            }
            let new = info.LastPresentTime != 0;
            let r = if new { res.unwrap().cast::<ID3D11Texture2D>().map(|t| self.ctx.CopyResource(&self.bgra, &t)) } else { Ok(()) };
            self.dup.ReleaseFrame()?;
            r.map(|_| new)
        }
    }
}

/// Scales a picture and turns it into the encoder's NV12 with the card's video part, and encodes it.
struct Pipe {
    vdev: windows::Win32::Graphics::Direct3D11::ID3D11VideoDevice,
    vctx: windows::Win32::Graphics::Direct3D11::ID3D11VideoContext,
    sizes: windows::Win32::Graphics::Direct3D11::ID3D11VideoProcessorEnumerator,
    proc_: windows::Win32::Graphics::Direct3D11::ID3D11VideoProcessor,
    from: windows::Win32::Graphics::Direct3D11::ID3D11VideoProcessorInputView,
    enc: Encoder,
    w: u32,
    h: u32,
}

impl Pipe {
    /// From `bgra`, `sw`x`sh`, to video `w` wide.
    fn new(
        dev: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
        ctx: &windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
        bgra: &windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
        (sw, sh): (u32, u32),
        w: u32,
        pace: &Pace,
    ) -> windows::core::Result<Self> {
        use windows::core::Interface;
        use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*};
        use windows::Win32::Media::MediaFoundation::*;
        unsafe {
            let h = (sh as u64 * w as u64 / sw as u64) as u32 & !1;
            let (vdev, vctx): (ID3D11VideoDevice, ID3D11VideoContext) = (dev.cast()?, ctx.cast()?);
            let rate = DXGI_RATIONAL { Numerator: FPS as u32, Denominator: 1 };
            let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: sw,
                InputHeight: sh,
                OutputFrameRate: rate,
                OutputWidth: w,
                OutputHeight: h,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            };
            let sizes = vdev.CreateVideoProcessorEnumerator(&content)?;
            let proc_ = vdev.CreateVideoProcessor(&sizes, 0)?;
            // BT.601, studio range out of full-range RGB: what the phone is told (Encoder).
            vctx.VideoProcessorSetStreamColorSpace(&proc_, 0, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 });
            vctx.VideoProcessorSetOutputColorSpace(&proc_, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 4 });
            let view = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
            let mut from = None;
            vdev.CreateVideoProcessorInputView(bgra, &sizes, &view, Some(&mut from))?;

            let (mut token, mut mgr) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
            let mgr = mgr.unwrap();
            mgr.ResetDevice(dev, token)?;
            let enc = Encoder::on_card(w, h, pace.bitrate(w, h), &mgr)?;
            Ok(Self { vdev, vctx, sizes, proc_, from: from.unwrap(), enc, w, h })
        }
    }

    /// The picture as the encoder wants it. A new one each time: the encoder may still hold the last.
    fn nv12(&self, dev: &windows::Win32::Graphics::Direct3D11::ID3D11Device) -> windows::core::Result<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D> {
        use std::mem::ManuallyDrop;
        use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*};
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: self.w,
                Height: self.h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let (mut t, mut to) = (None, None);
            dev.CreateTexture2D(&desc, None, Some(&mut t))?;
            let t = t.unwrap();
            let view = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
            self.vdev.CreateVideoProcessorOutputView(&t, &self.sizes, &view, Some(&mut to))?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(Some(self.from.clone())), ..Default::default() };
            let r = self.vctx.VideoProcessorBlt(&self.proc_, to.as_ref().unwrap(), 0, std::slice::from_ref(&stream));
            ManuallyDrop::drop(&mut stream.pInputSurface);
            r.map(|_| t)
        }
    }
}

/// Capture, convert and encode, up to FPS times a second, while the phone keeps asking or answering.
fn run(id: u64, max_w: u64, extra: bool, push: bool) -> R<()> {
    crate::winmedia::com();
    let _ahead = Urgent::new();
    unsafe { windows::Win32::Media::MediaFoundation::MFStartup(windows::Win32::Media::MediaFoundation::MF_VERSION, 0) }.map_err(es)?;
    // Older phones, which ask for the video again and again, get it as they always did: below.
    if push && !NO_CARD.load(Relaxed) {
        match run_card(id, max_w, extra) {
            Err(e) => eprintln!("video without the graphics card: {e}"),
            ok => return ok,
        }
    }
    // ponytail: no `Pace` here, as before the card could do it; add it if slow links need it on such PCs
    let tick = Duration::from_micros(2_000_000 / FPS);
    let (mut dup, mut gdi) = (None::<Dup>, false);
    let (mut enc, mut px, mut small, mut yuv) = (None::<Encoder>, vec![], vec![], vec![]);
    let (mut w, mut h): (usize, usize);
    let (mut still, mut n) = (SETTLE, 0u64);
    loop {
        let top = Instant::now();
        let key = {
            let mut g = LIVE.lock().unwrap();
            let Some(l) = mine(&mut g, id) else { return Ok(()) };
            if l.asked.elapsed() > IDLE {
                return Ok(());
            }
            if l.room(0) { Some(std::mem::take(&mut l.want_key)) } else { None }
        };
        let Some(key) = key else {
            std::thread::sleep(Duration::from_millis(2)); // enough on the way: take the next one later, and newer
            continue;
        };
        // Wait for the screen to change (briefly while a change is still sharpening).
        let wait = if still < SETTLE && !px.is_empty() { tick.as_millis() as u32 } else { 100 };
        if dup.is_none() && !gdi {
            dup = Dup::new(extra).ok();
            gdi = dup.is_none() && !extra; // ponytail: GDI (slower) for PCs without Desktop Duplication
            if dup.is_none() && extra {
                std::thread::sleep(Duration::from_millis(300)); // still on its way, or a secure screen
                continue;
            }
        }
        let changed = match dup.as_mut() {
            Some(d) => match d.next(wait, &mut px) {
                Ok(c) => {
                    (w, h) = (d.w as usize, d.h as usize);
                    c
                }
                Err(_) => {
                    dup = None; // the screen changed mode, or a secure screen came up: start over
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }
            },
            None => {
                std::thread::sleep(Duration::from_millis(wait as u64).min(tick));
                let (p, gw, gh) = grab(max_w)?;
                let c = p != px;
                (px, w, h) = (p, gw as usize, gh as usize);
                c
            }
        };
        if px.is_empty() {
            continue;
        }
        still = if changed { 0 } else { still + 1 };
        if still > SETTLE && !key {
            continue;
        }
        let started = Instant::now();
        // Big screens go at half size, to keep up.
        let (src, stride, sw, sh) = if w as u64 > max_w {
            let (s, hw, hh) = half(&px, w, h, &mut small);
            (s, hw, hw, hh)
        } else {
            (&px[..], w, w & !1, h & !1)
        };
        if enc.as_ref().is_none_or(|e| (e.w, e.h) != (sw as u32, sh as u32)) {
            enc = Some(Encoder::new(sw as u32, sh as u32).map_err(es)?);
        }
        nv12(src, stride, sw, sh, &mut yuv);
        let conv = started.elapsed();
        let new_enc = enc.as_ref().unwrap().n == 0;
        let out = enc.as_mut().unwrap().encode(&yuv, key || new_enc).map_err(es)?;
        if !deliver(id, out, (sw as u32, sh as u32), conv, started.elapsed() - conv, &mut n, 2) {
            return Ok(());
        }
        std::thread::sleep(tick.saturating_sub(top.elapsed()));
    }
}

/// The main screen, or the extra one, and the graphics card that draws it.
fn output(extra: bool) -> windows::core::Result<(windows::Win32::Graphics::Dxgi::IDXGIAdapter, windows::Win32::Graphics::Dxgi::IDXGIOutput)> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::*;
    let name = extra.then(|| crate::display::extra().filter(|e| e.at.is_some()).map(|e| e.name).unwrap_or_default());
    unsafe {
        let f: IDXGIFactory1 = CreateDXGIFactory1()?;
        for i in 0.. {
            let card = f.EnumAdapters1(i)?; // none left: DXGI_ERROR_NOT_FOUND
            for o in 0.. {
                let Ok(out) = card.EnumOutputs(o) else { break };
                let d = out.GetDesc()?;
                let it = match &name {
                    Some(n) => String::from_utf16_lossy(&d.DeviceName).trim_end_matches('\0') == n,
                    None => d.AttachedToDesktop.as_bool() && (d.DesktopCoordinates.left, d.DesktopCoordinates.top) == (0, 0),
                };
                if it {
                    return Ok((card.cast()?, out));
                }
            }
        }
    }
    unreachable!()
}

/// A screen straight from the graphics card (Desktop Duplication, as OBS and game
/// streaming use): a millisecond or two a picture, and it says when nothing changed.
pub struct Dup {
    ctx: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    dup: windows::Win32::Graphics::Dxgi::IDXGIOutputDuplication,
    stage: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
    pub w: u32,
    pub h: u32,
}

impl Dup {
    pub fn new(extra: bool) -> windows::core::Result<Self> {
        use windows::core::Interface;
        use windows::Win32::Graphics::{Direct3D::*, Direct3D11::*, Dxgi::Common::*, Dxgi::*};
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            let (card, out) = output(extra)?;
            D3D11CreateDevice(Some(&card), D3D_DRIVER_TYPE_UNKNOWN, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx): (ID3D11Device, _) = (dev.unwrap(), ctx.unwrap());
            let dup = out.cast::<IDXGIOutput1>()?.DuplicateOutput(&dev)?;
            let m = dup.GetDesc().ModeDesc;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: m.Width,
                Height: m.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut stage = None;
            dev.CreateTexture2D(&desc, None, Some(&mut stage))?;
            Ok(Self { ctx, dup, stage: stage.unwrap(), w: m.Width, h: m.Height })
        }
    }

    /// Waits up to `ms` for the screen to change; then copies it into `px` (BGRA, top row first).
    pub fn next(&mut self, ms: u32, px: &mut Vec<u8>) -> windows::core::Result<bool> {
        use windows::core::Interface;
        use windows::Win32::Graphics::{Direct3D11::*, Dxgi::*};
        unsafe {
            let (mut info, mut res) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.dup.AcquireNextFrame(ms, &mut info, &mut res) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                r => r?,
            }
            // LastPresentTime 0: only the mouse moved (it isn't in the picture). The first time,
            // take the picture anyway: it's the whole screen.
            let copied = (info.LastPresentTime != 0 || px.is_empty())
                .then(|| res.unwrap().cast::<ID3D11Texture2D>().map(|t| self.ctx.CopyResource(&self.stage, &t)))
                .transpose();
            self.dup.ReleaseFrame()?;
            if copied?.is_none() {
                return Ok(false);
            }
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&self.stage, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let row = self.w as usize * 4;
            px.resize(row * self.h as usize, 0);
            for (y, dst) in px.chunks_exact_mut(row).enumerate() {
                dst.copy_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), row));
            }
            self.ctx.Unmap(&self.stage, 0);
            Ok(true)
        }
    }
}

/// Half size (each 2x2 block averaged), sides even.
fn half<'a>(px: &[u8], w: usize, h: usize, out: &'a mut Vec<u8>) -> (&'a [u8], usize, usize) {
    let (hw, hh) = ((w / 2) & !1, (h / 2) & !1);
    out.resize(hw * hh * 4, 0);
    for (src, dst) in px.chunks(w * 8).zip(out.chunks_exact_mut(hw * 4)) {
        let (r0, r1) = src.split_at(w * 4);
        for ((a, b), d) in r0.chunks_exact(8).zip(r1.chunks_exact(8)).zip(dst.chunks_exact_mut(4)) {
            for c in 0..4 {
                d[c] = ((a[c] as u16 + a[c + 4] as u16 + b[c] as u16 + b[c + 4] as u16) / 4) as u8;
            }
        }
    }
    (&out[..], hw, hh)
}

/// BGRA (`stride` pixels a row) to NV12, the encoder's input: `w`x`h` brightness, then colour for
/// each 2x2 block. BT.601, studio range. Two rows at a time, no indexing: fast even in a size build.
fn nv12(bgra: &[u8], stride: usize, w: usize, h: usize, out: &mut Vec<u8>) {
    out.resize(w * h * 3 / 2, 0);
    let (ys, uvs) = out.split_at_mut(w * h);
    let luma = |p: &[u8]| (((66 * p[2] as i32 + 129 * p[1] as i32 + 25 * p[0] as i32 + 128) >> 8) + 16) as u8;
    for ((src, y2), uv) in bgra.chunks(stride * 8).zip(ys.chunks_exact_mut(w * 2)).zip(uvs.chunks_exact_mut(w)).take(h / 2) {
        let (r0, r1) = src.split_at(stride * 4);
        let (y0, y1) = y2.split_at_mut(w);
        let pairs = r0[..w * 4].chunks_exact(8).zip(r1[..w * 4].chunks_exact(8));
        for ((((a, b), ya), yb), c) in pairs.zip(y0.chunks_exact_mut(2)).zip(y1.chunks_exact_mut(2)).zip(uv.chunks_exact_mut(2)) {
            (ya[0], ya[1], yb[0], yb[1]) = (luma(a), luma(&a[4..]), luma(b), luma(&b[4..]));
            let sum = |i: usize| (a[i] as i32 + a[i + 4] as i32 + b[i] as i32 + b[i + 4] as i32) / 4;
            let (b, g, r) = (sum(0), sum(1), sum(2));
            c[0] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
            c[1] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
        }
    }
}

/// Windows' H.264 encoder, set up for low delay: no waiting for later frames, steady bitrate.
struct Encoder {
    mft: windows::Win32::Media::MediaFoundation::IMFTransform,
    api: windows::Win32::Media::MediaFoundation::ICodecAPI,
    w: u32,
    h: u32,
    fps: u64,
    n: i64,
    /// Graphics card: its events, and how many pictures it asked for.
    ev: Option<(windows::Win32::Media::MediaFoundation::IMFMediaEventGenerator, u32)>,
    /// Graphics card: when each picture still inside it went in, and how long the last one took.
    sent: std::collections::VecDeque<Instant>,
    took: Duration,
}

/// The graphics card has few encoders to give: hand this one back.
impl Drop for Encoder {
    fn drop(&mut self) {
        use windows::core::Interface;
        if self.ev.is_some() {
            let _ = self.mft.cast::<windows::Win32::Media::MediaFoundation::IMFShutdown>().and_then(|s| unsafe { s.Shutdown() });
        }
    }
}

impl Encoder {
    /// Windows' own, on the processor.
    fn new(w: u32, h: u32) -> windows::core::Result<Self> {
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        let mft = unsafe { CoCreateInstance(&windows::Win32::Media::MediaFoundation::CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER) }?;
        Self::with(mft, w, h, BITRATE, FPS / 2, None)
    }

    /// The encoder of the graphics card the pictures are on. A PC may list another card's too:
    /// that one refuses them.
    fn on_card(w: u32, h: u32, bits: u32, card: &windows::Win32::Media::MediaFoundation::IMFDXGIDeviceManager) -> windows::core::Result<Self> {
        let mut r = Err(windows::core::Error::new(NO_ENCODER, "No graphics card encoder"));
        for a in card_encoders()? {
            r = unlocked(&a).and_then(|mft| Self::with(mft, w, h, bits, FPS, Some(card)));
            if r.is_ok() {
                break;
            }
        }
        r.map_err(|e| windows::core::Error::new(NO_ENCODER, e.message()))
    }

    /// `card`: the graphics card the pictures are on.
    fn with(
        mft: windows::Win32::Media::MediaFoundation::IMFTransform,
        w: u32,
        h: u32,
        bits: u32,
        fps: u64,
        card: Option<&windows::Win32::Media::MediaFoundation::IMFDXGIDeviceManager>,
    ) -> windows::core::Result<Self> {
        use windows::core::Interface;
        use windows::Win32::Media::MediaFoundation::*;
        use windows::Win32::System::Variant::VARIANT;
        unsafe {
            let ev = if card.is_some() { Some((mft.cast()?, 0)) } else { None };
            if let Some(c) = card {
                mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, c.as_raw() as usize)?;
            }
            let api: ICodecAPI = mft.cast()?;
            let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
            let _ = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32));
            let _ = api.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(fps as u32 * 10));
            let kind = |sub: &windows::core::GUID| -> windows::core::Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64)?;
                t.SetUINT64(&MF_MT_FRAME_RATE, fps << 32 | 1)?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT601.0 as u32)?;
                t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                Ok(t)
            };
            let out = kind(&MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
            mft.SetOutputType(0, &out, 0)?;
            mft.SetInputType(0, &kind(&MFVideoFormat_NV12)?, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self { mft, api, w, h, fps, n: 0, ev, sent: Default::default(), took: Duration::ZERO })
        }
    }

    /// One frame in; whatever the encoder has ready out, each marked whole-picture (key) or not.
    fn encode(&mut self, nv12: &[u8], key: bool) -> windows::core::Result<Vec<(bool, Vec<u8>)>> {
        use windows::Win32::Media::MediaFoundation::*;
        unsafe {
            let buf = MFCreateMemoryBuffer(nv12.len() as u32)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), p, nv12.len());
            buf.Unlock()?;
            buf.SetCurrentLength(nv12.len() as u32)?;
            self.feed(&buf, key)
        }
    }

    /// A picture (NV12) on the graphics card in; as `encode`.
    fn encode_card(&mut self, t: &windows::Win32::Graphics::Direct3D11::ID3D11Texture2D, key: bool) -> windows::core::Result<Vec<(bool, Vec<u8>)>> {
        use windows::core::Interface;
        use windows::Win32::Media::MediaFoundation::*;
        unsafe {
            let buf = MFCreateDXGISurfaceBuffer(&windows::Win32::Graphics::Direct3D11::ID3D11Texture2D::IID, t, 0, false)?;
            buf.SetCurrentLength(buf.cast::<IMF2DBuffer>()?.GetContiguousLength()?)?;
            self.feed(&buf, key)
        }
    }

    fn feed(&mut self, buf: &windows::Win32::Media::MediaFoundation::IMFMediaBuffer, key: bool) -> windows::core::Result<Vec<(bool, Vec<u8>)>> {
        use std::mem::ManuallyDrop;
        use windows::Win32::Media::MediaFoundation::*;
        use windows::Win32::System::Variant::VARIANT;
        unsafe {
            if key {
                let _ = self.api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
            }
            let sample = MFCreateSample()?;
            sample.AddBuffer(buf)?;
            let dur = 10_000_000 / self.fps as i64; // 100 ns units
            sample.SetSampleTime(self.n * dur)?;
            sample.SetSampleDuration(dur)?;
            self.n += 1;
            let mut out = vec![];
            if self.ev.is_some() {
                // It takes a moment to start; after that it asks for a picture at once.
                let until = Instant::now() + Duration::from_secs(2);
                while self.ev.as_ref().unwrap().1 == 0 {
                    if Instant::now() > until {
                        return Err(windows::core::Error::new(MF_E_NO_EVENTS_AVAILABLE, "The graphics card's encoder didn't answer"));
                    }
                    if !self.pump(&mut out)? {
                        std::thread::sleep(Duration::from_micros(500));
                    }
                }
                self.ev.as_mut().unwrap().1 -= 1;
                self.mft.ProcessInput(0, &sample, 0)?;
                // Its video comes a few ms later (`pump`): the next picture needn't wait for it.
                self.sent.push_back(Instant::now());
                return Ok(out);
            }
            self.mft.ProcessInput(0, &sample, 0)?;

            loop {
                let info = self.mft.GetOutputStreamInfo(0)?;
                let own = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32 != 0;
                let given = if own {
                    None
                } else {
                    let s = MFCreateSample()?;
                    s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(1 << 20))?)?;
                    Some(s)
                };
                let mut db = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(given), dwStatus: 0, pEvents: ManuallyDrop::new(None) }];
                let mut status = 0;
                let r = self.mft.ProcessOutput(0, &mut db, &mut status);
                let got = ManuallyDrop::take(&mut db[0].pSample);
                drop(ManuallyDrop::take(&mut db[0].pEvents));
                match r {
                    Ok(()) => {
                        let Some(s) = got else { continue };
                        let b = s.ConvertToContiguousBuffer()?;
                        let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                        b.Lock(&mut p, None, Some(&mut len))?;
                        let data = std::slice::from_raw_parts(p, len as usize).to_vec();
                        b.Unlock()?;
                        let clean = s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) == 1;
                        out.push((clean || has_idr(&data), data));
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        let t = self.mft.GetOutputAvailableType(0, 0)?;
                        self.mft.SetOutputType(0, &t, 0)?;
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok(out)
        }
    }
}

impl Encoder {
    /// Graphics card: handle one of its events. False: none waiting.
    fn pump(&mut self, out: &mut Vec<(bool, Vec<u8>)>) -> windows::core::Result<bool> {
        use std::mem::ManuallyDrop;
        use windows::Win32::Media::MediaFoundation::*;
        let (ev, need) = self.ev.as_mut().unwrap();
        unsafe {
            let e = match ev.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                    return Ok(false);
                }
                e => e?,
            };
            let kind = e.GetType()?;
            if kind == METransformNeedInput.0 as u32 {
                *need += 1;
            } else if kind == METransformHaveOutput.0 as u32 {
                let mut db = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(None), dwStatus: 0, pEvents: ManuallyDrop::new(None) }];
                let mut status = 0;
                let r = self.mft.ProcessOutput(0, &mut db, &mut status);
                let got = ManuallyDrop::take(&mut db[0].pSample);
                drop(ManuallyDrop::take(&mut db[0].pEvents));
                if matches!(&r, Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE) {
                    self.mft.SetOutputType(0, &self.mft.GetOutputAvailableType(0, 0)?, 0)?;
                    return Ok(true);
                }
                r?;
                if let Some(s) = got {
                    let b = s.ConvertToContiguousBuffer()?;
                    let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                    b.Lock(&mut p, None, Some(&mut len))?;
                    let data = std::slice::from_raw_parts(p, len as usize).to_vec();
                    b.Unlock()?;
                    out.push((has_idr(&data), data));
                    self.took = self.sent.pop_front().map(|t| t.elapsed()).unwrap_or_default();
                }
            }
            Ok(true)
        }
    }
}

/// This PC's graphics card can't encode: Windows' own encoder does it.
const NO_ENCODER: windows::core::HRESULT = windows::Win32::Media::MediaFoundation::MF_E_TOPO_CODEC_NOT_FOUND;

/// The graphics cards' H.264 encoders (Intel Quick Sync and the like).
fn card_encoders() -> windows::core::Result<Vec<windows::Win32::Media::MediaFoundation::IMFActivate>> {
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::CoTaskMemFree;
    let kind = |sub| MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: sub };
    let (input, output) = (kind(MFVideoFormat_NV12), kind(MFVideoFormat_H264));
    unsafe {
        let (mut list, mut n) = (std::ptr::null_mut(), 0);
        MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, Some(&input), Some(&output), &mut list, &mut n)?;
        let all = (0..n as usize).filter_map(|i| (*list.add(i)).take()).collect();
        CoTaskMemFree(Some(list as *const _));
        Ok(all)
    }
}

fn unlocked(a: &windows::Win32::Media::MediaFoundation::IMFActivate) -> windows::core::Result<windows::Win32::Media::MediaFoundation::IMFTransform> {
    use windows::Win32::Media::MediaFoundation::*;
    unsafe {
        let mft: IMFTransform = a.ActivateObject()?;
        mft.GetAttributes()?.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
        Ok(mft)
    }
}

/// Whether H.264 data (Annex B) holds a whole picture (an IDR slice).
fn has_idr(d: &[u8]) -> bool {
    d.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pace_follows_the_connection() {
        let mut p = Pace::new();
        let run = |p: &mut Pace, n: u32, net: f32| (0..n).filter(|_| p.next(net, 8.0)).count();
        assert_eq!(run(&mut p, 20, 20.0), 0); // all well: as it is
        assert_eq!((p.width(1600, 1920), p.bitrate(1600, 720)), (1600, 6_912_000));
        assert_eq!(run(&mut p, 2, 200.0), 0); // a hiccup isn't a reason
        assert_eq!(run(&mut p, 1, 20.0), 0);
        // Piling up: first a lower quality, then smaller too, and no less than the last step.
        assert_eq!(run(&mut p, 3, 200.0), 1);
        assert_eq!((p.width(1600, 1920), p.bitrate(1600, 720)), (1600, 3_456_000));
        assert_eq!(run(&mut p, 60, 200.0), STEPS.len() - 2);
        assert_eq!(p.width(1600, 1920), 800);
        // Good again: one step back, only after a while.
        assert_eq!((run(&mut p, 79, 20.0), run(&mut p, 1, 20.0)), (0, 1));
        assert_eq!(p.width(1600, 1920), 1200);
        // Far away, but nothing piling up.
        let mut far = Pace::new();
        assert!((0..20).all(|_| !far.next(130.0, 121.0)));
    }

    #[test]
    fn answers_hold_the_video_back() {
        let push = Push { peer: "a".into(), sent: (0..4).map(|t| Sent { t, at: Instant::now(), made: Duration::ZERO, key: t == 2 }).collect(), last: Second::default() };
        *LIVE.lock().unwrap() = Some(Live { id: 0, extra: false, q: vec![], want_key: false, asked: Instant::now(), size: (0, 0), ms: (0, 0), push: Some(push) });
        let room = || LIVE.lock().unwrap().as_ref().unwrap().room(0);
        assert!(!room());
        answer("b", &json!({"t": 3})); // someone else's
        assert!(!room());
        assert!(video("b", &json!({"push": true}), false).is_err()); // one viewer at a time
        answer("a", &json!({"t": 1, "key": true})); // a whole one is on its way already
        assert!(!LIVE.lock().unwrap().as_ref().unwrap().want_key);
        answer("a", &json!({"t": 2, "key": true}));
        let g = LIVE.lock().unwrap().take().unwrap();
        assert!(g.room(2) && !g.room(3) && g.want_key);
        assert_eq!(g.push.unwrap().last.answers, 3);
    }

    #[test]
    fn nv12_colours() {
        // 2x2 white, then 2x2 black, side by side (4x2): BGRA.
        let mut px = vec![];
        for _row in 0..2 {
            px.extend([255u8, 255, 255, 255].repeat(2));
            px.extend([0u8, 0, 0, 255].repeat(2));
        }
        let mut out = vec![];
        nv12(&px, 4, 4, 2, &mut out);
        assert_eq!(&out[..4], &[235, 235, 16, 16]); // brightness, studio range
        assert_eq!(&out[8..], &[128, 128, 128, 128]); // grey: no colour
        let red = [0u8, 0, 255, 255].repeat(4);
        nv12(&red, 2, 2, 2, &mut out);
        assert_eq!(out, vec![82, 82, 82, 82, 90, 240]);
    }

    #[test]
    fn finds_whole_pictures() {
        assert!(has_idr(&[0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x65, 9]));
        assert!(!has_idr(&[0, 0, 0, 1, 0x41, 9]));
    }

    /// Time of each step at full size: cargo test screen::tests::speed -- --ignored --nocapture
    #[test]
    #[ignore]
    fn speed() {
        crate::winmedia::com();
        unsafe { windows::Win32::Media::MediaFoundation::MFStartup(windows::Win32::Media::MediaFoundation::MF_VERSION, 0) }.unwrap();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetProcessDPIAware() };
        let mut d = Dup::new(false).unwrap();
        let mut px = vec![];
        let first = d.next(500, &mut px);
        assert!(first.as_ref().is_ok_and(|&c| c), "no first picture: {first:?}");
        let t = Instant::now();
        let got = d.next(0, &mut px).unwrap();
        let g = t.elapsed();
        let (w, h) = (d.w as usize, d.h as usize);
        let t = Instant::now();
        let mut yuv = vec![];
        nv12(&px, w, w, h, &mut yuv);
        let c = t.elapsed();
        let mut enc = Encoder::new(w as u32, h as u32).unwrap();
        enc.encode(&yuv, true).unwrap();
        let t = Instant::now();
        let mut n = 0;
        for k in 0..10 {
            yuv[k * 997] ^= 0xff; // a small change each time
            n += enc.encode(&yuv, false).unwrap().len();
        }
        println!("{w}x{h}: duplication {g:?} (changed: {got}), nv12 {c:?} (debug build), encode {:?} ({n} out of 10)", t.elapsed() / 10);
    }

    #[test]
    fn halves() {
        let px = [10u8, 20, 30, 255, 30, 40, 50, 255, 50, 60, 70, 255, 70, 80, 90, 255].repeat(4); // 4x4
        let mut out = vec![];
        let (got, w, h) = half(&px, 4, 4, &mut out);
        assert_eq!((w, h), (2, 2));
        assert_eq!(&got[..8], &[20, 30, 40, 255, 60, 70, 80, 255]);
    }

    /// Encodes a moving picture with Windows' encoder and checks it starts with a whole picture.
    #[test]
    fn encodes_h264() {
        crate::winmedia::com();
        unsafe { windows::Win32::Media::MediaFoundation::MFStartup(windows::Win32::Media::MediaFoundation::MF_VERSION, 0) }.unwrap();
        let (w, h) = (320usize, 240usize);
        let mut enc = Encoder::new(w as u32, h as u32).unwrap();
        let mut got = vec![];
        let mut yuv = vec![];
        for f in 0..10 {
            let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w + f * 8) as u8, (i / w) as u8, 128, 255]).collect();
            nv12(&px, w, w, h, &mut yuv);
            got.extend(enc.encode(&yuv, f == 0).unwrap());
        }
        assert!(!got.is_empty(), "no video out");
        assert!(got[0].0, "first chunk is not a whole picture");
        assert!(got[0].1.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7), "no SPS");
        assert!(got.len() >= 8, "only {} frames out of 10: the encoder is holding frames back", got.len());
    }
}
