//! Checks the second screen on this PC, without a phone. Needs the screen driver (driver/).
//!   second_screen status | attach W H | detach
//!   second_screen check              the whole feature with a stand-in phone: permission, video,
//!                                    fingers and mouse, Stop, leaving, a lost connection (~45 s)
//!   second_screen push SECONDS DELAY_MS smooth|sharp|main [FILE.h264]
//!                                    how fast: video through a real paired connection to a stand-in phone in this
//!                                    program, which answers each picture DELAY_MS late; the video is kept in FILE,
//!                                    and when each picture came (Unix ms) in FILE.txt: with `pad`, their age
//!   second_screen anim SECONDS       something moving on the extra screen, for `push`
//!   second_screen pad SECONDS        for a real phone: prints the fingers, and shows the clock as black and white
//!                                    cells (24 bits of Unix ms, 4 of check), so a recording of the phone tells the delay
//!   second_screen view SECONDS       this PC shows its own extra screen, as another PC would (two programs)
//! BUNC_VIDEO_STATS=1 prints how the video does, every second.

use bun_connect_core::Node;
use bunc_shell::{display, screen};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

type R<T> = Result<T, String>;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| a.get(i).cloned().unwrap_or_default();
    let _ = unsafe { SetProcessDPIAware() };
    let r = match arg(0).as_str() {
        "status" => status(),
        "attach" => display::attach(arg(1).parse().unwrap_or(1920), arg(2).parse().unwrap_or(1080)).map(|e| println!("{e:?}")),
        "detach" => display::detach().map(|_| println!("{:?}", display::extra())),
        "check" => check(),
        "push" => push(arg(1).parse().unwrap_or(10), arg(2).parse().unwrap_or(0), &arg(3), &arg(4)),
        "anim" => anim(arg(1).parse().unwrap_or(30)),
        "pad" => pad(arg(1).parse().unwrap_or(30)),
        "view" => view(arg(1).parse().unwrap_or(15)),
        "viewer" => viewer(&arg(1), arg(2).parse().unwrap_or(15)),
        _ => Err("see the top of second_screen.rs".into()),
    };
    if let Err(e) = r {
        eprintln!("FAILED: {e}");
        std::process::exit(1);
    }
}

fn status() -> R<()> {
    let e = display::extra().ok_or("The driver isn't installed")?;
    println!("{e:?}\nsizes: {:?}", display::sizes(&e.name));
    Ok(())
}

/// This program's own Bun Connect, and a phone that isn't there, paired with it over loopback.
struct Pair {
    dir: std::path::PathBuf,
    phone: Node,
    pc: String,
}

fn call(c: &str, v: Value) -> R<Value> {
    bunc_shell::runtime().block_on(bunc_shell::call(c.to_string(), v))
}

impl Pair {
    fn new() -> R<Self> {
        let dir = std::env::temp_dir().join(format!("bunc-second-{}", std::process::id()));
        bunc_shell::start(dir.join("pc"), dir.join("files"), Arc::new(Events))?;
        let phone = Node::new(&dir.join("phone"), dir.join("files"), "Stand-in phone".into(), Arc::new(|_| {})).map_err(|e| e.to_string())?;
        let code = call("pair_code", json!({}))?["uri"].as_str().ok_or("no code")?.to_string();
        let pc = bun_connect_core::pair::PairInfo::parse(&code)?.fingerprint;
        let rt = bunc_shell::runtime();
        rt.block_on(async { phone.start(0).await }).map_err(|e| e.to_string())?;
        rt.block_on(phone.pair(&code))?;
        Ok(Self { dir, phone, pc })
    }

    fn allow(&self, what: &str, on: bool) -> R<Value> {
        call("set_allow", json!({"id": self.phone.id(), "what": what, "on": on}))
    }

