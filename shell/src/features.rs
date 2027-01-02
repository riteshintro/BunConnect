//! Feature messages between paired devices: phone remote for the PC, media both ways,
//! phone notifications on the PC, browsing the phone's photos from the PC, chat, printing on
//! the PC's printers, PC sound on the phone, and the phone's mic and camera on the PC.
//!
//! Every feature but chat needs the receiving device's consent per peer (`Node::allowed`):
//! "control" (input, links, clipboard, media, sound, mic, camera, power), "photos", "notifs", "print",
//! "display" (be this PC's second screen: see and touch the extra screen, nothing else of the PC).
//! Phone status and ringing need none: any paired device may see the battery or find the phone.
//! "clipboard": both sides turn it on to share their clipboards (see clip.rs).
//! A request without it asks the local user (an `ask` event) and fails; fire-and-forget input
//! without it is dropped.

use base64::{engine::general_purpose::STANDARD as B64, Engine};

use bun_connect_core::Node;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

type R<T> = Result<T, String>;

pub struct Feat {
    pub node: Node,
    data: PathBuf,
    /// How the PC treats each app's mirrored notifications: "silent" (listed, no pop-up) or
    /// "hide" (dropped). Apps not listed pop up.
    pub modes: Mutex<HashMap<String, String>>,
    /// PC: phones whose leaving locks Windows.
    pub lock_leave: Mutex<Vec<String>>,
    /// PC: each phone's last status, to warn once when its battery runs low or fills.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    status: Mutex<HashMap<String, Value>>,
    #[cfg(not(target_os = "android"))]
    input: Mutex<Option<enigo::Enigo>>,
    /// Stops the PC-sound stream to a phone.
    #[cfg(windows)]
    listen: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    /// Feeds the phone's mic into the player thread.
    #[cfg(windows)]
    mic: Mutex<Option<std::sync::mpsc::Sender<Vec<i16>>>>,
    /// Stopped on the PC: ignore the mic until the phone ends that stream.
    #[cfg(windows)]
    mic_blocked: std::sync::atomic::AtomicBool,
    /// Output device the phone's mic plays into (None: default speakers).
    #[cfg(windows)]
    pub mic_out: Mutex<Option<String>>,
}

pub static FEAT: OnceLock<Arc<Feat>> = OnceLock::new();
/// Last thing shared to us from another Android app (the UI takes it).
pub static SHARE: Mutex<Option<Value>> = Mutex::new(None);

