#[cfg(target_os = "android")]
mod android;
#[cfg(windows)]
mod screen;
mod clip;
mod features;
mod chat;
#[cfg(windows)]
mod store;
#[cfg(windows)]
mod winmedia;
#[cfg(windows)]
mod wifi;

use bun_connect_core::{items_from_paths, Event, Nearby, Node, PeerView, SendItem, Source, WebFile, DEFAULT_PORT, DISCOVERY_PORT};
use features::Feat;
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

type R<T> = Result<T, String>;

/// Android: received files go to the shared Download folder (apps may create their own there).
const ANDROID_DOWNLOADS: &str = "/storage/emulated/0/Download/Bun Connect";

/// The running core, one per process. On Android the background service starts it before (or
/// without) any screen, so paired devices reach the phone with the app closed; a screen that
/// opens later attaches to it.
struct Core {
    node: Node,
    feat: Arc<Feat>,
}
static CORE: OnceLock<Core> = OnceLock::new();
static STARTING: Mutex<()> = Mutex::new(());
/// The app's window, once there is one: the core's events go there.
static UI: Mutex<Option<AppHandle>> = Mutex::new(None);

pub(crate) fn ui() -> Option<AppHandle> {
    UI.lock().unwrap().clone()
}

pub(crate) fn emit_ui<S: Serialize + Clone>(v: S) {
    if let Some(app) = ui() {
        let _ = app.emit("bunc", v);
    }
}

fn start_core(data_dir: PathBuf, download_dir: PathBuf) -> R<&'static Core> {
    let _one_at_a_time = STARTING.lock().unwrap();
    if let Some(c) = CORE.get() {
        return Ok(c);
    }
    let node = Node::new(&data_dir, download_dir, device_name(), Arc::new(on_event)).map_err(|e| e.to_string())?;
    let n = node.clone();
    tauri::async_runtime::block_on(async move {
        let port = n.start(DEFAULT_PORT).await;
        n.listen_discovery(DISCOVERY_PORT).await;
        port
    })
    .map_err(|e| e.to_string())?;
    if let Err(e) = chat::open(&data_dir) {
        eprintln!("chat history: {e}");
    }
    let feat = features::init(node.clone(), data_dir);
    let _ = CORE.set(Core { node, feat });
    Ok(CORE.get().expect("just set"))
}

/// Everything the core reports goes to the window; incoming files also reach the user when no
/// window shows them.
fn on_event(e: Event) {
    if let Event::Transfer(t) = &e {
        if t.incoming {
            offer_alert(t);
        }
        #[cfg(target_os = "android")]
        stay_awake(t);
    }
    emit_ui(e);
}

/// Phone: while files move either way, keep the CPU awake and Wi-Fi out of power save (Bunc.kt
/// `busy`). Repeated every minute while busy: the locks let go by themselves 3 minutes after the
/// last call, in case an end is ever missed.
#[cfg(target_os = "android")]
fn stay_awake(t: &bun_connect_core::TransferView) {
    use std::time::Instant;
    // (peer, job, incoming) of running transfers; when "on" was last sent (None = locks off).
    static BUSY: Mutex<(Vec<(String, u64, bool)>, Option<Instant>)> = Mutex::new((Vec::new(), None));
    let mut b = BUSY.lock().unwrap(); // held across the call so on/off can't arrive out of order
    let key = (t.peer.clone(), t.job, t.incoming);
    b.0.retain(|k| *k != key);
    if t.state == bun_connect_core::TState::Active {
        b.0.push(key);
    }
    let on = !b.0.is_empty();
    let due = match b.1 {
        None => on,
        Some(at) => !on || at.elapsed() >= Duration::from_secs(60),
    };
    if due {
        b.1 = on.then(Instant::now);
        let _ = android::call(&serde_json::json!({"op": "busy", "on": on}));
    }
}

