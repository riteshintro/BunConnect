//! Bun Connect without a UI toolkit. Starts the core and answers commands by name
//! (`call("peers", json!({}))`, the names and arguments the Tauri app's page used: apps/app/src/lib/api.ts
//! on the `tauri` branch), for the GPUI desktop app and the Kotlin Android app. Core events go to the `Host`.
//!
//! The feature modules (chat, clip, features, screen, store, wifi, winmedia) came from the Tauri app.
//! A PC's second screen: second (when it's on), display (the driver's screen), touch, viewer.

#[cfg(target_os = "android")]
mod android;
pub mod chat;
mod clip;
mod features;
#[cfg(windows)]
pub mod display;
#[cfg(windows)]
pub mod screen;
#[cfg(windows)]
mod second;
#[cfg(windows)]
pub mod store;
#[cfg(windows)]
mod touch;
#[cfg(windows)]
mod viewer;
#[cfg(windows)]
mod wifi;
#[cfg(windows)]
mod winmedia;

use bun_connect_core::{items_from_paths, Event, Nearby, Node, SendItem, Source, WebFile, DEFAULT_PORT, DISCOVERY_PORT};
use features::Feat;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub type R<T> = Result<T, String>;

/// What a device answers to a message it doesn't know.
pub(crate) const TOO_OLD: &str = "Not supported by this version";

/// What the app around the shell does for it.
pub trait Host: Send + Sync + 'static {
    /// A core event: `{"type": ...}`, the `BuncEvent`s of api.ts. Comes on any thread.
    fn emit(&self, v: Value);
    /// PC: a system notification.
    fn toast(&self, _title: &str, _text: &str) {}
    /// PC: the main window has focus (alerts then stay in it).
    fn focused(&self) -> bool {
        false
    }
    /// PC: files are offered: bring the main window back if it's hidden.
    fn show_main(&self) {}
}

struct Core {
    node: Node,
    feat: Arc<Feat>,
    data_dir: PathBuf,
}

static HOST: OnceLock<Arc<dyn Host>> = OnceLock::new();
static CORE: OnceLock<Core> = OnceLock::new();
static STARTING: Mutex<()> = Mutex::new(());

/// The runtime every command and the core run on. Futures from `call` can be awaited on any
/// executor (GPUI's, Kotlin's via JNI).
pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio runtime"))
}

/// Start the core once per process (later calls return at once). `host` gets its events.
pub fn start(data_dir: PathBuf, download_dir: PathBuf, host: Arc<dyn Host>) -> R<()> {
    let _one_at_a_time = STARTING.lock().unwrap();
    if CORE.get().is_some() {
        return Ok(());
    }
    let _ = HOST.set(host);
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    let node = Node::new(&data_dir, download_dir, device_name(), Arc::new(on_event)).map_err(|e| e.to_string())?;
    #[cfg(target_os = "android")]
    node.set_video_handler(Arc::new(|peer, d| android::video(peer, &d)));
    #[cfg(windows)]
    {
        node.set_video_handler(Arc::new(viewer::on_video));
        second::init(&data_dir);
    }
    let n = node.clone();
    runtime()
        .block_on(async move {
            let port = n.start(DEFAULT_PORT).await;
            n.listen_discovery(DISCOVERY_PORT).await;
            port
        })
        .map_err(|e| e.to_string())?;
    if let Err(e) = chat::open(&data_dir) {
        eprintln!("chat history: {e}");
    }
    let feat = {
        let _rt = runtime().enter(); // features may spawn on it
        features::init(node.clone(), data_dir.clone())
    };
    let _ = CORE.set(Core { node, feat, data_dir });
    Ok(())
}

/// PC, quitting: take a second screen off, and don't leave the PC on a phone's network (with no
/// internet).
pub fn shutdown() {
    #[cfg(windows)]
    {
        second::stop();
        let _ = wifi::leave();
    }
}

/// Run a command (see module docs) on the shell's runtime.
pub fn call(cmd: impl Into<String>, args: Value) -> impl Future<Output = R<Value>> + Send + 'static {
    let cmd = cmd.into();
    let h = runtime().spawn(async move { dispatch(&cmd, args).await });
    async move { h.await.map_err(|e| e.to_string())? }
}