pub fn init(node: Node, data: PathBuf) -> Arc<Feat> {
    #[cfg(windows)]
    let mic_out = std::fs::read_to_string(data.join("mic_out")).ok().filter(|s| !s.is_empty());
    let read = |name: &str| std::fs::read(data.join(name)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let mut modes: HashMap<String, String> = read("notif_modes.json").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    // Apps muted by an older version stay hidden.
    if let Some(Value::Array(old)) = read("muted.json") {
        modes.extend(old.iter().filter_map(|p| p.as_str()).map(|p| (p.to_string(), "hide".to_string())));
    }
    let lock_leave = read("lock_on_leave.json").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let f = Arc::new(Feat {
        node: node.clone(),
        data,
        modes: Mutex::new(modes),
        lock_leave: Mutex::new(lock_leave),
        status: Default::default(),
        #[cfg(not(target_os = "android"))]
        input: Mutex::new(None),
        #[cfg(windows)]
        listen: Mutex::new(None),
        #[cfg(windows)]
        mic: Mutex::new(None),
        #[cfg(windows)]
        mic_blocked: Default::default(),
        #[cfg(windows)]
        mic_out: Mutex::new(mic_out),
    });
    let h = f.clone();
    node.set_ext_handler(Arc::new(move |peer: &str, v: Value| handle(&h, peer, v)));
    let _ = FEAT.set(f.clone());
    #[cfg(windows)]
    {
        let w = f.clone();
        std::thread::spawn(move || lock_watch(&w));
        let w = f.clone();
        std::thread::spawn(move || crate::clip::watch(w));
    }
    f
}

impl Feat {
    fn emit(&self, v: Value) {
        crate::emit_ui(v);
    }

    #[cfg(windows)]
    pub fn set_mic_out(&self, id: Option<String>) {
        let _ = std::fs::write(self.data.join("mic_out"), id.as_deref().unwrap_or(""));
        *self.mic_out.lock().unwrap() = id;
        *self.mic.lock().unwrap() = None; // the next chunk starts a player on the new output
    }

    /// PC: stop sending our sound and playing a phone's mic.
    pub fn stop_streams(&self) {
        #[cfg(windows)]
        {
            if let Some(s) = self.listen.lock().unwrap().take() {
                s.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            self.mic_blocked.store(true, std::sync::atomic::Ordering::Relaxed);
            *self.mic.lock().unwrap() = None;
        }
    }

    /// "show", "silent" or "hide" for one app's notifications.
    pub fn set_mode(&self, pkg: &str, mode: &str) {
        let mut m = self.modes.lock().unwrap();
        match mode {
            "silent" | "hide" => m.insert(pkg.to_string(), mode.to_string()),
            _ => m.remove(pkg),
        };
        let _ = std::fs::write(self.data.join("notif_modes.json"), serde_json::to_vec(&*m).unwrap_or_default());
        let _ = std::fs::remove_file(self.data.join("muted.json"));
    }

    pub fn set_lock_leave(&self, peer: &str, on: bool) {
        let mut l = self.lock_leave.lock().unwrap();
        l.retain(|p| p != peer);
        if on {
            l.push(peer.to_string());
        }
        let _ = std::fs::write(self.data.join("lock_on_leave.json"), serde_json::to_vec(&*l).unwrap_or_default());
    }
}

const CONTROL_OPS: &[&str] = &[
    "control", "open", "clip", "media_get", "media", "mv", "btn", "scroll", "key", "combo", "text", "listen", "mic", "cam", "power",
    "macs", "quick_get", "torch", "volume", "ringer", "screen", "video", "to",
];
/// Fire-and-forget input: dropped without asking (the remote asks with "control" first).
const INPUT_OPS: &[&str] = &["mv", "to", "btn", "scroll", "key", "combo", "text", "mic", "touch", "point"];

/// The permission a message needs. None: nothing this version knows.
fn needs(op: &str) -> Option<&'static str> {
    Some(match op {
        // A second screen sees and touches the extra screen; "control" isn't needed, and isn't given.
        #[cfg(windows)]
        "display" | "touch" | "point" | "display_off" => "display",
        o if CONTROL_OPS.contains(&o) => "control",
        "photos" | "thumb" | "photo_get" | "photo_png" => "photos",
        "ls" | "file_get" => "files",
        "notif_reply" => "notifs",
        "printers" | "print" => "print",
        "clip_sync" => "clipboard",
        _ => return None,
    })
}

fn handle(f: &Feat, peer: &str, v: Value) -> R<Value> {
    let op = v["op"].as_str().unwrap_or("").to_string();
    match op.as_str() {
        "notif" => return on_notif(f, peer, v).map(|_| Value::Null),
        "chat" => return on_chat(f, peer, &v),
        "pcm" => return on_pcm(f, peer, v),
        "phone_status" => return on_status(f, peer, v),
        "ring" => return ring(&v),
        // Counts only from the device the video goes to.
        #[cfg(windows)]
        "video_ack" => {
            crate::screen::answer(peer, &v);
            return Ok(Value::Null);
        }
        // "Second screen" clicked on a paired PC: show its extra screen here.
        "display_open" => return display_open(f, peer),
        "display_closed" => return display_closed(f, peer),
        _ => {}
    }
    let need = needs(&op).ok_or(crate::TOO_OLD)?;
    if !f.node.allowed(peer, need) {
        // Input is dropped quietly (the remote asked with "control" first); anything else asks here.
        if INPUT_OPS.contains(&op.as_str()) {
            return Ok(Value::Null);
        }
        f.emit(json!({"type": "ask", "peer": peer, "what": need}));
        return Err("Waiting for permission on the other device. Allow it there and try again.".into());
    }
    if op == "clip_sync" {
        return crate::clip::receive(&v);
    }
    platform(f, peer, &op, v)
}

fn peer_name(f: &Feat, peer: &str) -> String {
    f.node.peers().into_iter().find(|p| p.id == peer).map(|p| p.name).unwrap_or_else(|| "Paired device".into())
}

/// Quick text between paired devices, kept in the chat history (chat.rs).
/// A message may carry the names of files sent along with it (they come as a normal transfer).
fn on_chat(f: &Feat, peer: &str, v: &Value) -> R<Value> {
    let text = v["text"].as_str().unwrap_or("");
    let files: Vec<String> = v["files"].as_array().into_iter().flatten().filter_map(|n| n.as_str()).take(1000).map(String::from).collect();
    if (text.trim().is_empty() && files.is_empty()) || text.chars().count() > 100_000 {
        return Err("Message is empty or too long".into());
    }
    let at = crate::chat::now();
    let msg = crate::chat::Msg { id: None, me: false, text: text.into(), at, files: Some(files.clone()), path: None };
    let id = crate::chat::add(peer, &msg).map_err(|e| eprintln!("chat history: {e}")).ok();
    f.emit(json!({"type": "chat", "peer": peer, "text": text, "files": files, "at": at, "id": id}));
    let body = match (text.is_empty(), files.len()) {
        (false, _) => text.to_string(),
        (true, 1) => format!("Sent you {}", files[0]),
        (true, n) => format!("Sent you {n} files"),
    };
    alert(f, &peer_name(f, peer), &body);
    Ok(Value::Null)
}

/// System notification, only when the user isn't looking at the app.
#[cfg(not(target_os = "android"))]
fn alert(f: &Feat, title: &str, text: &str) {
    if !crate::focused() {
        toast(f, title, text);
    }
}

#[cfg(not(target_os = "android"))]
fn toast(_: &Feat, title: &str, text: &str) {
    crate::toast(title, text);
}

#[cfg(target_os = "android")]
fn alert(_: &Feat, title: &str, text: &str) {
    let _ = crate::android::call(&json!({"op": "notify", "title": title, "text": text}));
}

#[cfg(windows)]
fn pcm_bytes(pcm: &[i16]) -> String {
    let b: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    B64.encode(b)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn pcm_samples(d: &str) -> R<Vec<i16>> {
    let b = B64.decode(d).map_err(|_| "Bad audio")?;
    Ok(b.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect())
}

// ---------------------------------------------------------------- PC side

#[cfg(not(target_os = "android"))]
fn platform(f: &Feat, _peer: &str, op: &str, v: Value) -> R<Value> {
    match op {
        "control" => Ok(json!(true)),
        "open" => {
            let t = v["target"].as_str().unwrap_or("").trim();
            let lower = t.to_ascii_lowercase();
            let web = lower.starts_with("https://") || lower.starts_with("http://");
            if !web && (t.is_empty() || !std::path::Path::new(t).exists()) {
                return Err(format!("Not found on the PC: {t}"));
            }
            crate::open(t).map(|_| Value::Null)
        }
        "clip" => copy(v["text"].as_str().unwrap_or("")).map(|_| Value::Null),
        "media_get" => media_now(),
        "media" => {
            let k = match v["action"].as_str().unwrap_or("") {
                "toggle" => "play",
                "next" => "next",
                "prev" => "prev",
                "vol_up" => "volup",
                "vol_down" => "voldown",
                "mute" => "mute",
                _ => return Err("Unknown media action".into()),
            };
            input(f, "combo", &json!({"keys": k}))
        }
        "listen" => listen(f, _peer, v["on"].as_bool().unwrap_or(false)),
        "mic" => mic(f, _peer, &v),
        "cam" => {
            // One frame per request, so the phone never sends faster than we show them.
            f.emit(json!({"type": "cam", "peer": _peer, "d": v["d"]}));
            Ok(Value::Null)
        }
        "printers" => printers(),
        "print" => print(f, _peer, &v),
        "power" => power(v["what"].as_str().unwrap_or("")),
        "macs" => macs(),
        "ls" => ls(v["path"].as_str().unwrap_or("")),
        #[cfg(windows)]
        "screen" => crate::screen::frame(v["w"].as_u64().unwrap_or(1280)),
        #[cfg(windows)]
        "video" => crate::screen::video(_peer, &v, false),
        // The same video, of the extra screen, which goes on for it.
        #[cfg(windows)]
        "display" => crate::screen::video(_peer, &v, true),
        // Only from the device the screen is on for, late fingers of another one are dropped.
        #[cfg(windows)]
        "touch" | "point" if crate::second::shown_for().as_deref() != Some(_peer) => Ok(Value::Null),
        #[cfg(windows)]
        "touch" => crate::touch::touch(&v).map(|_| Value::Null),
        #[cfg(windows)]
        "point" => point(f, &v),
        #[cfg(windows)]
        "display_off" => {
            crate::second::left(_peer);
            Ok(Value::Null)
        }
        "file_get" => {
            let ticket = v["ticket"].as_str().ok_or("Bad request")?.to_string();
            let paths: Vec<PathBuf> = serde_json::from_value(v["paths"].clone()).map_err(|e| e.to_string())?;
            if paths.is_empty() || paths.len() > 1000 || paths.iter().any(|p| !p.is_absolute()) {
                return Err("Bad request".into());
            }
            let items = bun_connect_core::items_from_paths(&paths).map_err(|e| e.to_string())?;
            f.node.send_ticket(_peer, items, Some(ticket)).map(|job| json!(job))
        }
        _ => input(f, op, &v),
    }
}

/// A second screen's own mouse: always to a spot of the extra screen first, and then `b` (with
/// `d`: down or up) or the wheel there, so it can't click anywhere else.
#[cfg(windows)]
fn point(f: &Feat, v: &Value) -> R<Value> {
    input(f, "to", &json!({"x": v["x"], "y": v["y"], "extra": true}))?;
    if v["b"].is_string() {
        input(f, "btn", &json!({"b": v["b"], "d": v["d"]}))?;
    }
    if v["sx"].is_number() || v["sy"].is_number() {
        input(f, "scroll", &json!({"x": v["sx"], "y": v["sy"]}))?;
    }
    Ok(Value::Null)
}

/// A paired PC wants this device as its second screen: the UI opens it, or asks.
#[cfg(not(target_os = "android"))]
fn display_open(f: &Feat, peer: &str) -> R<Value> {
    if !cfg!(windows) || !f.node.peers().iter().any(|p| p.id == peer && p.platform == "windows") {
        return Err("Not supported on this device".into());
    }
    f.emit(json!({"type": "display_open", "peer": peer}));
    Ok(Value::Null)
}

#[cfg(target_os = "android")]
fn display_open(f: &Feat, peer: &str) -> R<Value> {
    crate::android::call(&json!({"op": "display_open", "peer": peer, "name": peer_name(f, peer)}))
}

/// The PC whose second screen this is stopped it.
fn display_closed(f: &Feat, peer: &str) -> R<Value> {
    #[cfg(windows)]
    crate::viewer::close(peer);
    f.emit(json!({"type": "display_closed", "peer": peer}));
    Ok(Value::Null)
}

/// One folder of this PC for a phone to browse; "" lists the main folders and the drives.
#[cfg(not(target_os = "android"))]
fn ls(path: &str) -> R<Value> {
    use std::path::Path;
    let entry = |name: String, path: &Path, dir: bool, size: u64, modified: u64, place: bool| {
        json!({"name": name, "path": path, "dir": dir, "size": size, "modified": modified, "place": place})
    };
    if path.is_empty() {
        let mut out = vec![];
        if let Some(home) = dirs_home() {
            for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"] {
                let p = home.join(sub);
                if p.is_dir() {
                    out.push(entry(sub.into(), &p, true, 0, 0, true));
                }
            }
            out.push(entry("Home folder".into(), &home, true, 0, 0, true));
        }
        #[cfg(windows)]
        for d in b'A'..=b'Z' {
            let p = PathBuf::from(format!("{}:\\", d as char));
            if p.exists() {
                out.push(entry(format!("Drive {}:", d as char), &p, true, 0, 0, true));
            }
        }
        return Ok(json!({"path": "", "parent": null, "entries": out}));
    }
    let dir = Path::new(path);
    if !dir.is_absolute() {
        return Err("Bad request".into());
    }
    let mut entries: Vec<(bool, String, Value)> = std::fs::read_dir(dir)
        .map_err(|e| format!("Can't open this folder: {e}"))?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let md = e.metadata().ok()?;
            #[cfg(windows)]
            if std::os::windows::fs::MetadataExt::file_attributes(&md) & 0x6 != 0 {
                return None; // hidden or system
            }
            if name.starts_with('.') {
                return None;
            }
            let modified = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            let v = entry(name.clone(), &e.path(), md.is_dir(), md.len(), modified, false);
            Some((!md.is_dir(), name.to_lowercase(), v))
        })
        .collect();
    entries.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    entries.truncate(5000); // ponytail: a cap, not paging; page if someone hits it
    // A drive's top goes back to the list of folders and drives.
    let parent = dir.parent().map_or(String::new(), |p| p.display().to_string());
    Ok(json!({"path": path, "parent": parent, "entries": entries.into_iter().map(|e| e.2).collect::<Vec<_>>()}))
}