    /// The phone asks the PC.
    fn ask(&self, v: Value) -> R<Value> {
        bunc_shell::runtime().block_on(self.phone.request(&self.pc, v, Duration::from_secs(20)))
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        bunc_shell::shutdown(); // as the app on quitting
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What the app's window would be told.
static TOLD: Mutex<Vec<Value>> = Mutex::new(Vec::new());
struct Events;
impl bunc_shell::Host for Events {
    fn emit(&self, v: Value) {
        TOLD.lock().unwrap().push(v);
    }
}

fn told(kind: &str) -> Vec<Value> {
    TOLD.lock().unwrap().iter().filter(|v| v["type"] == kind).cloned().collect()
}

/// A window on the extra screen that notes the fingers and clicks it gets.
static INPUT: Mutex<Vec<String>> = Mutex::new(Vec::new());
unsafe extern "system" fn note(win: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::Pointer::GetPointerInfo;
    let what = match msg {
        WM_POINTERDOWN => "finger down",
        WM_POINTERUPDATE => "finger moves",
        WM_POINTERUP => "finger up",
        WM_LBUTTONDOWN => "left down",
        WM_LBUTTONUP => "left up",
        WM_RBUTTONDOWN => "right down",
        WM_MOUSEWHEEL => "wheel",
        _ => return DefWindowProcW(win, msg, wp, lp),
    };
    let (mut x, mut y) = ((lp.0 & 0xffff) as i16 as i32, (lp.0 >> 16 & 0xffff) as i16 as i32);
    let mut i = Default::default();
    if matches!(msg, WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP) && GetPointerInfo((wp.0 & 0xffff) as u32, &mut i).is_ok() {
        let mut p = i.ptPixelLocation;
        let _ = ScreenToClient(win, &mut p);
        (x, y) = (p.x, p.y);
    }
    INPUT.lock().unwrap().push(format!("{what} {x},{y}"));
    LRESULT(0)
}

fn note_window((l, t, w, h): (i32, i32, i32, i32)) {
    std::thread::spawn(move || unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(note), lpszClassName: w!("BuncCheck"), ..Default::default() };
        RegisterClassW(&class);
        let _win = CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("BuncCheck"), w!(""), WS_POPUP | WS_VISIBLE, l, t, w, h, None, None, None, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
    std::thread::sleep(Duration::from_millis(400));
}

fn check() -> R<()> {
    if display::extra().ok_or("The driver isn't installed")?.at.is_some() {
        return Err("The extra screen is on already: something else uses it".into());
    }
    let p = Pair::new()?;
    let on = || display::extra().and_then(|e| e.at);
    let until = |secs: u64, f: &dyn Fn() -> bool| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) && !f() {
            std::thread::sleep(Duration::from_millis(50));
        }
        f().then(|| t.elapsed())
    };
    let bad = std::cell::Cell::new(0);
    let is = |what: &str, ok: bool, more: String| {
        println!("{}  {what}  {more}", if ok { "ok    " } else { "FAILED" });
        bad.set(bad.get() + !ok as u32);
    };
    static PICTURES: AtomicU32 = AtomicU32::new(0);
    static ANSWER: AtomicBool = AtomicBool::new(true);
    let (phone, pc) = (p.phone.clone(), p.pc.clone());
    p.phone.set_video_handler(Arc::new(move |_, d| {
        PICTURES.fetch_add(1, Relaxed);
        if ANSWER.load(Relaxed) {
            let t = u64::from_be_bytes(d[1..9].try_into().unwrap());
            let _ = phone.notify(&pc, json!({"op": "video_ack", "t": t}));
        }
    }));
    let video = |start: bool| p.ask(json!({"op": "display", "w": 2400, "sw": 2400, "sh": 1080, "key": true, "start": start}));