/// `call`, typed: `let peers: Vec<Peer> = shell::get("peers", json!({})).await?`.
pub fn get<T: DeserializeOwned + Send + 'static>(cmd: impl Into<String>, args: Value) -> impl Future<Output = R<T>> + Send + 'static {
    let f = call(cmd, args);
    async move { serde_json::from_value(f.await?).map_err(|e| e.to_string()) }
}

/// The data folder the core keeps its files in.
pub fn data_dir() -> Option<PathBuf> {
    CORE.get().map(|c| c.data_dir.clone())
}

/// A feature message nobody waits for, sent now, so in order with the ones before it (each `call`
/// runs on its own task, and two can overtake each other). The PC's remote screen uses it.
pub fn notify(peer: &str, v: Value) -> R<()> {
    CORE.get().ok_or("Not started")?.node.notify(peer, v)
}

/// Live video to a device that asked for it (screen.rs).
#[cfg(windows)]
pub(crate) fn send_video(peer: &str, d: Vec<u8>) -> R<()> {
    CORE.get().ok_or("Not started")?.node.send_video(peer, d)
}

// ---------------------------------------------------------------- what features.rs uses

pub(crate) fn emit_ui<S: Serialize>(v: S) {
    if let (Some(h), Ok(v)) = (HOST.get(), serde_json::to_value(v)) {
        h.emit(v);
    }
}

#[cfg_attr(target_os = "android", allow(dead_code))]
pub(crate) fn focused() -> bool {
    HOST.get().is_some_and(|h| h.focused())
}

#[cfg_attr(target_os = "android", allow(dead_code))]
pub(crate) fn toast(title: &str, text: &str) {
    if let Some(h) = HOST.get() {
        h.toast(title, text);
    }
}

/// Open a web link or a file with its usual app.
#[cfg(not(target_os = "android"))]
pub(crate) fn open(target: &str) -> R<()> {
    opener::open(target).map_err(|e| e.to_string())
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn spawn<F: Future<Output = ()> + Send + 'static>(f: F) {
    runtime().spawn(f);
}

// ---------------------------------------------------------------- core events

fn on_event(e: Event) {
    if let Event::Transfer(t) = &e {
        if t.incoming {
            offer_alert(t);
        }
        #[cfg(target_os = "android")]
        android::stay_awake(t);
    }
    emit_ui(e);
}

/// Files offered while nobody is looking: the PC brings its window back; the phone shows a
/// notification with Accept / Decline, and "Received" when done (Kotlin skips both while the
/// app is on screen).
fn offer_alert(t: &bun_connect_core::TransferView) {
    use bun_connect_core::TState;
    #[cfg(not(target_os = "android"))]
    if t.state == TState::Offered {
        if let Some(h) = HOST.get() {
            h.show_main();
        }
    }
    #[cfg(target_os = "android")]
    {
        static OFFERED: Mutex<Vec<u64>> = Mutex::new(Vec::new());
        let mut offered = OFFERED.lock().unwrap();
        let op = match t.state {
            TState::Offered => {
                offered.push(t.job);
                "offer"
            }
            TState::Done => {
                offered.retain(|j| *j != t.job);
                "received"
            }
            _ if offered.contains(&t.job) => {
                offered.retain(|j| *j != t.job);
                "offer_clear"
            }
            _ => return,
        };
        drop(offered);
        let v = json!({"op": op, "job": t.job.to_string(), "peer": t.peer, "name": t.peer_name, "label": t.label, "count": t.count, "total": t.total, "dir": t.dir});
        let _ = android::call(&v);
    }
}

/// The name other devices see until the user sets one: a phone's name from its own settings ("realme 9"),
/// a PC's computer name.
#[cfg(target_os = "android")]
fn device_name() -> String {
    let name = android::call(&json!({"op": "device_name"})).ok().and_then(|v| v.as_str().map(|s| s.trim().to_string()));
    name.filter(|s| !s.is_empty()).unwrap_or_else(|| "Android phone".into())
}

#[cfg(not(target_os = "android"))]
fn device_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "Bun device".into())
}

/// PC: where received files go unless the user picks another folder.
#[cfg(not(target_os = "android"))]
pub fn default_download_dir() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    home.join("Downloads").join("Bun Connect")
}