/// Files offered while nobody is looking: the PC brings its window back; the phone shows a
/// notification with Accept / Decline, and "Received" when done (Kotlin skips both while the
/// app is on screen).
fn offer_alert(t: &bun_connect_core::TransferView) {
    use bun_connect_core::TState;
    #[cfg(desktop)]
    if t.state == TState::Offered {
        if let Some(w) = ui().and_then(|a| a.get_webview_window("main")) {
            if !w.is_visible().unwrap_or(true) || w.is_minimized().unwrap_or(false) {
                let _ = w.unminimize();
                let _ = w.show();
            }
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
        let v = serde_json::json!({"op": op, "job": t.job.to_string(), "peer": t.peer, "name": t.peer_name, "label": t.label, "count": t.count, "total": t.total, "dir": t.dir});
        let _ = android::call(&v);
    }
    #[cfg(not(any(desktop, target_os = "android")))]
    let _ = t;
}

#[derive(Serialize)]
struct Info {
    id: String,
    name: String,
    platform: &'static str,
    port: u16,
    download_dir: String,
}

#[derive(Serialize)]
struct PairCode {
    uri: String,
    svg: String,
    /// The 6 digits to type on the other device ("482 913").
    code: String,
}

fn device_name() -> String {
    if cfg!(target_os = "android") {
        return "Android phone".into();
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Bun device".into())
}

fn default_download_dir(app: &tauri::App) -> PathBuf {
    if cfg!(target_os = "android") {
        return PathBuf::from(ANDROID_DOWNLOADS);
    }
    let p = app.path();
    p.download_dir().or_else(|_| p.home_dir()).unwrap_or_default().join("Bun Connect")
}

#[tauri::command]
fn info(node: State<Node>) -> Info {
    Info {
        id: node.id().into(),
        name: node.name().into(),
        platform: std::env::consts::OS,
        port: node.port(),
        download_dir: node.download_dir().to_string_lossy().into_owned(),
    }
}

/// New one-time pairing code + its QR as SVG.
#[tauri::command]
fn pair_code(node: State<Node>) -> R<PairCode> {
    let code = node.pairing_code();
    if code.hosts.is_empty() {
        return Err("Connect this device to Wi-Fi (or a hotspot) first.".into());
    }
    let uri = code.to_uri();
    let digits = format!("{} {}", &code.token[..3], &code.token[3..]);
    Ok(PairCode { svg: qr_svg(&uri)?, uri, code: digits })
}

/// Pair by typing the 6-digit code another device on this Wi-Fi shows.
#[tauri::command]
async fn pair_with_code(node: State<'_, Node>, code: String) -> R<PeerView> {
    node.pair_with_code(&code, DISCOVERY_PORT).await
}

/// QR (SVG) for any text, e.g. the phone app's download link.
#[tauri::command]
fn qr(text: String) -> R<String> {
    qr_svg(&text)
}

fn qr_svg(s: &str) -> R<String> {
    Ok(qrcode::QrCode::new(s)
        .map_err(|e| e.to_string())?
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(256, 256)
        .quiet_zone(true)
        .build())
}

#[tauri::command]
async fn pair_with(node: State<'_, Node>, code: String) -> R<PeerView> {
    node.pair(&code).await
}

/// Bun Connect devices on this Wi-Fi.
#[tauri::command]
async fn nearby(node: State<'_, Node>) -> R<Vec<Nearby>> {
    node.nearby(DISCOVERY_PORT, Duration::from_millis(1200)).await.map_err(|e| e.to_string())
}

/// Pair without a QR code: waits until the other device's user allows it.
#[tauri::command]
async fn pair_nearby(node: State<'_, Node>, device: Nearby) -> R<PeerView> {
    node.pair_nearby(&device).await
}

/// The code both screens show while pairing with `id`.
#[tauri::command]
fn confirm_code(node: State<Node>, id: String) -> String {
    bun_connect_core::confirm_code(node.id(), &id)
}

#[tauri::command]
fn answer_pair(node: State<Node>, id: String, accept: bool) {
    node.answer_pair(&id, accept)
}

/// Phone: play a PC's sound here (or stop).
#[tauri::command]
async fn listen(peer: String, on: bool) -> R<()> {
    features::listen_to(peer, on).await
}

#[derive(Serialize)]
struct Outputs {
    list: Vec<(String, String)>,
    selected: Option<String>,
}

/// PC: sound outputs the phone's mic can play into.
#[tauri::command]
async fn audio_outputs(feat: State<'_, Arc<Feat>>) -> R<Outputs> {
    #[cfg(windows)]
    {
        let list = tauri::async_runtime::spawn_blocking(winmedia::outputs).await.map_err(|e| e.to_string())??;
        Ok(Outputs { list, selected: feat.mic_out.lock().unwrap().clone() })
    }
    #[cfg(not(windows))]
    {
        let _ = feat;
        Err("Only on Windows for now".into())
    }
}

#[tauri::command]
fn set_mic_out(feat: State<Arc<Feat>>, id: Option<String>) {
    #[cfg(windows)]
    feat.set_mic_out(id);
    #[cfg(not(windows))]
    let _ = (feat, id);
}

#[tauri::command]
fn stop_streams(feat: State<Arc<Feat>>) {
    feat.stop_streams()
}

#[tauri::command]
fn peers(node: State<Node>) -> Vec<PeerView> {
    node.peers()
}

#[tauri::command]
fn forget(node: State<Node>, id: String) {
    node.forget(&id)
}

#[tauri::command]
fn set_auto_accept(node: State<Node>, id: String, on: bool) {
    node.set_auto_accept(&id, on)
}

/// Send files/folders (desktop paths) or Android `content://` URIs to a peer.
#[tauri::command]
async fn send(node: State<'_, Node>, peer: String, paths: Vec<String>) -> R<u64> {
    let items = tauri::async_runtime::spawn_blocking(move || collect_items(paths))
        .await
        .map_err(|e| e.to_string())??;
    node.send(&peer, items)
}

#[tauri::command]
fn respond(node: State<Node>, peer: String, job: u64, accept: bool) -> R<()> {
    node.respond(&peer, job, accept)
}

#[tauri::command]
fn cancel(node: State<Node>, peer: String, job: u64) -> R<()> {
    node.cancel(&peer, job)
}

/// Rename this device (shown on paired devices).
#[tauri::command]
fn set_name(node: State<Node>, name: String) -> R<()> {
    node.set_name(&name)
}

#[tauri::command]
fn set_download_dir(app: AppHandle, node: State<Node>, dir: String) -> R<()> {
    node.set_download_dir(PathBuf::from(&dir)).map_err(|e| e.to_string())?;
    allow_previews(&app, &PathBuf::from(dir));
    Ok(())
}

/// Chat shows received pictures straight from the receive folder.
fn allow_previews(app: &AppHandle, dir: &std::path::Path) {
    let _ = app.asset_protocol_scope().allow_directory(dir, true);
}

/// Put text or a picture ({img, mime}) on this device's clipboard.
#[tauri::command]
fn clip_set(v: Value) -> R<Value> {
    clip::receive(&v)
}

/// Phone: download files and folders from a PC into its folder here.
#[tauri::command]
async fn fetch_files(node: State<'_, Node>, peer: String, paths: Vec<String>) -> R<Value> {
    let ticket = node.expect_files(&peer);
    let v = serde_json::json!({"op": "file_get", "paths": paths, "ticket": ticket});
    node.request(&peer, v, Duration::from_secs(60)).await
}

/// PC: files copied in File Explorer (Ctrl+C), to paste them into a chat and send them.
#[tauri::command]
fn clip_files() -> Vec<String> {
    #[cfg(windows)]
    return clipboard_win::get_clipboard::<Vec<String>, _>(clipboard_win::formats::FileList).unwrap_or_default();
    #[cfg(not(windows))]
    Vec::new()
}

/// Write a file the app made (a scanned PDF) to the cache and give its path, to send it.
#[tauri::command]
fn save_temp(app: AppHandle, name: String, data: String) -> R<String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    let name = std::path::Path::new(&name).file_name().ok_or("Bad name")?.to_owned();
    let dir = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("made");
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

/// PC, no shared Wi-Fi: `list` phones showing it nearby, `join` one's network, `leave` it, or
/// (no `op`) which one this PC joined.
#[tauri::command]
async fn pc_direct(op: Option<String>, ssid: Option<String>) -> R<Value> {
    #[cfg(windows)]
    return tauri::async_runtime::spawn_blocking(move || {
        match op.as_deref() {
            Some("list") => return Ok(serde_json::json!(wifi::phones())),
            Some("join") => wifi::join(ssid.as_deref().unwrap_or(""))?,
            Some("leave") => wifi::leave()?,
            _ => {}
        }
        Ok(serde_json::json!(wifi::joined()))
    })
    .await
    .map_err(|e| e.to_string())?;
    #[cfg(not(windows))]
    {
        let _ = (op, ssid);
        Err("Only on Windows".into())
    }
}

/// PC: drag files out of the app into any other (Explorer, a mail, a browser's upload box), the
/// way Explorer itself does. Returns once they're dropped or the drag is cancelled. A plain
/// command runs on the main thread, which OLE drag and drop needs.
#[tauri::command]
fn drag_out(paths: Vec<String>) -> R<()> {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::System::Com::IDataObject;
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, IDropSource};
        use windows::Win32::UI::Shell::{BHID_DataObject, Common::ITEMIDLIST, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName};
        let mut ids: Vec<*const ITEMIDLIST> = Vec::new();
        let made = (|| {
            for p in &paths {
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
    #[cfg(not(windows))]
    {
        let _ = paths;
        Err("Not supported here".into())
    }
}

/// History: show a file. PC: File Explorer opens with it selected. Phone: it opens in its usual app.
#[tauri::command]
async fn show_file(app: AppHandle, path: String) -> R<()> {
    if !std::path::Path::new(&path).exists() {
        return Err("It's no longer there: it was moved or deleted".into());
    }
    #[cfg(desktop)]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener().reveal_item_in_dir(&path).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "android")]
    {
        let _ = app;
        tauri::async_runtime::spawn_blocking(move || android::call(&serde_json::json!({ "op": "open_file", "path": path })))
            .await
            .map_err(|e| e.to_string())?
            .map(|_| ())
    }
}

/// Open a file with its usual app.
#[tauri::command]
fn open_file(app: AppHandle, path: String) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_path(path, None::<&str>).map_err(|e| e.to_string())
}

/// Open the website (optionally at a #section) in the default browser. Only this site, so the page can't open anything else.
#[tauri::command]
fn open_site(app: AppHandle, section: Option<String>) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    let s = section.unwrap_or_default();
    if !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("Bad section".into());
    }
    let url = format!("https://riteshintro.github.io/BunConnect/{}", if s.is_empty() { s } else { format!("#{s}") });
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

/// Real names of picked files; PC: lets chat preview them too.
#[tauri::command]
fn item_names(app: AppHandle, paths: Vec<String>) -> R<Vec<String>> {
    for p in paths.iter().filter(|p| !p.starts_with("content://")) {
        let _ = app.asset_protocol_scope().allow_file(p);
    }
    Ok(paths
        .iter()
        .map(|p| match p.starts_with("content://") {
            true => open_content_uri(p).map(|i| i.path).unwrap_or_else(|_| name_from_uri(p)),
            false => std::path::Path::new(p).file_name().map_or(p.clone(), |n| n.to_string_lossy().into_owned()),
        })
        .collect())
}

/// Open the receive folder in the file manager (desktop): one device's folder, or all of them.
#[tauri::command]
fn open_downloads(app: AppHandle, node: State<Node>, device: Option<String>) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    let dir = match device {
        Some(d) => node.device_dir(&d),
        None => node.download_dir(),
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_allow(node: State<Node>, id: String, what: String, on: bool) {
    node.set_allow(&id, &what, on)
}

/// Fire-and-forget feature message (remote input).
#[tauri::command]
fn ext_send(node: State<Node>, peer: String, v: Value) -> R<()> {
    node.notify(&peer, v)
}

#[tauri::command]
async fn ext_request(node: State<'_, Node>, peer: String, v: Value) -> R<Value> {
    node.request(&peer, v, Duration::from_secs(20)).await
}

/// Ask a phone to send these photos; they arrive without an accept prompt.
#[tauri::command]
async fn fetch_photos(node: State<'_, Node>, peer: String, uris: Vec<String>) -> R<Value> {
    let ticket = node.expect_files(&peer);
    let v = serde_json::json!({"op": "photo_get", "uris": uris, "ticket": ticket});
    node.request(&peer, v, Duration::from_secs(60)).await
}

/// What another Android app shared to us, once.
#[tauri::command]
fn take_share() -> Option<Value> {
    features::SHARE.lock().unwrap().take()
}

/// PC: files picked with "Send with Bun Connect" in Explorer, waiting for a device.
static SEND_PICK: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[tauri::command]
fn take_send_pick() -> Vec<String> {
    std::mem::take(&mut *SEND_PICK.lock().unwrap())
}

#[tauri::command]
fn notif_modes(feat: State<Arc<Feat>>) -> std::collections::HashMap<String, String> {
    feat.modes.lock().unwrap().clone()
}

#[tauri::command]
fn set_notif_mode(feat: State<Arc<Feat>>, pkg: String, mode: String) {
    feat.set_mode(&pkg, &mode)
}

/// Phone: wake a sleeping PC (Wake-on-LAN).
#[tauri::command]
fn wake(macs: Vec<String>) -> R<()> {
    features::wake(&macs)
}

/// PC: lock Windows when this phone leaves. `on` left out: just read it.
#[tauri::command]
fn lock_on_leave(feat: State<Arc<Feat>>, peer: String, on: Option<bool>) -> bool {
    if let Some(on) = on {
        feat.set_lock_leave(&peer, on);
    }
    feat.lock_leave.lock().unwrap().contains(&peer)
}

/// Phone-only helpers in Kotlin (permissions, settings screens, background service).
#[tauri::command]
async fn android(v: Value) -> R<Value> {
    #[cfg(target_os = "android")]
    return tauri::async_runtime::spawn_blocking(move || android::call(&v)).await.map_err(|e| e.to_string())?;
    #[cfg(not(target_os = "android"))]
    {
        let _ = v;
        Err("Only on Android".into())
    }
}

#[derive(Serialize)]
struct WebShare {
    urls: Vec<String>,
    svg: String,
}

/// Start the browser fallback, sharing `paths` (may be empty: receive only).
#[tauri::command]
async fn web_start(node: State<'_, Node>, paths: Vec<String>) -> R<WebShare> {
    let items = tauri::async_runtime::spawn_blocking(move || collect_items(paths))
        .await
        .map_err(|e| e.to_string())??;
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
    Ok(WebShare { svg: qr_svg(first)?, urls: info.urls })
}

#[tauri::command]
fn web_stop(node: State<Node>) {
    node.web_stop()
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

/// Open an Android `content://` file (picker, share sheet, MediaStore) through Kotlin's
/// ContentResolver, which also knows its real name, even for cloud files. Works without a screen.
#[cfg(target_os = "android")]
pub(crate) fn open_content_uri(uri: &str) -> R<SendItem> {
    use std::os::fd::FromRawFd;
    let v = android::call(&serde_json::json!({"op": "open_fd", "uri": uri})).map_err(|e| {
        if e.contains("no access") || e.contains("Permission") || e.contains("Security") {
            "Bun Connect can't read this file. Share it again from the app it's in.".to_string()
        } else {
            e
        }
    })?;
    let fd = v["fd"].as_i64().filter(|fd| *fd >= 0).ok_or("Can't open this file")? as i32;
    // SAFETY: Kotlin detached this descriptor for us; the File now owns and closes it.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    let size = v["size"].as_u64().or_else(|| file.metadata().ok().map(|m| m.len())).unwrap_or(0);
    let name = v["name"].as_str().filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| name_from_uri(uri));
    Ok(SendItem { path: name, size, source: Source::File(file) })
}

#[cfg(not(target_os = "android"))]
fn open_content_uri(_: &str) -> R<SendItem> {
    Err("content:// files are only supported on Android".into())
}

/// Fallback file name from an Android content URI:
/// `.../document/primary%3ADownload%2Freport.pdf` -> `report.pdf`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn name_from_uri(uri: &str) -> String {
    let last = uri.rsplit('/').next().unwrap_or(uri);
    let decoded = bun_connect_core::pair::pct_decode(last).unwrap_or_else(|_| last.to_string());
    let name = decoded.rsplit(['/', ':']).next().unwrap_or("");
    if name.is_empty() { "file".into() } else { name.into() }
}

/// Windows starts Bun Connect at login with this, so it opens straight into the tray.
#[cfg(desktop)]
const HIDDEN: &str = "--hidden";
/// Marker: show the window on the next start even if started hidden (after an update the user started).
#[cfg(desktop)]
const SHOW_ONCE: &str = "show-once";
/// `--send <path>`: from Explorer's right-click menu.
#[cfg(desktop)]
const SEND: &str = "--send";

/// Explorer starts us once per picked file: gather them, then ask once which device gets them.
#[cfg(desktop)]
fn send_pick(app: &AppHandle, args: &[String]) {
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    static GEN: AtomicU64 = AtomicU64::new(0);
    let Some(i) = args.iter().position(|a| a == SEND) else { return show_main(app) };
    SEND_PICK.lock().unwrap().extend(args[i + 1..].iter().cloned());
    let me = GEN.fetch_add(1, SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        if GEN.load(SeqCst) == me {
            show_main(&app);
            emit_ui(serde_json::json!({"type": "send_pick"}));
        }
    });
}

/// PC: "Send with Bun Connect" on files and folders in Explorer's right-click menu (under "Show
/// more options" on Windows 11). Written again at every start so it follows the app if it moves.
#[cfg(windows)]
fn explorer_menu_set(on: bool) -> R<()> {
    use std::os::windows::process::CommandExt;
    let reg = |args: &[&str]| {
        std::process::Command::new("reg").args(args).creation_flags(0x0800_0000).status().is_ok_and(|s| s.success())
    };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
    let command = format!("\"{exe}\" {SEND} \"%1\"");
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
fn explorer_menu_on() -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Classes\*\shell\BunConnect\command"])
        .creation_flags(0x0800_0000)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// PC: the Explorer menu entry (read, or set and read back).
#[tauri::command]
async fn explorer_menu(on: Option<bool>) -> R<bool> {
    #[cfg(windows)]
    {
        if store::packaged() {
            return Err("Not in the Microsoft Store version".into()); // its registry writes stay private
        }
        if let Some(on) = on {
            explorer_menu_set(on)?;
        }
        Ok(explorer_menu_on())
    }
    #[cfg(not(windows))]
    {
        let _ = on;
        Err("Only on Windows".into())
    }
}

/// PC: closing the window keeps Bun Connect in the tray (on by default; the user can turn it off).
#[cfg(desktop)]
static KEEP_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
#[cfg(desktop)]
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
#[cfg(desktop)]
const QUIT_ON_CLOSE: &str = "quit-on-close";

#[cfg(desktop)]
fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Tray icon (left click opens, menu has Open and Quit); first run turns on start with Windows.
#[cfg(desktop)]
fn desktop_setup(app: &tauri::App, data_dir: &std::path::Path) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri_plugin_autostart::ManagerExt;
    let open = MenuItem::with_id(app, "open", "Open Bun Connect", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Bun Connect", true, None::<&str>)?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Bun Connect")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    let _ = DATA_DIR.set(data_dir.to_path_buf());
    KEEP_RUNNING.store(!data_dir.join(QUIT_ON_CLOSE).exists(), std::sync::atomic::Ordering::Relaxed);
    if notch_load().on {
        notch_window(app.handle(), true);
    }
    // Windows' startup entry and Explorer menu belong to the installed app: a test copy (its own
    // BUNC_DATA_DIR) or a debug build would point them at itself.
    // The Store copy has its own: a startup task in its manifest, and no Explorer menu.
    #[cfg(windows)]
    let store = store::packaged();
    #[cfg(not(windows))]
    let store = false;
    let integrate = std::env::var_os("BUNC_DATA_DIR").is_none() && !cfg!(debug_assertions) && !store;
    // Devices should find the PC after a restart too: start with Windows unless the user said no,
    // and keep the entry pointing at this copy of the app.
    let marker = data_dir.join("autostart-chosen");
    let autolaunch = app.autolaunch();
    if integrate && (!marker.exists() || autolaunch.is_enabled().unwrap_or(false)) {
        let _ = autolaunch.enable();
        let _ = std::fs::write(marker, "on");
    }
    // Explorer's "Send with Bun Connect": on from the first run, kept pointing at this app.
    #[cfg(windows)]
    if integrate {
        let first = !data_dir.join("explorer-menu-chosen").exists();
        let dir = data_dir.to_path_buf();
        std::thread::spawn(move || {
            if first || explorer_menu_on() {
                let _ = explorer_menu_set(true);
            }
            let _ = std::fs::write(dir.join("explorer-menu-chosen"), "");
        });
    }
    let args: Vec<String> = std::env::args().collect();
    let show_once = std::fs::remove_file(data_dir.join(SHOW_ONCE)).is_ok();
    if args.iter().any(|a| a == SEND) {
        send_pick(app.handle(), &args);
    } else if show_once || !(args.iter().any(|a| a == HIDDEN) || at_signin()) {
        show_main(app.handle());
    }
    Ok(())
}

/// Once per run: say where the app went when its window closes.
#[cfg(desktop)]
fn tray_hint(app: &AppHandle) {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use tauri_plugin_notification::NotificationExt;
    static SHOWN: AtomicBool = AtomicBool::new(false);
    if !SHOWN.swap(true, Relaxed) {
        let _ = app
            .notification()
            .builder()
            .title("Bun Connect is still running")
            .body("Your devices can still reach this PC. Open it from the tray icon; quit from its menu.")
            .show();
    }
}

/// PC: keep running in the tray when the window closes (read, or set and read back).
#[tauri::command]
fn keep_running(on: Option<bool>) -> R<bool> {
    #[cfg(desktop)]
    {
        use std::sync::atomic::Ordering::Relaxed;
        if let (Some(on), Some(dir)) = (on, DATA_DIR.get()) {
            let marker = dir.join(QUIT_ON_CLOSE);
            if on { std::fs::remove_file(marker).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) } else { std::fs::write(marker, "") }
                .map_err(|e| e.to_string())?;
            KEEP_RUNNING.store(on, Relaxed);
        }
        Ok(KEEP_RUNNING.load(Relaxed))
    }
    #[cfg(mobile)]
    {
        let _ = on;
        Err("Only on the PC".into())
    }
}