#[cfg(not(target_os = "android"))]
fn dirs_home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// A phone's battery, storage and Wi-Fi, pushed when its battery changes. Warns once at 15% and
/// once when full.
#[cfg(not(target_os = "android"))]
fn on_status(f: &Feat, peer: &str, v: Value) -> R<Value> {
    if v["battery"].is_null() {
        return Err("Not supported on the PC".into());
    }
    let (b, charging) = (v["battery"].as_i64().unwrap_or(-1), v["charging"] == true);
    let prev = f.status.lock().unwrap().insert(peer.to_string(), v.clone());
    if let Some(pb) = prev.and_then(|p| p["battery"].as_i64()) {
        let name = peer_name(f, peer);
        if !charging && b <= 15 && pb > 15 {
            toast(f, &format!("{name}: battery low"), &format!("{b}% left. Plug it in soon."));
        }
        if charging && b >= 100 && pb < 100 {
            toast(f, &format!("{name} is fully charged"), "You can unplug it now.");
        }
    }
    f.emit(json!({"type": "phone_status", "peer": peer, "status": v}));
    Ok(Value::Null)
}

#[cfg(not(target_os = "android"))]
fn ring(_: &Value) -> R<Value> {
    Err("Only phones can ring".into())
}

/// Lock, sleep, restart or shut down this PC. Waits a moment so the phone hears "done" first.
#[cfg(windows)]
fn power(what: &str) -> R<Value> {
    if !matches!(what, "lock" | "sleep" | "restart" | "shutdown") {
        return Err("Unknown power action".into());
    }
    let what = what.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        power_now(&what);
    });
    Ok(Value::Null)
}