// ---------------------------------------------------------------- commands

fn core() -> R<&'static Core> {
    CORE.get().ok_or_else(|| "Bun Connect is still starting".into())
}

/// Argument `k` of a command (a missing one reads as null, so `Option`s may be left out).
fn arg<T: DeserializeOwned>(a: &Value, k: &str) -> R<T> {
    serde_json::from_value(a.get(k).cloned().unwrap_or(Value::Null)).map_err(|e| format!("{k}: {e}"))
}

fn to<T: Serialize>(v: T) -> R<Value> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

async fn dispatch(cmd: &str, a: Value) -> R<Value> {
    let c = core()?;
    let (node, feat) = (&c.node, &c.feat);
    let s = |k: &str| arg::<String>(&a, k);
    let none = Ok(Value::Null);
    match cmd {
        "info" => Ok(json!({
            "id": node.id(),
            "name": node.name(),
            "platform": std::env::consts::OS,
            "port": node.port(),
            "download_dir": node.download_dir().to_string_lossy(),
        })),
        // New one-time pairing code + its QR as SVG.
        "pair_code" => {
            let code = node.pairing_code();
            if code.hosts.is_empty() {
                return Err("Connect this device to Wi-Fi (or a hotspot) first.".into());
            }
            let uri = code.to_uri();
            let digits = format!("{} {}", &code.token[..3], &code.token[3..]);
            Ok(json!({"svg": qr_svg(&uri)?, "uri": uri, "code": digits}))
        }
        "pair_with" => to(node.pair(&s("code")?).await?),
        "pair_with_code" => to(node.pair_with_code(&s("code")?, DISCOVERY_PORT).await?),
        "qr" => Ok(json!(qr_svg(&s("text")?)?)),
        "nearby" => to(node.nearby(DISCOVERY_PORT, Duration::from_millis(1200)).await.map_err(|e| e.to_string())?),
        "pair_nearby" => to(node.pair_nearby(&arg::<Nearby>(&a, "device")?).await?),
        "confirm_code" => Ok(json!(bun_connect_core::confirm_code(node.id(), &s("id")?))),
        "answer_pair" => {
            node.answer_pair(&s("id")?, arg(&a, "accept")?);
            none
        }
        "listen" => features::listen_to(s("peer")?, arg(&a, "on")?).await.map(|_| Value::Null),
        "audio_outputs" => {
            #[cfg(windows)]
            {
                let list = blocking(winmedia::outputs).await?;
                Ok(json!({"list": list, "selected": feat.mic_out.lock().unwrap().clone()}))
            }
            #[cfg(not(windows))]
            Err("Only on Windows for now".into())
        }
        "set_mic_out" => {
            #[cfg(windows)]
            feat.set_mic_out(arg(&a, "id")?);
            none
        }
        "stop_streams" => {
            feat.stop_streams();
            none
        }
        "peers" => to(node.peers()),
        "forget" => {
            let id = s("id")?;
            node.forget(&id);
            #[cfg(windows)]
            blocking(move || Ok(second::left(&id))).await?;
            none
        }
        "set_auto_accept" => {
            node.set_auto_accept(&s("id")?, arg(&a, "on")?);
            none
        }
        // Files/folders (desktop paths) or Android content:// links.
        "send" => {
            let paths: Vec<String> = arg(&a, "paths")?;
            let items = blocking(move || collect_items(paths)).await?;
            Ok(json!(node.send(&s("peer")?, items)?))
        }
        "respond" => node.respond(&s("peer")?, arg(&a, "job")?, arg(&a, "accept")?).map(|_| Value::Null),
        "cancel" => node.cancel(&s("peer")?, arg(&a, "job")?).map(|_| Value::Null),
        "set_name" => node.set_name(&s("name")?).map(|_| Value::Null),
        "set_download_dir" => node.set_download_dir(PathBuf::from(s("dir")?)).map(|_| Value::Null).map_err(|e| e.to_string()),
        "clip_set" => clip::receive(&a["v"]),
        // Phone: download files and folders from a PC into its folder here.
        "fetch_files" => {
            let peer = s("peer")?;
            let ticket = node.expect_files(&peer);
            let v = json!({"op": "file_get", "paths": a["paths"], "ticket": ticket});
            node.request(&peer, v, Duration::from_secs(60)).await
        }
        // PC: files copied in File Explorer (Ctrl+C).
        "clip_files" => {
            #[cfg(windows)]
            return Ok(json!(clipboard_win::get_clipboard::<Vec<String>, _>(clipboard_win::formats::FileList).unwrap_or_default()));
            #[cfg(not(windows))]
            Ok(json!([]))
        }
        "save_temp" => save_temp(&c.data_dir, &s("name")?, &s("data")?).map(|p| json!(p)),
        "pc_direct" => {
            #[cfg(windows)]
            {
                let (op, ssid): (Option<String>, Option<String>) = (arg(&a, "op")?, arg(&a, "ssid")?);
                blocking(move || {
                    match op.as_deref() {
                        Some("list") => return Ok(json!(wifi::phones())),
                        Some("join") => wifi::join(ssid.as_deref().unwrap_or(""))?,
                        Some("leave") => wifi::leave()?,
                        _ => {}
                    }
                    Ok(json!(wifi::joined()))
                })
                .await
            }
            #[cfg(not(windows))]
            Err("Only on Windows".into())
        }
        "show_file" => {
            let path = s("path")?;
            if !std::path::Path::new(&path).exists() {
                return Err("It's no longer there: it was moved or deleted".into());
            }
            #[cfg(not(target_os = "android"))]
            return opener::reveal(&path).map(|_| Value::Null).map_err(|e| e.to_string());
            #[cfg(target_os = "android")]
            blocking(move || android::call(&json!({"op": "open_file", "path": path}))).await.map(|_| Value::Null)
        }
        "open_file" => {
            let path = s("path")?;
            #[cfg(not(target_os = "android"))]
            return open(&path).map(|_| Value::Null);
            #[cfg(target_os = "android")]
            blocking(move || android::call(&json!({"op": "open_file", "path": path}))).await.map(|_| Value::Null)
        }
        // The website (optionally at a #section). Only this site, so a page can't open anything else.
        "open_site" => {
            let sec: Option<String> = arg(&a, "section")?;
            let sec = sec.unwrap_or_default();
            if !sec.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err("Bad section".into());
            }
            let url = format!("https://riteshintro.github.io/BunConnect/{}", if sec.is_empty() { sec } else { format!("#{sec}") });
            #[cfg(not(target_os = "android"))]
            return open(&url).map(|_| Value::Null);
            #[cfg(target_os = "android")]
            blocking(move || android::call(&json!({"op": "open_url", "url": url}))).await.map(|_| Value::Null)
        }
        "item_names" => {
            let paths: Vec<String> = arg(&a, "paths")?;
            blocking(move || Ok(json!(paths.iter().map(|p| item_name(p)).collect::<Vec<_>>()))).await
        }
        "open_downloads" => {
            let device: Option<String> = arg(&a, "device")?;
            let dir = match device {
                Some(d) => node.device_dir(&d),
                None => node.download_dir(),
            };
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            #[cfg(not(target_os = "android"))]
            return open(&dir.to_string_lossy()).map(|_| Value::Null);
            #[cfg(target_os = "android")]
            Err("Only on the PC".into())
        }
        "set_allow" => {
            let (id, what, on) = (s("id")?, s("what")?, arg(&a, "on")?);
            node.set_allow(&id, &what, on);
            #[cfg(windows)]
            if what == "display" && !on {
                blocking(move || Ok(second::left(&id))).await?;
            }
            none
        }
        // PC: can it have a second screen (`missing`: why not), and which device is one now.
        #[cfg(windows)]
        "second_screen" => blocking(|| Ok(json!({"missing": second::missing(), "packaged": store::packaged(), "on": second::shown_for()}))).await,
        #[cfg(windows)]
        "second_screen_stop" => blocking(|| Ok(second::stop())).await.map(|_| Value::Null),
        // PC: ask a device to show this PC's extra screen. Clicked here, so it is allowed to.
        #[cfg(windows)]
        "second_screen_open" => {
            let peer = s("peer")?;
            if let Some(why) = blocking(|| Ok(second::missing())).await? {
                return Err(why.into());
            }
            let r = node.request(&peer, json!({"op": "display_open"}), Duration::from_secs(10)).await;
            r.map_err(|e| if e == TOO_OLD { "Update Bun Connect on the other device first.".into() } else { e })?;
            node.set_allow(&peer, "display", true);
            none
        }
        // PC: be that PC's second screen.
        #[cfg(windows)]
        "second_screen_view" => viewer::open(s("peer")?, s("name")?).map(|_| Value::Null),
        // Fire-and-forget feature message (remote input).
        "ext_send" => node.notify(&s("peer")?, a["v"].clone()).map(|_| Value::Null),
        "ext_request" => node.request(&s("peer")?, a["v"].clone(), Duration::from_secs(20)).await,
        // Ask a phone to send these photos; they arrive without an accept prompt.
        "fetch_photos" => {
            let peer = s("peer")?;
            let ticket = node.expect_files(&peer);
            let v = json!({"op": "photo_get", "uris": a["uris"], "ticket": ticket});
            node.request(&peer, v, Duration::from_secs(60)).await
        }
        "take_share" => Ok(features::SHARE.lock().unwrap().take().unwrap_or(Value::Null)),
        "take_send_pick" => Ok(json!(std::mem::take(&mut *SEND_PICK.lock().unwrap()))),
        "notif_modes" => to(feat.modes.lock().unwrap().clone()),
        "set_notif_mode" => {
            feat.set_mode(&s("pkg")?, &s("mode")?);
            none
        }
        "wake" => features::wake(&arg::<Vec<String>>(&a, "macs")?).map(|_| Value::Null),
        // PC: lock Windows when this phone leaves. `on` left out: just read it.
        "lock_on_leave" => {
            let peer = s("peer")?;
            if let Some(on) = arg::<Option<bool>>(&a, "on")? {
                feat.set_lock_leave(&peer, on);
            }
            Ok(json!(feat.lock_leave.lock().unwrap().contains(&peer)))
        }
        "android" => {
            #[cfg(target_os = "android")]
            {
                let v = a["v"].clone();
                blocking(move || android::call(&v)).await
            }
            #[cfg(not(target_os = "android"))]
            Err("Only on Android".into())
        }
        // The browser fallback, sharing `paths` (may be empty: receive only).
        "web_start" => {
            let paths: Vec<String> = arg(&a, "paths")?;
            let items = blocking(move || collect_items(paths)).await?;
            let files = items
                .into_iter()
                .map(|i| {
                    let file = match i.source {
                        Source::Path(p) => std::fs::File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?,
                        Source::File(f) => f,
                    };
                    Ok(WebFile { name: i.path, size: i.size, file })
                })
                .collect::<R<Vec<_>>>()?;
            let info = node.web_start(files).await.map_err(|e| e.to_string())?;
            let first = info.urls.first().ok_or("Connect this device to Wi-Fi (or a hotspot) first.")?;
            Ok(json!({"svg": qr_svg(first)?, "urls": info.urls}))
        }
        "web_stop" => {
            node.web_stop();
            none
        }
        "chat_recent" => to(chat::recent(arg(&a, "limit")?)?),
        // A message sent from here: kept, and shown in every window.
        "chat_add" => {
            let peer = s("peer")?;
            let mut msg: chat::Msg = arg(&a, "msg")?;
            msg.id = Some(chat::add(&peer, &msg)?);
            emit_ui(json!({"type": "chat_me", "peer": peer, "msg": msg}));
            none
        }
        "chat_delete" => {
            let id: i64 = arg(&a, "id")?;
            chat::delete(id)?;
            emit_ui(json!({"type": "chat_del", "id": id}));
            none
        }
        "chat_clear" => {
            let peer = s("peer")?;
            chat::clear(&peer)?;
            emit_ui(json!({"type": "chat_del", "peer": peer}));
            none
        }
        "chat_import" => chat::import(arg(&a, "all")?).map(|_| Value::Null),
        "trash_files" => trash_files(node, arg(&a, "paths")?).map(|_| Value::Null),
        "explorer_menu" => {
            #[cfg(windows)]
            {
                if store::packaged() {
                    return Err("Not in the Microsoft Store version".into()); // its registry writes stay private
                }
                if let Some(on) = arg::<Option<bool>>(&a, "on")? {
                    explorer_menu_set(on)?;
                }
                Ok(json!(explorer_menu_on()))
            }
            #[cfg(not(windows))]
            Err("Only on Windows".into())
        }
        "from_store" => {
            #[cfg(windows)]
            return Ok(json!(store::packaged()));
            #[cfg(not(windows))]
            Ok(json!(false))
        }
        _ => Err(format!("Unknown command: {cmd}")),
    }
}