    // Permission.
    let r = video(true);
    is("asks before it shows anything", r.as_ref().is_err_and(|e| e.contains("permission")) && on().is_none(), format!("{:?}", told("ask").last().map(|v| v["what"].clone())));
    p.allow("display", true)?;
    let r = p.ask(json!({"op": "video", "push": true, "key": true}));
    is("the PC's own screen stays private", r.is_err(), String::new());
    let r = p.ask(json!({"op": "key", "k": "a"}));
    is("no keys with it", r.as_ref().is_ok_and(|v| v.is_null()) && told("ask").len() == 2, String::new());

    // On.
    let t = Instant::now();
    video(true)?;
    is("the screen is on", on().is_some(), format!("{:?} after {} ms", on(), t.elapsed().as_millis()));
    let first = until(8, &|| PICTURES.load(Relaxed) > 0);
    is("video comes", first.is_some(), format!("after {:?}", first));
    is("the app is told who it is for", told("second_screen").last().is_some_and(|v| v["peer"] == p.phone.id()), String::new());

    // Fingers and mouse, on a window of our own that covers it.
    let (l, t, w, h) = on().ok_or("The extra screen went away")?;
    note_window((l, t, w, h));
    let mut was = POINT::default();
    let _ = unsafe { GetCursorPos(&mut was) };
    let send = |v: Value| {
        let _ = p.phone.notify(&p.pc, v);
        std::thread::sleep(Duration::from_millis(120));
    };
    let finger = |id: u64, x: f64, y: f64, s: &str| send(json!({"op": "touch", "p": [{"id": id, "x": x, "y": y, "s": s}]}));
    finger(1, 0.5, 0.5, "down");
    finger(2, 0.25, 0.5, "down");
    finger(1, 0.75, 0.5, "move");
    finger(1, 0.75, 0.5, "up");
    finger(2, 0.25, 0.5, "up");
    let got = std::mem::take(&mut *INPUT.lock().unwrap());
    let px = |x: f64, y: f64| format!("{},{}", (x * (w - 1) as f64).round(), (y * (h - 1) as f64).round());
    let has = |s: String| got.contains(&s);
    is(
        "two fingers land where they should",
        has(format!("finger down {}", px(0.5, 0.5))) && has(format!("finger down {}", px(0.25, 0.5))) && has(format!("finger moves {}", px(0.75, 0.5))) && got.iter().filter(|g| g.starts_with("finger up")).count() == 2,
        format!("{} messages", got.len()),
    );
    send(json!({"op": "point", "x": 0.5, "y": 0.25, "b": "left", "d": "down"}));
    send(json!({"op": "point", "x": 0.5, "y": 0.25, "b": "left", "d": "up"}));
    send(json!({"op": "point", "x": 0.5, "y": 0.25, "sy": 1}));
    let got = std::mem::take(&mut *INPUT.lock().unwrap());
    // Windows rounds a mouse's spot by a pixel.
    let near = |kind: &str| {
        let at = got.iter().find_map(|g| g.strip_prefix(kind)).and_then(|s| s.split_once(',')).and_then(|(x, y)| Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?)));
        at.is_some_and(|(x, y)| (x - w / 2).abs() <= 2 && (y - h / 4).abs() <= 2)
    };
    is("the mouse too", near("left down ") && near("left up ") && got.iter().any(|g| g.starts_with("wheel")), format!("{got:?}"));
    finger(3, 0.5, 0.5, "down"); // left down, for the next step

    // Stopped on the PC.
    call("second_screen_stop", json!({}))?;
    is("Stop takes it off", on().is_none(), String::new());
    std::thread::sleep(Duration::from_millis(300));
    let got = INPUT.lock().unwrap().clone();
    is("and lifts the finger", got.iter().any(|g| g.starts_with("finger up")), format!("{:?}", got.last()));
    let r = video(false);
    is("it stays off for a page still open", r.as_ref().is_err_and(|e| e.contains("Stopped")) && on().is_none(), format!("{r:?}"));
    PICTURES.store(0, Relaxed);
    video(true)?;
    is("opened anew, it is back", on().is_some() && until(8, &|| PICTURES.load(Relaxed) > 0).is_some(), String::new());

    // Left.
    p.ask(json!({"op": "display_off"}))?;
    is("leaving takes it off", on().is_none(), String::new());

    // A connection that is lost: 3 s without an answer, then 15 to come back.
    video(true)?;
    until(8, &|| PICTURES.load(Relaxed) > 0);
    ANSWER.store(false, Relaxed);
    std::thread::sleep(Duration::from_secs(8));
    is("a short gap keeps it", on().is_some(), String::new());
    ANSWER.store(true, Relaxed);
    video(false)?;
    std::thread::sleep(Duration::from_secs(1));
    ANSWER.store(false, Relaxed);
    let gone = until(25, &|| on().is_none());
    is("a lost device takes it off", gone.is_some_and(|d| d > Duration::from_secs(14)), format!("after {gone:?}"));

    // Permission taken away while it's on.
    ANSWER.store(true, Relaxed);
    video(true)?;
    p.allow("display", false)?;
    is("taking the permission away takes it off", on().is_none(), String::new());
    let mark = p.dir.join("pc").join("second-screen-on");
    is("nothing left behind", !mark.exists(), String::new());
    let _ = unsafe { SetCursorPos(was.x, was.y) };
    if bad.get() > 0 { Err(format!("{} of them", bad.get())) } else { Ok(()) }
}