#[cfg(windows)]
fn power_now(what: &str) {
    use std::os::windows::process::CommandExt;
    // Testing: write the action to this file instead of doing it.
    if let Some(p) = std::env::var_os("BUNC_POWER_TEST") {
        let _ = std::fs::write(p, what);
        return;
    }
    unsafe {
        match what {
            "lock" => {
                let _ = windows::Win32::System::Shutdown::LockWorkStation();
            }
            "sleep" => {
                use windows::Win32::Foundation::{LPARAM, WPARAM};
                use windows::Win32::System::Power::{GetPwrCapabilities, SetSuspendState, SYSTEM_POWER_CAPABILITIES};
                use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, HWND_BROADCAST, SC_MONITORPOWER, WM_SYSCOMMAND};
                // Most laptops use Modern Standby, which can't be entered directly: turning the
                // screen off sends them to standby. Older PCs really suspend.
                let mut c = SYSTEM_POWER_CAPABILITIES::default();
                let modern = GetPwrCapabilities(&mut c) && c.AoAc;
                if modern || !SetSuspendState(false, false, false) {
                    let _ = PostMessageW(Some(HWND_BROADCAST), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2));
                }
            }
            w => {
                let flag = if w == "restart" { "/r" } else { "/s" };
                let _ = std::process::Command::new("shutdown").args([flag, "/t", "0"]).creation_flags(0x0800_0000).spawn();
            }
        }
    }
}

/// This PC's network adapter addresses, so a phone can wake it later.
#[cfg(windows)]
fn macs() -> R<Value> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("getmac").args(["/fo", "csv", "/nh"]).creation_flags(0x0800_0000).output();
    let out = out.map_err(|e| e.to_string())?;
    let list: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split(',').next())
        .map(|m| m.trim_matches('"').to_string())
        .filter(|m| parse_mac(m).is_some())
        .collect();
    Ok(json!(list))
}

/// Locks Windows once a chosen phone has been gone 30 s (a short Wi-Fi drop doesn't count). Only
/// after the phone was here since the last lock, so a PC that starts without the phone stays open.
#[cfg(windows)]
fn lock_watch(f: &Feat) {
    use std::time::{Duration, Instant};
    let mut armed: Vec<String> = vec![];
    let mut gone: HashMap<String, Instant> = HashMap::new();
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let ids = f.lock_leave.lock().unwrap().clone();
        let peers = f.node.peers();
        for id in ids {
            if peers.iter().any(|p| p.id == id && p.online) {
                gone.remove(&id);
                if !armed.contains(&id) {
                    armed.push(id);
                }
            } else if armed.contains(&id) && gone.entry(id.clone()).or_insert_with(Instant::now).elapsed() >= Duration::from_secs(30) {
                gone.remove(&id);
                armed.retain(|a| a != &id);
                power_now("lock");
            }
        }
    }
}

#[cfg(all(not(windows), not(target_os = "android")))]
fn power(_: &str) -> R<Value> {
    Err("Only on Windows for now".into())
}

#[cfg(all(not(windows), not(target_os = "android")))]
fn macs() -> R<Value> {
    Err("Only on Windows for now".into())
}

/// "AA:BB:CC:DD:EE:FF" or "AA-BB-...".
pub fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let b: Vec<u8> = s.split([':', '-']).map(|h| u8::from_str_radix(h, 16).ok()).collect::<Option<_>>()?;
    b.try_into().ok()
}

/// Wake-on-LAN: the magic packet (6 x FF, then the address 16 times) to every device on the Wi-Fi.
pub fn wake(macs: &[String]) -> R<()> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_broadcast(true).map_err(|e| e.to_string())?;
    let mut sent = false;
    for mac in macs.iter().filter_map(|m| parse_mac(m)) {
        let mut pkt = vec![0xFF; 6];
        for _ in 0..16 {
            pkt.extend_from_slice(&mac);
        }
        for port in [9, 7] {
            sent |= sock.send_to(&pkt, ("255.255.255.255", port)).is_ok();
        }
    }
    if sent {
        Ok(())
    } else {
        Err("This phone doesn't know the PC's network address yet. Open Power once while the PC is on.".into())
    }
}

/// Stream what the PC plays to the phone until it says stop or goes away.
#[cfg(windows)]
fn listen(f: &Feat, peer: &str, on: bool) -> R<Value> {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let stop = Arc::new(AtomicBool::new(!on));
    if let Some(old) = f.listen.lock().unwrap().replace(stop.clone()) {
        old.store(true, Relaxed);
    }
    if !on {
        return Ok(Value::Null);
    }
    let (node, peer) = (f.node.clone(), peer.to_string());
    f.emit(json!({"type": "stream", "what": "listen", "peer": &peer, "on": true}));
    std::thread::spawn(move || {
        let r = crate::winmedia::capture(stop, |pcm, rate| node.notify(&peer, json!({"op": "pcm", "r": rate, "c": 2, "d": pcm_bytes(pcm)})).is_ok());
        let _ = node.notify(&peer, json!({"op": "pcm", "end": true, "err": r.as_ref().err()}));
        crate::emit_ui(json!({"type": "stream", "what": "listen", "peer": peer, "on": false}));
    });
    Ok(Value::Null)
}