/// PC: files picked with "Send with Bun Connect" in Explorer, waiting for a device.
static SEND_PICK: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// PC: Explorer's "Send with Bun Connect" gave these; the UI takes them with `take_send_pick`.
pub fn add_send_pick(paths: impl IntoIterator<Item = String>) {
    SEND_PICK.lock().unwrap().extend(paths);
}

fn qr_svg(s: &str) -> R<String> {
    Ok(qrcode::QrCode::new(s)
        .map_err(|e| e.to_string())?
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(256, 256)
        .quiet_zone(true)
        .build())
}

/// Write a file the app made (a scanned PDF) and give its path, to send it.
fn save_temp(data_dir: &std::path::Path, name: &str, data: &str) -> R<String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    let name = std::path::Path::new(name).file_name().ok_or("Bad name")?.to_owned();
    let dir = data_dir.join("made");
    // Old ones go after a day: a send reads its file only once the other device accepts.
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() > Duration::from_secs(86_400)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(name);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

fn collect_items(paths: Vec<String>) -> R<Vec<SendItem>> {
    let mut items = Vec::new();
    for p in paths {
        if p.starts_with("content://") {
            items.push(open_content_uri(&p)?);
        } else {
            items.extend(items_from_paths(&[PathBuf::from(p)]).map_err(|e| e.to_string())?);
        }
    }
    Ok(items)
}