/// How fast: asks for the video as the app does, and answers each picture `delay` ms late.
fn push(secs: u64, delay: u64, how: &str, file: &str) -> R<()> {
    use std::io::Write;
    let es = |e: std::io::Error| e.to_string();
    let p = Pair::new()?;
    let (phone, pc) = (&p.phone, &p.pc);
    let extra = how != "main";
    p.allow(if extra { "display" } else { "control" }, true)?;

    #[derive(Default)]
    struct Got {
        pictures: u32,
        whole: u32,
        bytes: usize,
        sizes: Vec<(u16, u16)>,
        late: u32,
        last: Option<u64>,
        /// Asked, and when the first and every whole picture came.
        whole_at: Vec<u128>,
    }
    let asked = Arc::new(Mutex::new(Instant::now()));
    let got = Arc::new(Mutex::new(Got::default()));
    let out = Mutex::new(if file.is_empty() { None } else { Some((std::fs::File::create(file).map_err(es)?, std::fs::File::create(format!("{file}.txt")).map_err(es)?)) });
    let (g, ph, id, asked_at) = (got.clone(), phone.clone(), pc.clone(), asked.clone());
    phone.set_video_handler(Arc::new(move |_, d| {
        let t = u64::from_be_bytes(d[1..9].try_into().unwrap());
        let size = (u16::from_be_bytes([d[9], d[10]]), u16::from_be_bytes([d[11], d[12]]));
        let n = {
            let mut g = g.lock().unwrap();
            g.pictures += 1;
            g.whole += d[0] as u32;
            if d[0] == 1 {
                g.whole_at.push(asked_at.lock().unwrap().elapsed().as_millis());
            }
            g.bytes += d.len();
            g.late += g.last.is_some_and(|l| t <= l) as u32;
            g.last = Some(t);
            if g.sizes.last() != Some(&size) {
                g.sizes.push(size);
            }
            g.pictures
        };
        if let Some((f, times)) = out.lock().unwrap().as_mut() {
            let _ = f.write_all(&d[13..]);
            let _ = writeln!(times, "{:.1}", unix_ms());
        }
        let (ph, id) = (ph.clone(), id.clone());
        bunc_shell::runtime().spawn(async move {
            tokio::time::sleep(Duration::from_millis(if n > 30 { delay } else { 1 })).await;
            let _ = ph.notify(&id, json!({"op": "video_ack", "t": t}));
        });
    }));
    let ask = |key: bool| p.ask(json!({"op": if extra { "display" } else { "video" }, "push": true, "w": 2400, "sw": 2400, "sh": 1080, "sharp": how == "sharp", "key": key, "start": key}));
    *asked.lock().unwrap() = Instant::now();
    println!("asked: {}", ask(true)?);
    let start = Instant::now();
    println!("answered after {} ms", asked.lock().unwrap().elapsed().as_millis());
    while start.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_secs(1));
        ask(false)?;
    }
    let g = got.lock().unwrap();
    let s = start.elapsed().as_secs_f64();
    println!("{:.1} pictures a second, {} whole ones, {:.1} Mbit/s, sizes {:?}, out of order {}", g.pictures as f64 / s, g.whole, g.bytes as f64 * 8e-6 / s, g.sizes, g.late);
    println!("whole pictures came {:?} ms after asking", g.whole_at);
    println!("an older phone asking meanwhile: {:?}", screen::video("other", &json!({"op": "video"}), false));
    Ok(())
}