/// The phone's mic: play it on `mic_out` (a virtual cable makes it a microphone for other apps).
#[cfg(windows)]
fn mic(f: &Feat, peer: &str, v: &Value) -> R<Value> {
    use std::sync::atomic::Ordering::Relaxed;
    let mut g = f.mic.lock().unwrap();
    if v["end"] == true {
        f.mic_blocked.store(false, Relaxed);
        *g = None; // the player sees the channel close and stops
        return Ok(Value::Null);
    }
    if f.mic_blocked.load(Relaxed) {
        return Ok(Value::Null);
    }
    let pcm = pcm_samples(v["d"].as_str().unwrap_or(""))?;
    let pcm = match g.as_ref() {
        Some(tx) => match tx.send(pcm) {
            Ok(()) => return Ok(Value::Null),
            Err(e) => e.0, // player stopped (silence timeout); start a new one
        },
        None => pcm,
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(pcm);
    *g = Some(tx);
    let rate = v["r"].as_u64().unwrap_or(48_000).clamp(8_000, 96_000) as u32;
    let (dev, peer) = (f.mic_out.lock().unwrap().clone(), peer.to_string());
    f.emit(json!({"type": "stream", "what": "mic", "peer": &peer, "on": true}));
    std::thread::spawn(move || {
        let r = crate::winmedia::play(dev, rate, rx);
        crate::emit_ui(json!({"type": "stream", "what": "mic", "peer": peer, "on": false, "err": r.err()}));
    });
    Ok(Value::Null)
}

#[cfg(windows)]
fn printers() -> R<Value> {
    let l = crate::winmedia::printers()?;
    Ok(json!(l.into_iter().map(|(name, default)| json!({"name": name, "default": default})).collect::<Vec<_>>()))
}

/// A PDF from the phone's print dialog (Android renders every print job to PDF).
#[cfg(windows)]
fn print(f: &Feat, peer: &str, v: &Value) -> R<Value> {
    let printer = v["printer"].as_str().unwrap_or("");
    // Only real printers: CreateDC also takes names like "DISPLAY".
    if !crate::winmedia::printers()?.iter().any(|(n, _)| n == printer) {
        return Err(format!("Printer not found on the PC: {printer}"));
    }
    let pdf = B64.decode(v["pdf"].as_str().unwrap_or("")).map_err(|_| "Bad document")?;
    let copies = v["copies"].as_u64().unwrap_or(1).clamp(1, 99) as u32;
    let pages = crate::winmedia::print_pdf(&pdf, printer, copies, None)?;
    let s = if pages == 1 { "" } else { "s" };
    toast(f, "Printing", &format!("{pages} page{s} from {} on {printer}", peer_name(f, peer)));
    Ok(json!(pages))
}

#[cfg(all(not(windows), not(target_os = "android")))]
fn listen(_: &Feat, _: &str, _: bool) -> R<Value> {
    Err("Only on Windows for now".into())
}
#[cfg(all(not(windows), not(target_os = "android")))]
fn mic(_: &Feat, _: &str, _: &Value) -> R<Value> {
    Err("Only on Windows for now".into())
}
#[cfg(all(not(windows), not(target_os = "android")))]
fn printers() -> R<Value> {
    Err("Only on Windows for now".into())
}
#[cfg(all(not(windows), not(target_os = "android")))]
fn print(_: &Feat, _: &str, _: &Value) -> R<Value> {
    Err("Only on Windows for now".into())
}

/// PC sound arrives only on phones.
#[cfg(not(target_os = "android"))]
fn on_pcm(_: &Feat, _: &str, _: Value) -> R<Value> {
    Err(crate::TOO_OLD.into())
}

#[cfg(not(target_os = "android"))]
fn copy(text: &str) -> R<()> {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).map_err(|e| e.to_string())
}

#[cfg(not(target_os = "android"))]
fn input(f: &Feat, op: &str, v: &Value) -> R<Value> {
    use enigo::{Axis, Button, Coordinate, Direction, Keyboard, Mouse};
    let mut g = f.input.lock().unwrap();
    if g.is_none() {
        *g = Some(enigo::Enigo::new(&enigo::Settings::default()).map_err(|e| e.to_string())?);
    }
    let e = g.as_mut().unwrap();
    let n = |k: &str| v[k].as_f64().unwrap_or(0.0).round().clamp(-10_000.0, 10_000.0) as i32;
    let dir = match v["d"].as_str() {
        Some("down") => Direction::Press,
        Some("up") => Direction::Release,
        _ => Direction::Click,
    };
    // Whole phrases (voice typing, scanned codes) are pasted: see clip::paste.
    #[cfg(windows)]
    if op == "text" && v["paste"].as_bool() == Some(true) {
        let s = v["s"].as_str().unwrap_or("");
        return crate::clip::paste(s, || {
            use enigo::Key;
            let gap = || std::thread::sleep(std::time::Duration::from_millis(25));
            let r = e.key(Key::Control, Direction::Press);
            gap();
            let r = r.and_then(|_| e.key(Key::Other(0x56), Direction::Click)); // V, whatever the layout
            gap();
            let _ = e.key(Key::Control, Direction::Release); // always release
            r.map_err(|e| e.to_string())
        })
        .map(|_| Value::Null);
    }
    let r = match op {
        "mv" => e.move_mouse(n("x"), n("y"), Coordinate::Rel),
        "scroll" => e.scroll(n("y"), Axis::Vertical).and_then(|_| match n("x") {
            0 => Ok(()),
            x => e.scroll(x, Axis::Horizontal),
        }),
        "btn" => {
            let b = match v["b"].as_str() {
                Some("right") => Button::Right,
                Some("middle") => Button::Middle,
                _ => Button::Left,
            };
            e.button(b, dir)
        }
        "key" => e.key(key(v["k"].as_str().unwrap_or("")).ok_or("Unknown key")?, dir),
        "combo" => {
            let keys = combo(v["keys"].as_str().unwrap_or("")).ok_or("Unknown key combination")?;
            let (last, mods) = keys.split_last().ok_or("Empty key combination")?;
            let mut r = Ok(());
            for k in mods {
                r = r.and(e.key(*k, Direction::Press));
            }
            r = r.and(e.key(*last, Direction::Click));
            for k in mods.iter().rev() {
                let _ = e.key(*k, Direction::Release); // always release, even after an error
            }
            r
        }
        "text" => e.text(v["s"].as_str().unwrap_or("")),
        // A real mouse move (apps that draw see it like a mouse), to a spot of the screen.
        #[cfg(windows)]
        "to" => {
            let (x, y) = crate::screen::spot(v)?;
            e.move_mouse(x, y, Coordinate::Abs)
        }
        _ => return Err("Unknown input".into()),
    };
    r.map(|_| Value::Null).map_err(|e| e.to_string())
}