/// A picked file's real name (Android pickers give content:// links).
fn item_name(p: &str) -> String {
    match p.starts_with("content://") {
        true => open_content_uri(p).map(|i| i.path).unwrap_or_else(|_| name_from_uri(p)),
        false => std::path::Path::new(p).file_name().map_or(p.to_string(), |n| n.to_string_lossy().into_owned()),
    }
}

#[cfg(target_os = "android")]
pub(crate) use android::open_content_uri;

#[cfg(not(target_os = "android"))]
fn open_content_uri(_: &str) -> R<SendItem> {
    Err("content:// files are only supported on Android".into())
}

/// Fallback file name from an Android content URI:
/// `.../document/primary%3ADownload%2Freport.pdf` -> `report.pdf`.
fn name_from_uri(uri: &str) -> String {
    let last = uri.rsplit('/').next().unwrap_or(uri);
    let decoded = bun_connect_core::pair::pct_decode(last).unwrap_or_else(|_| last.to_string());
    let name = decoded.rsplit(['/', ':']).next().unwrap_or("");
    if name.is_empty() {
        "file".into()
    } else {
        name.into()
    }
}

/// PC: move received files to the Recycle Bin (only ones in the Bun Connect folder: a sent file
/// is the user's own and stays where it is).
fn trash_files(node: &Node, paths: Vec<String>) -> R<()> {
    let base = node.download_dir().canonicalize().map_err(|e| e.to_string())?;
    let mut list = Vec::new();
    for p in &paths {
        match std::path::Path::new(p).canonicalize() {
            Ok(c) if c.starts_with(&base) && c != base => list.push(p.clone()),
            Ok(_) => return Err("Only files in the Bun Connect folder can be deleted here".into()),
            Err(_) => {} // already gone
        }
    }
    if list.is_empty() {
        return Ok(());
    }
    recycle(&list)
}