/// A bar sweeping across the extra screen and the same millisecond clock on both screens.
fn anim(secs: u64) -> R<()> {
    let (l, t, w, h) = display::extra().and_then(|e| e.at).ok_or("The extra screen is off")?;
    let es = |e: windows::core::Error| e.to_string();
    unsafe {
        let style = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let open = |x, y, w, h| CreateWindowExW(style, w!("STATIC"), w!(""), WS_POPUP | WS_VISIBLE, x, y, w, h, None, None, None, None);
        let wins = [(open(l, t, w, h).map_err(es)?, w, h), (open(40, 40, 700, 200).map_err(es)?, 700, 200)];
        let font = CreateFontW(160, 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, NONANTIALIASED_QUALITY, 0, w!("Consolas"));
        let (white, dark) = (CreateSolidBrush(COLORREF(0xffffff)), CreateSolidBrush(COLORREF(0x503010)));
        let bufs: Vec<_> = wins
            .iter()
            .map(|&(win, w, h)| {
                let dc = GetDC(Some(win));
                let mem = CreateCompatibleDC(Some(dc));
                SelectObject(mem, CreateCompatibleBitmap(dc, w, h).into());
                SelectObject(mem, font.into());
                SetBkMode(mem, TRANSPARENT);
                SetTextColor(mem, COLORREF(0xffffff));
                (dc, mem)
            })
            .collect();
        let start = Instant::now();
        let mut drawn = 0u32;
        while start.elapsed() < Duration::from_secs(secs) {
            drawn += 1;
            let top = Instant::now();
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            let ms = start.elapsed().as_millis() as i32;
            let clock: Vec<u16> = format!("{:05}", ms % 100_000).encode_utf16().collect();
            for (&(_, w, h), &(dc, mem)) in wins.iter().zip(&bufs) {
                FillRect(mem, &RECT { left: 0, top: 0, right: w, bottom: h }, dark);
                let x = ms * w / 2000 % w;
                FillRect(mem, &RECT { left: x, top: h * 3 / 4, right: x + 60, bottom: h }, white);
                let _ = TextOutW(mem, 20, 10, &clock);
                let _ = BitBlt(dc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
            }
            let _ = GdiFlush();
            std::thread::sleep(Duration::from_micros(16_000).saturating_sub(top.elapsed()));
        }
        println!("drew {:.1} a second", drawn as f64 / start.elapsed().as_secs_f64());
    }
    Ok(())
}

fn unix_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros() as f64 / 1000.0
}