/// "ctrl+shift+esc" -> keys. Single characters type themselves ("ctrl+c").
#[cfg(not(target_os = "android"))]
fn combo(s: &str) -> Option<Vec<enigo::Key>> {
    s.split('+').map(|k| key(k.trim())).collect::<Option<Vec<_>>>().filter(|v| !v.is_empty())
}

#[cfg(not(target_os = "android"))]
fn key(name: &str) -> Option<enigo::Key> {
    use enigo::Key as K;
    let low = name.to_ascii_lowercase();
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(K::Unicode(c.to_lowercase().next().unwrap_or(c)));
    }
    if let Some(n) = low.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return [K::F1, K::F2, K::F3, K::F4, K::F5, K::F6, K::F7, K::F8, K::F9, K::F10, K::F11, K::F12].get(n.checked_sub(1)? as usize).copied();
    }
    Some(match low.as_str() {
        "ctrl" | "control" => K::Control,
        "shift" => K::Shift,
        "alt" => K::Alt,
        "win" | "meta" | "super" | "cmd" => K::Meta,
        "esc" | "escape" => K::Escape,
        "enter" | "return" => K::Return,
        "tab" => K::Tab,
        "space" => K::Space,
        "backspace" => K::Backspace,
        "delete" | "del" => K::Delete,
        "up" => K::UpArrow,
        "down" => K::DownArrow,
        "left" => K::LeftArrow,
        "right" => K::RightArrow,
        "home" => K::Home,
        "end" => K::End,
        "pageup" => K::PageUp,
        "pagedown" => K::PageDown,
        "volup" => K::VolumeUp,
        "voldown" => K::VolumeDown,
        "mute" => K::VolumeMute,
        "play" => K::MediaPlayPause,
        "next" => K::MediaNextTrack,
        "prev" => K::MediaPrevTrack,
        _ => return None,
    })
}

/// What's playing on the PC (Windows media controls), or null.
#[cfg(windows)]
fn media_now() -> R<Value> {
    use windows::Media::Control::*;
    let r = (|| -> windows::core::Result<Value> {
        let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
        let Ok(s) = mgr.GetCurrentSession() else { return Ok(Value::Null) };
        let p = s.TryGetMediaPropertiesAsync()?.join()?;
        let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        Ok(json!({
            "title": p.Title()?.to_string(),
            "artist": p.Artist()?.to_string(),
            "app": app_name(&s.SourceAppUserModelId()?.to_string()),
            "playing": playing,
        }))
    })();
    r.map_err(|e| e.message())
}

#[cfg(all(not(windows), not(target_os = "android")))]
fn media_now() -> R<Value> {
    Ok(Value::Null)
}

/// "Spotify.exe" -> "Spotify", "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic" -> "ZuneMusic".
#[cfg_attr(not(windows), allow(dead_code))]
fn app_name(id: &str) -> String {
    let s = id.split('!').next().unwrap_or(id).split('_').next().unwrap_or(id);
    let s = s.strip_suffix(".exe").or_else(|| s.strip_suffix(".EXE")).unwrap_or(s);
    s.rsplit('.').next().unwrap_or(s).to_string()
}

#[cfg(not(target_os = "android"))]
fn on_notif(f: &Feat, peer: &str, mut v: Value) -> R<()> {
    let pkg = v["pkg"].as_str().unwrap_or("");
    let mode = f.modes.lock().unwrap().get(pkg).cloned();
    if mode.as_deref() == Some("hide") {
        return Ok(());
    }
    let (title, text) = (v["title"].as_str().unwrap_or(""), v["text"].as_str().unwrap_or(""));
    let code = otp(&format!("{title}\n{text}"));
    if let Some(c) = code.clone().filter(|c| copy(c).is_ok()) {
        // A code left on the clipboard is a code anyone can paste later: clear it after 2 minutes,
        // unless something else was copied since.
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(120));
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if cb.get_text().is_ok_and(|t| t == c) {
                    let _ = cb.clear();
                }
            }
        });
    }
    let app = v["app"].as_str().unwrap_or("Phone");
    let head = if title.is_empty() { app.to_string() } else { format!("{app}: {title}") };
    let body = match &code {
        Some(c) => format!("Code {c} copied\n{text}"),
        None => text.to_string(),
    };
    if mode.is_none() {
        toast(f, &head, &body);
    }
    v["type"] = json!("notif");
    v["peer"] = json!(peer);
    v["code"] = json!(code);
    f.emit(v);
    Ok(())
}