/// Windows: to the Recycle Bin, so a mistake can be undone there.
#[cfg(windows)]
fn recycle(list: &[String]) -> R<()> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    // A list of paths, each ending in a nul, and one more nul at the end.
    let from: Vec<u16> = list.iter().flat_map(|p| p.encode_utf16().chain([0])).chain([0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 || op.fAnyOperationsAborted.as_bool() {
        return Err(format!("Could not move it to the Recycle Bin (error {r})"));
    }
    Ok(())
}

#[cfg(not(windows))]
fn recycle(_: &[String]) -> R<()> {
    Err("Deleting files is only on the PC".into())
}

/// PC: drag files out of the app into any other (Explorer, a mail, a browser's upload box), the
/// way Explorer itself does. Call it on the UI thread (OLE drag and drop needs it); returns once
/// they're dropped or the drag is cancelled.
#[cfg(windows)]
pub fn drag_out(paths: &[String]) -> R<()> {
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::System::Com::IDataObject;
        use windows::Win32::System::Ole::{IDropSource, DROPEFFECT_COPY};
        use windows::Win32::UI::Shell::{BHID_DataObject, Common::ITEMIDLIST, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName};
        let mut ids: Vec<*const ITEMIDLIST> = Vec::new();
        let made = (|| {
            for p in paths {
                let mut id = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(p.as_str()), None, &mut id, 0, None)
                    .map_err(|_| "It's no longer there: it was moved or deleted".to_string())?;
                ids.push(id);
            }
            let items = SHCreateShellItemArrayFromIDLists(&ids).map_err(|e| e.to_string())?;
            items.BindToHandler::<_, IDataObject>(None, &BHID_DataObject).map_err(|e| e.to_string())
        })();
        for id in ids {
            ILFree(Some(id));
        }
        // No drop source of our own: the shell supplies the usual one, drag picture included.
        SHDoDragDrop(None, &made?, None::<&IDropSource>, DROPEFFECT_COPY).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// `--send <path>...`: Explorer's right-click entry starts the app with this.
pub const SEND_ARG: &str = "--send";

/// PC: "Send with Bun Connect" on files and folders in Explorer's right-click menu (under "Show
/// more options" on Windows 11). Written again at every start so it follows the app if it moves.
#[cfg(windows)]
pub fn explorer_menu_set(on: bool) -> R<()> {
    use std::os::windows::process::CommandExt;
    let reg = |args: &[&str]| std::process::Command::new("reg").args(args).creation_flags(0x0800_0000).status().is_ok_and(|s| s.success());
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
    let command = format!("\"{exe}\" {SEND_ARG} \"%1\"");
    for class in ["*", "Directory"] {
        let key = format!(r"HKCU\Software\Classes\{class}\shell\BunConnect");
        if !on {
            reg(&["delete", &key, "/f"]);
            continue;
        }
        let ok = reg(&["add", &key, "/ve", "/d", "Send with Bun Connect", "/f"])
            && reg(&["add", &key, "/v", "Icon", "/d", &exe, "/f"])
            && reg(&["add", &format!(r"{key}\command"), "/ve", "/d", &command, "/f"]);
        if !ok {
            return Err("Couldn't change the Explorer menu".into());
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn explorer_menu_on() -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Classes\*\shell\BunConnect\command"])
        .creation_flags(0x0800_0000)
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_content_uris() {
        let doc = "content://com.android.externalstorage.documents/document/primary%3ADownload%2Freport.pdf";
        assert_eq!(name_from_uri(doc), "report.pdf");
        assert_eq!(name_from_uri("content://media/external/images/media/42"), "42");
    }

    /// The commands answer like the Tauri app's: start a core in a temp folder and ask it.
    #[test]
    fn commands_answer() {
        struct Quiet;
        impl Host for Quiet {
            fn emit(&self, _: Value) {}
        }
        let dir = std::env::temp_dir().join(format!("bunc-shell-test-{}", std::process::id()));
        start(dir.join("data"), dir.join("down"), Arc::new(Quiet)).unwrap();
        let rt = runtime();
        let info = rt.block_on(call("info", json!({}))).unwrap();
        assert_eq!(info["platform"], std::env::consts::OS);
        assert!(info["id"].as_str().is_some_and(|s| !s.is_empty()));
        assert_eq!(rt.block_on(call("peers", json!({}))).unwrap(), json!([]));
        rt.block_on(call("chat_add", json!({"peer": "p1", "msg": {"me": true, "text": "hi", "at": 1}}))).unwrap();
        let recent = rt.block_on(call("chat_recent", json!({"limit": 10}))).unwrap();
        assert_eq!(recent["p1"][0]["text"], "hi");
        assert!(rt.block_on(call("nope", json!({}))).is_err());
        assert!(rt.block_on(call("set_name", json!({}))).is_err(), "missing argument");
        let _ = std::fs::remove_dir_all(dir);
    }
}