/// PC: the notch, a small tab at the top of the screen with the phone's news and shortcuts.
/// `always`: the small pill stays on screen (else only a thin line until pointed at); `pop`: news
/// slides out for a few seconds even while it's hidden; `pos`: where along the top edge, 0 = left,
/// 0.5 = centre, 1 = right (so it can sit clear of other apps' notches).
#[derive(Serialize, serde::Deserialize, Clone)]
#[serde(default)]
struct NotchCfg {
    on: bool,
    always: bool,
    pop: bool,
    pos: f64,
}
impl Default for NotchCfg {
    fn default() -> Self {
        Self { on: false, always: false, pop: true, pos: 0.5 }
    }
}
#[cfg(desktop)]
const NOTCH: &str = "notch.json";

#[cfg(desktop)]
fn notch_load() -> NotchCfg {
    DATA_DIR.get().and_then(|d| std::fs::read(d.join(NOTCH)).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Opens or closes the notch window. It sizes itself (notch_fit) once its page loads.
#[cfg(desktop)]
fn notch_window(app: &AppHandle, on: bool) {
    match app.get_webview_window("notch") {
        Some(w) if !on => {
            let _ = w.destroy();
        }
        None if on => {
            // Built visible, already in place (see-through until the page draws): Windows only
            // takes file drops on the WebView2 windows that exist when it's built, and a hidden
            // one doesn't have them yet.
            let (w, h) = (96.0, 14.0); // the closed notch's strip (notch.tsx)
            let mut b = tauri::WebviewWindowBuilder::new(app, "notch", tauri::WebviewUrl::App("index.html".into()))
                .title("Bun Connect notch")
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .focused(false)
                .inner_size(w, h);
            if let Ok(Some(m)) = app.primary_monitor() {
                let s = m.scale_factor();
                b = b.position(notch_x(&m, w * s, notch_load().pos) as f64 / s, m.position().y as f64 / s);
            }
            let _ = b.build();
        }
        _ => {}
    }
}

/// PC: read the notch settings, or save new ones (the window opens or closes to match).
/// Async: building a window from a sync command deadlocks on Windows.
#[tauri::command]
async fn notch(app: AppHandle, cfg: Option<NotchCfg>) -> R<NotchCfg> {
    #[cfg(desktop)]
    {
        if let Some(c) = cfg {
            let dir = DATA_DIR.get().ok_or("Not ready")?;
            std::fs::write(dir.join(NOTCH), serde_json::to_vec(&c).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            notch_window(&app, c.on);
            if let Some(w) = app.get_webview_window("notch") {
                let _ = notch_place(&w, c.pos);
            }
            let _ = app.emit("notch_cfg", &c);
        }
        Ok(notch_load())
    }
    #[cfg(mobile)]
    {
        let _ = (app, cfg);
        Err("Only on the PC".into())
    }
}

/// Left edge of a notch `width` physical px wide on screen `m`, at `pos` (see NotchCfg). The
/// window keeps inside the screen as it grows, so an open notch never runs off an edge.
#[cfg(desktop)]
fn notch_x(m: &tauri::Monitor, width: f64, pos: f64) -> i32 {
    m.position().x + ((m.size().width as f64 - width).max(0.0) * pos.clamp(0.0, 1.0)).round() as i32
}

/// Move the notch window to `pos` along the top of the main screen, keeping its size.
#[cfg(desktop)]
fn notch_place(win: &tauri::WebviewWindow, pos: f64) -> R<()> {
    let e = |e: tauri::Error| e.to_string();
    let m = win.primary_monitor().map_err(e)?.ok_or("No screen")?;
    let width = win.outer_size().map_err(e)?.width as f64;
    win.set_position(tauri::PhysicalPosition::new(notch_x(&m, width, pos), m.position().y)).map_err(e)
}

/// PC: size the calling window (logical px) and pin it to the top of the main screen, where the
/// user put it (Settings → Top notch → Position).
#[tauri::command]
fn notch_fit(win: tauri::WebviewWindow, w: f64, h: f64) -> R<()> {
    #[cfg(desktop)]
    {
        let e = |e: tauri::Error| e.to_string();
        let s = win.primary_monitor().map_err(e)?.ok_or("No screen")?.scale_factor();
        win.set_size(tauri::PhysicalSize::new((w * s).round() as u32, (h * s).round() as u32)).map_err(e)?;
        notch_place(&win, notch_load().pos)?;
        if !win.is_visible().unwrap_or(true) {
            win.show().map_err(e)?;
        }
        Ok(())
    }
    #[cfg(mobile)]
    {
        let _ = (win, w, h);
        Err("Only on the PC".into())
    }
}

/// Chat history (see chat.rs): the latest messages with each device.
#[tauri::command]
fn chat_recent(limit: u32) -> R<std::collections::HashMap<String, Vec<chat::Msg>>> {
    chat::recent(limit)
}

/// A message sent from here: kept, and shown in every window.
#[tauri::command]
fn chat_add(peer: String, mut msg: chat::Msg) -> R<()> {
    msg.id = Some(chat::add(&peer, &msg)?);
    emit_ui(serde_json::json!({"type": "chat_me", "peer": peer, "msg": msg}));
    Ok(())
}

#[tauri::command]
fn chat_delete(id: i64) -> R<()> {
    chat::delete(id)?;
    emit_ui(serde_json::json!({"type": "chat_del", "id": id}));
    Ok(())
}

/// PC: move received files to the Recycle Bin (only ones in the Bun Connect folder: a sent file
/// is the user's own and stays where it is).
#[tauri::command]
fn trash_files(node: State<Node>, paths: Vec<String>) -> R<()> {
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

#[tauri::command]
fn chat_clear(peer: String) -> R<()> {
    chat::clear(&peer)?;
    emit_ui(serde_json::json!({"type": "chat_del", "peer": peer}));
    Ok(())
}

#[tauri::command]
fn chat_import(all: std::collections::HashMap<String, Vec<chat::Msg>>) -> R<()> {
    chat::import(all)
}

/// PC: bring the main window back, at one device's panel (or its chat) if `peer` is given.
#[tauri::command]
fn open_main(app: AppHandle, peer: Option<String>, chat: Option<bool>) {
    #[cfg(desktop)]
    show_main(&app);
    if let Some(p) = peer {
        emit_ui(serde_json::json!({"type": "open", "peer": p, "chat": chat.unwrap_or(false)}));
    }
    let _ = app;
}

/// Started by the Store copy's startup task at sign-in (the installer's entry passes --hidden).
#[cfg(desktop)]
fn at_signin() -> bool {
    #[cfg(windows)]
    return store::packaged() && store::started_at_signin();
    #[cfg(not(windows))]
    false
}

/// PC: start with Windows (read, or set and read back).
#[tauri::command]
fn autostart(app: AppHandle, on: Option<bool>) -> R<bool> {
    #[cfg(windows)]
    if store::packaged() {
        return store::autostart(on);
    }
    #[cfg(desktop)]
    {
        use tauri_plugin_autostart::ManagerExt;
        let m = app.autolaunch();
        if let Some(on) = on {
            if on { m.enable() } else { m.disable() }.map_err(|e| e.to_string())?;
        }
        m.is_enabled().map_err(|e| e.to_string())
    }
    #[cfg(mobile)]
    {
        let _ = (app, on);
        Err("Only on the PC".into())
    }
}

/// Updates from GitHub Releases. "check": is there a newer version? The PC also downloads it and
/// checks its signature. Returns {version, notes} or null. "install": the PC installs it and
/// restarts; the phone downloads the APK and opens Android's installer.
/// The Microsoft Store copy: updates come from the Store, so the UI hides its own.
#[tauri::command]
fn from_store() -> bool {
    #[cfg(windows)]
    return store::packaged();
    #[cfg(not(windows))]
    false
}

#[tauri::command]
async fn update(app: AppHandle, step: String) -> R<Option<Value>> {
    #[cfg(desktop)]
    {
        use tauri_plugin_updater::{Update, UpdaterExt};
        static READY: Mutex<Option<(Update, Vec<u8>)>> = Mutex::new(None);
        let e = |e: tauri_plugin_updater::Error| e.to_string();
        if step == "install" {
            let (u, bytes) = READY.lock().unwrap().take().ok_or("No update is ready")?;
            // The restart reuses this run's arguments: if it started hidden but is on screen now, show it again.
            if app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false)) {
                if let Some(d) = DATA_DIR.get() {
                    let _ = std::fs::write(d.join(SHOW_ONCE), "");
                }
            }
            u.install(bytes).map_err(e)?; // Windows: starts the installer and quits
            app.restart();
        }
        #[cfg(windows)]
        if store::packaged() {
            return Ok(None); // the Store installs updates
        }
        let mut b = app.updater_builder();
        if std::env::var_os("BUNC_UPDATE_TEST").is_some() {
            b = b.version_comparator(|_, _| true); // testing: take the latest release even if it isn't newer
        }
        let Some(u) = b.build().map_err(e)?.check().await.map_err(e)? else { return Ok(None) };
        let info = serde_json::json!({ "version": u.version, "notes": u.body });
        let bytes = u.download(|_, _| {}, || {}).await.map_err(e)?;
        *READY.lock().unwrap() = Some((u, bytes));
        Ok(Some(info))
    }
    #[cfg(target_os = "android")]
    {
        let _ = app;
        let v = tauri::async_runtime::spawn_blocking(move || android::call(&serde_json::json!({ "op": "update", "step": step })))
            .await
            .map_err(|e| e.to_string())??;
        Ok((!v.is_null()).then_some(v))
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // PC: a second launch shows the running app (it may be in the tray) instead of starting again.
    // A test copy with its own data folder (BUNC_DATA_DIR) may run beside the real one.
    #[cfg(desktop)]
    let builder = match std::env::var_os("BUNC_DATA_DIR") {
        None => builder.plugin(tauri_plugin_single_instance::init(|app, args, _| send_pick(app, &args))),
        Some(_) => builder,
    };
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![HIDDEN])))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build());
    let builder = builder.plugin(tauri_plugin_dialog::init()).plugin(tauri_plugin_opener::init());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());

    builder
        .setup(|app| {
            // BUNC_DATA_DIR lets two instances run side by side on one PC (testing).
            let data_dir = match std::env::var_os("BUNC_DATA_DIR") {
                Some(d) => PathBuf::from(d),
                None => app.path().app_data_dir()?,
            };
            let core = start_core(data_dir.clone(), default_download_dir(app))?;
            *UI.lock().unwrap() = Some(app.handle().clone());
            app.manage(core.node.clone());
            allow_previews(app.handle(), &core.node.download_dir());
            app.manage(core.feat.clone());
            #[cfg(desktop)]
            desktop_setup(app, &data_dir)?;
            Ok(())
        })
        .on_window_event(|w, e| {
            // PC: closing the window keeps Bun Connect running in the tray, so devices still reach it.
            #[cfg(desktop)]
            if let (tauri::WindowEvent::CloseRequested { api, .. }, "main") = (e, w.label()) {
                if KEEP_RUNNING.load(std::sync::atomic::Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = w.hide();
                    tray_hint(w.app_handle());
                } else {
                    w.app_handle().exit(0); // the user chose: closing quits
                }
            }
            #[cfg(mobile)]
            let _ = (w, e);
        })
        .invoke_handler(tauri::generate_handler![
            chat_recent,
            chat_add,
            chat_clear,
            chat_import,
            chat_delete,
            trash_files,
            drag_out,
            clip_files,
            info,
            update,
            from_store,
            pair_code,
            pair_with,
            pair_with_code,
            qr,
            open_site,
            peers,
            forget,
            set_auto_accept,
            send,
            respond,
            cancel,
            set_download_dir,
            set_name,
            open_downloads,
            set_allow,
            ext_send,
            ext_request,
            fetch_photos,
            take_share,
            take_send_pick,
            clip_set,
            fetch_files,
            open_file,
            show_file,
            pc_direct,
            item_names,
            save_temp,
            explorer_menu,
            notif_modes,
            set_notif_mode,
            wake,
            lock_on_leave,
            android,
            web_start,
            web_stop,
            nearby,
            pair_nearby,
            confirm_code,
            answer_pair,
            listen,
            audio_outputs,
            set_mic_out,
            stop_streams,
            autostart,
            keep_running,
            notch,
            notch_fit,
            open_main
        ])
        .build(tauri::generate_context!())
        .expect("error while running Bun Connect")
        .run(|_, e| {
            // Don't leave the PC on a phone's network (with no internet) after quitting.
            #[cfg(windows)]
            if let tauri::RunEvent::Exit = e {
                let _ = wifi::leave();
            }
            let _ = e;
        });
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn recycle_moves_a_file_away() {
        let f = std::env::temp_dir().join(format!("bunc-recycle-test-{}.txt", std::process::id()));
        std::fs::write(&f, "x").unwrap();
        super::recycle(&[f.to_string_lossy().into_owned()]).unwrap();
        assert!(!f.exists());
    }
    #[test]
    fn names_from_content_uris() {
        use super::name_from_uri;
        let doc = "content://com.android.externalstorage.documents/document/primary%3ADownload%2Freport.pdf";
        assert_eq!(name_from_uri(doc), "report.pdf");
        assert_eq!(name_from_uri("content://media/external/images/media/42"), "42");
    }

}