/// One-time code in a notification: a 4-8 digit number standing alone, in a message that talks
/// about a code. Skips amounts ("1,234.50"), longer numbers (phones, orders) and IDs ("AB1234").
// ponytail: keyword list is English-only; add words as users report misses.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn otp(s: &str) -> Option<String> {
    let low = s.to_lowercase();
    const WORDS: &[&str] = &["code", "otp", "verif", "passcode", "one-time", "one time", "2fa", "login", "sign in", "sign-in"];
    if !WORDS.iter().any(|w| low.contains(w)) {
        return None;
    }
    let b = s.as_bytes();
    let digit = |i: Option<usize>| i.and_then(|i| b.get(i)).is_some_and(|c| c.is_ascii_digit());
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let glued_before = start.checked_sub(1).map(|j| b[j]).is_some_and(|c| {
            c.is_ascii_alphanumeric() || (matches!(c, b'.' | b',') && digit(start.checked_sub(2)))
        });
        let glued_after = b.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || (matches!(c, b'.' | b',') && digit(Some(i + 1))));
        if (4..=8).contains(&(i - start)) && !glued_before && !glued_after {
            return Some(s[start..i].to_string());
        }
    }
    None
}

// ---------------------------------------------------------------- phone side

#[cfg(target_os = "android")]
fn platform(f: &Feat, peer: &str, op: &str, v: Value) -> R<Value> {
    match op {
        "control" => Ok(json!(true)),
        "media_get" | "media" | "photos" | "thumb" | "notif_reply" | "quick_get" | "torch" | "volume" | "ringer" => crate::android::call(&v),
        "photo_png" => {
            // Only the phone's media library.
            if !v["uri"].as_str().is_some_and(|u| u.starts_with("content://media/")) {
                return Err("Bad request".into());
            }
            crate::android::call(&v)
        }
        "photo_get" => {
            let ticket = v["ticket"].as_str().ok_or("Bad request")?.to_string();
            let uris: Vec<String> = serde_json::from_value(v["uris"].clone()).map_err(|e| e.to_string())?;
            // Only the phone's media library, never our own files or other apps' providers.
            if uris.is_empty() || uris.len() > 1000 || uris.iter().any(|u| !u.starts_with("content://media/")) {
                return Err("Bad request".into());
            }
            let items = uris.iter().map(|u| crate::open_content_uri(u)).collect::<R<Vec<_>>>()?;
            f.node.send_ticket(peer, items, Some(ticket)).map(|job| json!(job))
        }
        _ => Err("Not supported on the phone".into()),
    }
}

#[cfg(target_os = "android")]
fn on_notif(_: &Feat, _: &str, _: Value) -> R<()> {
    Ok(())
}

/// A PC asks for this phone's battery, storage and Wi-Fi.
#[cfg(target_os = "android")]
fn on_status(_: &Feat, _: &str, _: Value) -> R<Value> {
    crate::android::call(&json!({"op": "phone_status"}))
}

#[cfg(target_os = "android")]
fn ring(v: &Value) -> R<Value> {
    crate::android::call(&json!({"op": "ring", "on": v["on"] != false}))
}

/// The PC we're listening to (its sound plays on the phone).
#[cfg(target_os = "android")]
static LISTEN: Mutex<Option<String>> = Mutex::new(None);

/// Start or stop playing `peer`'s sound on this phone.
#[cfg(target_os = "android")]
pub async fn listen_to(peer: String, on: bool) -> R<()> {
    let f = FEAT.get().ok_or("Not ready")?.clone();
    let old = std::mem::replace(&mut *LISTEN.lock().unwrap(), on.then(|| peer.clone()));
    if let Some(old) = old.filter(|o| !on || *o != peer) {
        let _ = f.node.notify(&old, json!({"op": "listen", "on": false}));
    }
    if !on {
        let _ = crate::android::call(&json!({"op": "pcm_stop"}));
        return Ok(());
    }
    let r = f.node.request(&peer, json!({"op": "listen", "on": true}), std::time::Duration::from_secs(10)).await;
    if r.is_err() {
        *LISTEN.lock().unwrap() = None;
    }
    r.map(|_| ())
}

#[cfg(not(target_os = "android"))]
pub async fn listen_to(_: String, _: bool) -> R<()> {
    Err("Only on the phone".into())
}

#[cfg(target_os = "android")]
fn on_pcm(f: &Feat, peer: &str, v: Value) -> R<Value> {
    let mut l = LISTEN.lock().unwrap();
    if l.as_deref() != Some(peer) {
        return Ok(Value::Null); // not asked for (or stopped meanwhile)
    }
    if v["end"] == true {
        *l = None;
        f.emit(json!({"type": "stream", "what": "listen", "peer": peer, "on": false, "err": v["err"]}));
        return crate::android::call(&json!({"op": "pcm_stop"}));
    }
    crate::android::call(&json!({"op": "pcm", "r": v["r"], "c": v["c"], "d": v["d"]}))
}