/// Blue while a finger is down.
fn pad(secs: u64) -> R<()> {
    let (l, t, w, h) = display::extra().and_then(|e| e.at).ok_or("The extra screen is off")?;
    let es = |e: windows::core::Error| e.to_string();
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(note), lpszClassName: w!("BuncPad"), ..Default::default() };
        RegisterClassW(&class);
        let style = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let win = CreateWindowExW(style, w!("BuncPad"), w!(""), WS_POPUP | WS_VISIBLE, l, t, w, h, None, None, None, None).map_err(es)?;
        let dc = GetDC(Some(win));
        let mem = CreateCompatibleDC(Some(dc));
        SelectObject(mem, CreateCompatibleBitmap(dc, w, h).into());
        let brush = |c| CreateSolidBrush(COLORREF(c));
        let (white, black, grey, blue) = (brush(0xffffff), brush(0), brush(0x404040), brush(0xff6000));
        let (start, mut drawn, mut down) = (Instant::now(), Instant::now(), 0);
        while start.elapsed() < Duration::from_secs(secs) {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
                for s in INPUT.lock().unwrap().drain(..) {
                    down += s.starts_with("finger down") as i32 - s.starts_with("finger up") as i32;
                    println!("{:.1} {s}", unix_ms());
                }
            }
            if drawn.elapsed() >= Duration::from_millis(16) {
                drawn = Instant::now();
                FillRect(mem, &RECT { left: 0, top: 0, right: w, bottom: h }, if down > 0 { blue } else { grey });
                let ms = unix_ms() as u64 & 0xff_ffff;
                let code = ms << 4 | (0..6).fold(0, |c, i| c ^ (ms >> (i * 4) & 15));
                for i in 0..28 {
                    let cell = RECT { left: w * i / 28, top: h / 4, right: w * (i + 1) / 28, bottom: h / 2 };
                    FillRect(mem, &cell, if code >> (27 - i) & 1 == 1 { white } else { black });
                }
                let x = ((ms % 2000) as i32) * w / 2000;
                FillRect(mem, &RECT { left: x, top: h * 3 / 4, right: x + 60, bottom: h }, white);
                let _ = BitBlt(dc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
                let _ = GdiFlush();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    Ok(())
}

/// This PC shows its own extra screen: a second program of this kind is the other PC.
fn view(secs: u64) -> R<()> {
    let dir = std::env::temp_dir().join(format!("bunc-second-{}", std::process::id()));
    bunc_shell::start(dir.join("pc"), dir.join("files"), Arc::new(Events))?;
    call("set_name", json!({"name": "The first PC"}))?;
    let code = call("pair_code", json!({}))?["uri"].as_str().ok_or("no code")?.to_string();
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = std::process::Command::new(me).args(["viewer", &code, &secs.to_string()]).spawn().map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(20);
    let peer = loop {
        if let Some(p) = call("peers", json!({}))?.as_array().and_then(|a| a.first().cloned()) {
            break p["id"].clone();
        }
        if Instant::now() > until {
            return Err("The other program didn't pair".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    call("set_allow", json!({"id": peer, "what": "display", "on": true}))?;
    let t = Instant::now();
    let mut on = None;
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        let e = display::extra().and_then(|e| e.at);
        if e != on {
            println!("{:>6} ms  extra screen: {e:?}", t.elapsed().as_millis());
            on = e;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("after it left: {:?}", display::extra().and_then(|e| e.at));
    bunc_shell::shutdown();
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

fn viewer(code: &str, secs: u64) -> R<()> {
    let dir = std::env::temp_dir().join(format!("bunc-second-{}", std::process::id()));
    bunc_shell::start(dir.join("pc"), dir.join("files"), Arc::new(Events))?;
    call("pair_with", json!({"code": code}))?;
    let pc = bun_connect_core::pair::PairInfo::parse(code)?.fingerprint;
    call("second_screen_view", json!({"peer": pc, "name": "The first PC"}))?;
    std::thread::sleep(Duration::from_secs(secs));
    // As Esc does.
    let win = unsafe { FindWindowW(w!("BunConnectSecondScreen"), None) }.map_err(|e| e.to_string())?;
    let _ = unsafe { PostMessageW(Some(win), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)) };
    std::thread::sleep(Duration::from_secs(2));
    println!("the window is closed: {}", told("second_screen_view").len() == 1);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