/// Android print service: list the printers of every PC that lets us print, then hand them over.
#[cfg(target_os = "android")]
async fn find_printers(f: Arc<Feat>) {
    let mut todo: Vec<_> = f.node.peers().into_iter().filter(|p| p.online && p.platform != "android").collect();
    // A PC that still has to allow printing asks its user; keep asking for a minute so its
    // printers show up as soon as they tap Allow (the print screen won't ask us again).
    for round in 0..20 {
        let (mut list, mut errs, mut waiting) = (Vec::new(), Vec::new(), Vec::new());
        for p in todo {
            match f.node.request(&p.id, json!({"op": "printers"}), std::time::Duration::from_secs(8)).await {
                Ok(v) => {
                    for x in v.as_array().into_iter().flatten() {
                        list.push(json!({"peer": p.id, "pc": p.name, "name": x["name"], "default": x["default"]}));
                    }
                }
                Err(e) if e.contains("permission") => {
                    errs.push(format!("Allow printing on {}, then wait a moment", p.name));
                    waiting.push(p);
                }
                Err(e) => errs.push(format!("{}: {e}", p.name)),
            }
        }
        if round > 0 {
            errs.clear(); // said once is enough
        }
        if !list.is_empty() || !errs.is_empty() {
            let _ = crate::android::call(&json!({"op": "printers", "list": list, "errs": errs}));
        }
        if waiting.is_empty() {
            return;
        }
        todo = waiting;
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
}

/// Largest document we send in one message (the frame limit is 16 MB, base64 adds a third).
#[cfg(target_os = "android")]
const MAX_PDF: u64 = 11 << 20;

#[cfg(target_os = "android")]
async fn print_job(f: Arc<Feat>, v: Value) {
    let path = v["path"].as_str().unwrap_or("").to_string();
    let r = async {
        // ponytail: one message per document, so ~11 MB max; send as a file transfer if users hit it.
        let len = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
        if len > MAX_PDF {
            return Err(format!("This document is too big to print over Wi-Fi ({} MB, max 11 MB)", len >> 20));
        }
        let pdf = std::fs::read(&path).map_err(|e| e.to_string())?;
        let peer = v["peer"].as_str().unwrap_or("");
        let req = json!({"op": "print", "printer": v["printer"], "copies": v["copies"], "pdf": B64.encode(pdf)});
        f.node.request(peer, req, std::time::Duration::from_secs(180)).await
    }
    .await;
    let _ = std::fs::remove_file(&path);
    let _ = crate::android::call(&json!({"op": "print_done", "job": v["job"], "err": r.err()}));
}

/// Called by the Android side (share sheet, notification listener).
#[cfg(target_os = "android")]
pub fn from_android(v: Value) {
    match v["op"].as_str() {
        Some("share") => {
            *SHARE.lock().unwrap() = Some(v);
            if let Some(f) = FEAT.get() {
                f.emit(json!({"type": "share"}));
            }
        }
        Some("respond") => {
            // Accept / Decline on the "wants to send you files" notification.
            if let (Some(f), Some(job)) = (FEAT.get(), v["job"].as_str().and_then(|j| j.parse::<u64>().ok())) {
                let _ = f.node.respond(v["peer"].as_str().unwrap_or(""), job, v["accept"] == true);
            }
        }
        Some("printers") => {
            if let Some(f) = FEAT.get() {
                crate::spawn(find_printers(f.clone()));
            }
        }
        Some("print") => {
            if let Some(f) = FEAT.get() {
                crate::spawn(print_job(f.clone(), v));
            }
        }
        Some("clip_send") => {
            // "Send clipboard" tile: to every connected device we share the clipboard with.
            let Some(f) = FEAT.get() else {
                let _ = crate::android::call(&json!({"op": "toast", "text": "Open Bun Connect first, then try again."}));
                return;
            };
            let mut m = v.clone();
            m["op"] = json!("clip_sync");
            let to = crate::clip::broadcast(f, &m);
            let text = match to.len() {
                0 => "Nothing sent. In Bun Connect, open your PC and turn on Share clipboard.".to_string(),
                _ => format!("Clipboard sent to {}", to.join(", ")),
            };
            let _ = crate::android::call(&json!({"op": "toast", "text": text}));
        }
        Some("status") => {
            // Battery changed: tell the PCs that are connected.
            let Some(f) = FEAT.get() else { return };
            let mut m = v.clone();
            m["op"] = json!("phone_status");
            for p in f.node.peers() {
                if p.online {
                    let _ = f.node.notify(&p.id, m.clone());
                }
            }
        }
        Some("notif") => {
            let Some(f) = FEAT.get() else { return };
            for p in f.node.peers() {
                if p.online && p.allow.iter().any(|a| a == "notifs") {
                    let _ = f.node.notify(&p.id, v.clone());
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_one_time_codes() {
        assert_eq!(otp("482913 is your verification code").as_deref(), Some("482913"));
        assert_eq!(otp("G-482913 is your Google verification code.").as_deref(), Some("482913"));
        assert_eq!(otp("Your OTP for login is 5521. Do not share.").as_deref(), Some("5521"));
        assert_eq!(otp("Rs. 1,250.00 debited. OTP 739104 for txn").as_deref(), Some("739104"));
        assert_eq!(otp("Order #12345678 has shipped"), None, "no code wording");
        assert_eq!(otp("Your code: call 9876543210"), None, "phone numbers are too long");
        assert_eq!(otp("Promo code SAVE2024 applied"), None, "glued to letters");
    }

    #[test]
    fn a_second_screen_gets_only_its_screen() {
        for op in ["display", "touch", "point", "display_off"] {
            assert_eq!(needs(op), Some("display"), "{op}");
        }
        // The PC's own screen, its mouse anywhere, keys and the rest: not with that.
        for op in ["video", "screen", "to", "mv", "btn", "key", "text", "clip", "power", "listen"] {
            assert_eq!(needs(op), Some("control"), "{op}");
        }
        assert_eq!(needs("format_c"), None);
    }

    #[test]
    fn macs_parse() {
        assert_eq!(parse_mac("8C-16-45-0A-BB-0f"), Some([0x8c, 0x16, 0x45, 0x0a, 0xbb, 0x0f]));
        assert_eq!(parse_mac("8c:16:45:0a:bb:0f"), Some([0x8c, 0x16, 0x45, 0x0a, 0xbb, 0x0f]));
        assert_eq!(parse_mac("N/A"), None);
        assert_eq!(parse_mac("8C-16-45-0A-BB"), None);
    }

    #[test]
    fn app_names() {
        assert_eq!(app_name("Spotify.exe"), "Spotify");
        assert_eq!(app_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "ZuneMusic");
        assert_eq!(app_name("chrome"), "chrome");
    }

    /// Reads what's playing (null if nothing); checks the WinRT plumbing, changes nothing.
    #[cfg(windows)]
    #[test]
    fn media_reads() {
        let v = media_now().unwrap();
        assert!(v.is_null() || v["title"].is_string(), "{v}");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn key_combos() {
        use enigo::Key as K;
        assert_eq!(combo("ctrl+shift+esc"), Some(vec![K::Control, K::Shift, K::Escape]));
        assert_eq!(combo("Win+D"), Some(vec![K::Meta, K::Unicode('d')]));
        assert_eq!(combo("alt+f4"), Some(vec![K::Alt, K::F4]));
        assert_eq!(combo("ctrl+nope"), None);
        assert_eq!(combo("f13"), None);
        assert_eq!(combo(""), None);
    }
}
