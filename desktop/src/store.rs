//! Everything the windows show, kept on the UI thread: the core's events land here, and the
//! windows read it and call back. What the Tauri page kept in localStorage is in JSON files in
//! the data folder.

use crate::shell;
use gpui_kit::*;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use shell::chat::Msg as ChatMsg;

#[derive(Deserialize, Clone, Default, Debug)]
pub struct Info {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub download_dir: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub online: bool,
    pub auto_accept: bool,
    #[serde(default)]
    pub allow: Vec<String>,
    /// It no longer has this device paired (removed there or reinstalled): pair again.
    #[serde(default)]
    pub unpaired: bool,
}

impl Peer {
    pub fn phone(&self) -> bool {
        is_phone(&self.platform)
    }
}

pub fn is_phone(platform: &str) -> bool {
    platform == "android" || platform == "ios"
}

#[derive(Deserialize, Clone, Debug)]
pub struct Transfer {
    pub job: u64,
    pub peer: String,
    pub peer_name: String,
    pub incoming: bool,
    pub label: String,
    pub count: u64,
    pub total: u64,
    pub done: u64,
    pub state: String,
    pub error: Option<String>,
    pub dir: Option<String>,
    pub path: Option<String>,
    /// bytes/s, smoothed here
    #[serde(skip)]
    pub speed: f64,
}

pub fn finished(state: &str) -> bool {
    matches!(state, "done" | "failed" | "declined" | "cancelled")
}

/// A finished transfer, kept so the Files panel can show past sharing.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HistoryItem {
    pub job: u64,
    pub peer: String,
    pub peer_name: String,
    pub incoming: bool,
    pub label: String,
    pub count: u64,
    pub total: u64,
    pub state: String,
    pub error: Option<String>,
    pub dir: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Notif {
    pub peer: String,
    pub key: String,
    pub pkg: String,
    pub app: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub reply: bool,
    pub when: i64,
    /// One-time code found in it (already copied to the clipboard).
    pub code: Option<String>,
}

/// A phone's battery, storage and Wi-Fi. `wifi`: 0-4 bars, -1 when not on Wi-Fi.
#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct PhoneStatus {
    pub battery: f64,
    pub charging: bool,
    pub storage_free: f64,
    pub storage_total: f64,
    pub wifi: f64,
}

#[derive(Clone, Debug)]
pub struct PairAsk {
    pub id: String,
    pub name: String,
    pub code: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    Device,
    Files,
    Chat,
}

/// What the Tauri page kept in localStorage.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// "system", "light" or "dark".
    pub theme: String,
    /// Look for updates on GitHub on its own.
    pub auto_update: bool,
    /// Phones whose new photos are copied here: the newest one saved (seconds).
    pub backup: BTreeMap<String, i64>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { theme: "system".into(), auto_update: true, backup: BTreeMap::new() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

/// The button on an in-app toast.
#[derive(Clone)]
pub enum ToastAct {
    Reply(String),
    StopRing(String),
    Restart,
}

/// An in-app toast (sonner in the Tauri page): the main window shows it, if it is open.
#[derive(Clone)]
pub struct Toast {
    pub kind: ToastKind,
    pub title: String,
    pub text: Option<String>,
    pub act: Option<ToastAct>,
}

impl Toast {
    pub fn info(t: impl Into<String>) -> Self {
        Self { kind: ToastKind::Info, title: t.into(), text: None, act: None }
    }
    pub fn ok(t: impl Into<String>) -> Self {
        Self { kind: ToastKind::Success, ..Self::info(t) }
    }
    pub fn err(t: impl Into<String>) -> Self {
        Self { kind: ToastKind::Error, ..Self::info(t) }
    }
    pub fn text(mut self, t: impl Into<String>) -> Self {
        self.text = Some(t.into());
        self
    }
    pub fn act(mut self, a: ToastAct) -> Self {
        self.act = Some(a);
        self
    }
}

/// News for the notch: it pops out for these.
pub enum StoreEvent {
    Chat { peer: String, text: String },
    Notif(Notif),
    Transfer(Transfer),
}

struct Rate {
    state: String,
    done: u64,
    at: Instant,
    speed: f64,
}

pub struct Store {
    data_dir: PathBuf,
    pub info: Option<Info>,
    pub peers: Vec<Peer>,
    /// Newest first.
    pub transfers: Vec<Transfer>,
    rates: HashMap<u64, Rate>,
    pub history: Vec<HistoryItem>,
    pub notifs: Vec<Notif>,
    pub modes: BTreeMap<String, String>,
    pub status: HashMap<String, PhoneStatus>,
    pub lock_leave: HashMap<String, bool>,
    pub asks: Vec<(String, String)>,
    pub pair_asks: Vec<PairAsk>,
    pub chats: HashMap<String, Vec<ChatMsg>>,
    pub unread: HashMap<String, u32>,
    /// Picked in Explorer, waiting for a device.
    pub send_pick: Vec<String>,
    /// A phone playing this PC's sound / a phone's mic playing here.
    pub listen: Option<String>,
    pub mic: Option<String>,
    /// The device that is this PC's second screen now.
    pub second: Option<String>,
    /// The second screen needs its driver first: say so.
    pub second_setup: bool,
    /// PCs that want this one as their second screen: waiting for a yes.
    pub second_asks: Vec<String>,
    /// A phone's camera, full window, and frames the window must let go of.
    pub cam: Option<(String, Arc<RenderImage>)>,
    pub cam_old: Vec<Arc<RenderImage>>,
    cam_hidden: Option<String>,
    /// Bumps when a camera stops: a frame still decoding then belongs to a stream that ended.
    cam_gen: u64,
    pub selected: Option<String>,
    pub panel: Panel,
    pub prefs: Prefs,
    /// A downloaded update, ready to install.
    pub update: Option<crate::jobs::Ready>,
    pub toasts: Vec<Toast>,
    online_phones: Vec<String>,
    /// Sound outputs the phone's mic can play on, and the one picked ("" = default).
    pub outputs: Option<(Vec<(String, String)>, String)>,
    pub notch: crate::notch::Cfg,
}

impl EventEmitter<StoreEvent> for Store {}

const HISTORY: &str = "history.json";
const NOTIFS: &str = "notifs.json";
const PREFS: &str = "prefs.json";
const KEEP_HISTORY: usize = 500;
const KEEP_NOTIFS: usize = 300;
/// Messages kept per device in the windows (the core keeps them all).
pub const SHOWN: usize = 500;

fn load<T: DeserializeOwned + Default>(dir: &Path, name: &str) -> T {
    std::fs::read(dir.join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save<T: Serialize>(dir: &Path, name: &str, v: &T) {
    if let Ok(b) = serde_json::to_vec(v) {
        if let Err(e) = std::fs::write(dir.join(name), b) {
            eprintln!("{name}: {e}");
        }
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Store {
    pub fn new(data_dir: PathBuf, cx: &mut Context<Self>) -> Self {
        let notch = crate::notch::load_cfg(&data_dir);
        let s = Self {
            history: load(&data_dir, HISTORY),
            notifs: load(&data_dir, NOTIFS),
            prefs: load(&data_dir, PREFS),
            data_dir,
            info: None,
            peers: vec![],
            transfers: vec![],
            rates: HashMap::new(),
            modes: BTreeMap::new(),
            status: HashMap::new(),
            lock_leave: HashMap::new(),
            asks: vec![],
            pair_asks: vec![],
            chats: HashMap::new(),
            unread: HashMap::new(),
            send_pick: vec![],
            listen: None,
            mic: None,
            second: None,
            second_setup: false,
            second_asks: vec![],
            cam: None,
            cam_old: vec![],
            cam_hidden: None,
            cam_gen: 0,
            selected: None,
            panel: Panel::Device,
            update: None,
            toasts: vec![],
            online_phones: vec![],
            outputs: None,
            notch,
        };
        cx.spawn(async move |this, cx| {
            let info = shell::get::<Info>("info", json!({})).await;
            let peers = shell::get::<Vec<Peer>>("peers", json!({})).await;
            let modes = shell::get::<BTreeMap<String, String>>("notif_modes", json!({})).await;
            let chats = shell::get::<HashMap<String, Vec<ChatMsg>>>("chat_recent", json!({"limit": SHOWN})).await;
            let pick = shell::get::<Vec<String>>("take_send_pick", json!({})).await;
            let _ = this.update(cx, |s, cx| {
                s.info = info.ok();
                s.modes = modes.unwrap_or_default();
                match chats {
                    Ok(c) => s.chats = c,
                    Err(e) => s.toast(Toast::err(e), cx),
                }
                s.send_pick.extend(pick.unwrap_or_default());
                if let Ok(p) = peers {
                    s.set_peers(p, cx);
                }
                cx.notify();
            });
        })
        .detach();
        s
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn peer(&self, id: &str) -> Option<&Peer> {
        self.peers.iter().find(|p| p.id == id)
    }

    /// The device the main window shows: the one picked, else the first.
    pub fn sel(&self) -> Option<&Peer> {
        self.selected.as_deref().and_then(|id| self.peer(id)).or(self.peers.first())
    }

    pub fn toast(&mut self, t: Toast, cx: &mut Context<Self>) {
        // Nobody would see it: the main window is closed.
        if cx.global::<crate::Shell>().main.is_none() {
            return;
        }
        self.toasts.push(t);
        cx.notify();
    }

    pub fn save_prefs(&self) {
        save(&self.data_dir, PREFS, &self.prefs);
    }

    pub fn set_history(&mut self, mut list: Vec<HistoryItem>) {
        list.truncate(KEEP_HISTORY);
        self.history = list;
        save(&self.data_dir, HISTORY, &self.history);
    }

    pub fn set_notifs(&mut self, mut list: Vec<Notif>) {
        list.truncate(KEEP_NOTIFS);
        self.notifs = list;
        save(&self.data_dir, NOTIFS, &self.notifs);
    }

    pub fn waiting_from(&self, id: &str) -> usize {
        self.transfers.iter().filter(|t| t.incoming && t.state == "offered" && t.peer == id).count()
    }

    /// The conversation on screen: its messages arrive read.
    fn chat_on_screen(&self, cx: &App) -> Option<String> {
        let open = cx.global::<crate::Shell>().main.is_some();
        (open && self.panel == Panel::Chat).then(|| self.sel().map(|p| p.id.clone())).flatten()
    }

    pub fn open_peer(&mut self, id: &str, chat: bool, cx: &mut Context<Self>) {
        self.selected = Some(id.to_string());
        self.panel = if chat { Panel::Chat } else { Panel::Device };
        if chat {
            self.unread.insert(id.to_string(), 0);
        }
        cx.notify();
    }

    fn set_peers(&mut self, peers: Vec<Peer>, cx: &mut Context<Self>) {
        self.peers = peers;
        // Phones that just came online: their status now, and any new photos.
        let online: Vec<String> = self.peers.iter().filter(|p| p.online && p.phone()).map(|p| p.id.clone()).collect();
        let fresh: Vec<String> = online.iter().filter(|id| !self.online_phones.contains(id)).cloned().collect();
        self.online_phones = online;
        for id in fresh {
            crate::jobs::phone_status(id.clone(), cx);
            crate::jobs::backup(id, cx);
        }
    }

    pub fn online_phones(&self) -> &[String] {
        &self.online_phones
    }

    /// A core event (`{"type": ...}`, the BuncEvents of api.ts).
    pub fn on_event(&mut self, v: Value, cx: &mut Context<Self>) {
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        match v["type"].as_str().unwrap_or_default() {
            "peers" => {
                if let Ok(p) = serde_json::from_value(v["peers"].clone()) {
                    self.set_peers(p, cx);
                }
            }
            "send_pick" => {
                cx.spawn(async move |this, cx| {
                    let l: Vec<String> = shell::get("take_send_pick", json!({})).await.unwrap_or_default();
                    let _ = this.update(cx, |s, cx| {
                        s.send_pick.extend(l);
                        cx.notify();
                    });
                })
                .detach();
            }
            "ask" => {
                let a = (s("peer"), s("what"));
                if !self.asks.contains(&a) {
                    self.asks.push(a);
                }
            }
            "notif" => {
                let Ok(n) = serde_json::from_value::<Notif>(v.clone()) else { return };
                let mut list = vec![n.clone()];
                list.extend(self.notifs.iter().filter(|x| x.key != n.key).cloned());
                self.set_notifs(list);
                cx.emit(StoreEvent::Notif(n));
            }
            "phone_status" => {
                if let Ok(st) = serde_json::from_value(v["status"].clone()) {
                    self.status.insert(s("peer"), st);
                }
            }
            "open" => self.open_peer(&s("peer"), v["chat"].as_bool().unwrap_or(false), cx),
            "pair_ask" => {
                let a = PairAsk { id: s("id"), name: s("name"), code: s("code") };
                let id = a.id.clone();
                self.pair_asks.retain(|x| x.id != id);
                self.pair_asks.push(a);
                // The other device gives up after a minute; so do we.
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(60)).await;
                    let _ = this.update(cx, |s, cx| {
                        s.pair_asks.retain(|x| x.id != id);
                        cx.notify();
                    });
                })
                .detach();
            }
            "chat_del" => match v["peer"].as_str() {
                Some(peer) => {
                    self.chats.remove(peer);
                }
                None => {
                    let id = v["id"].as_i64();
                    for l in self.chats.values_mut() {
                        l.retain(|m| m.id != id);
                    }
                }
            },
            "chat_me" => {
                let peer = s("peer");
                self.unread.insert(peer.clone(), 0); // sent from here, the notch included: answered, so read
                if let Ok(m) = serde_json::from_value(v["msg"].clone()) {
                    self.add_msg(&peer, m);
                }
            }
            "chat" => {
                let peer = s("peer");
                let text = s("text");
                let files: Option<Vec<String>> = serde_json::from_value(v["files"].clone()).ok();
                let n = files.as_ref().map_or(0, Vec::len);
                let m = ChatMsg { id: v["id"].as_i64(), me: false, text: text.clone(), at: v["at"].as_i64().unwrap_or_else(now_ms), files, path: None };
                self.add_msg(&peer, m);
                if self.chat_on_screen(cx).as_deref() != Some(peer.as_str()) {
                    *self.unread.entry(peer.clone()).or_default() += 1;
                    let name = self.peer(&peer).map_or("Message".to_string(), |p| p.name.clone());
                    let desc = if text.is_empty() { format!("Sending you {n} file{}", if n == 1 { "" } else { "s" }) } else { text.clone() };
                    let desc: String = desc.chars().take(140).collect();
                    self.toast(Toast::info(name).text(desc).act(ToastAct::Reply(peer.clone())), cx);
                }
                let pop = if text.is_empty() { format!("{n} file{}", if n == 1 { "" } else { "s" }) } else { text };
                cx.emit(StoreEvent::Chat { peer, text: pop });
            }
            "stream" => {
                let (peer, on) = (s("peer"), v["on"].as_bool().unwrap_or(false));
                let mic = v["what"] == "mic";
                let slot = if mic { &mut self.mic } else { &mut self.listen };
                if on {
                    *slot = Some(peer);
                } else if slot.as_deref() == Some(peer.as_str()) {
                    *slot = None;
                }
                if let Some(e) = v["err"].as_str() {
                    self.toast(Toast::err(format!("{}: {e}", if mic { "Phone mic" } else { "PC sound" })), cx);
                }
            }
            "second_screen" => {
                self.second = v["peer"].as_str().map(String::from);
                #[cfg(windows)]
                crate::tray::second_screen(self.second.is_some());
            }
            "second_screen_setup" => self.second_setup = true,
            "display_open" => {
                let p = s("peer");
                if !self.second_asks.contains(&p) {
                    self.second_asks.push(p);
                }
            }
            "display_closed" => {
                let (p, name) = (s("peer"), self.peer(&s("peer")).map_or("the other PC".to_string(), |p| p.name.clone()));
                self.second_asks.retain(|x| *x != p);
                self.toast(Toast::info(format!("The second screen was stopped on {name}.")), cx);
            }
            "cam" => self.on_cam(s("peer"), v["d"].as_str().map(str::to_string), cx),
            "transfer" => {
                let Ok(mut t) = serde_json::from_value::<Transfer>(v.clone()) else { return };
                let now = Instant::now();
                let prev = self.rates.get(&t.job);
                let mut speed = prev.map_or(0.0, |r| r.speed);
                if let Some(r) = prev {
                    let dt = now.duration_since(r.at).as_secs_f64();
                    if t.state == "active" && dt > 0.0 {
                        let inst = t.done.saturating_sub(r.done) as f64 / dt;
                        speed = if speed > 0.0 { speed * 0.7 + inst * 0.3 } else { inst }; // smooth the jumpy instant rate
                    }
                }
                let changed = prev.is_none_or(|r| r.state != t.state);
                self.rates.insert(t.job, Rate { state: t.state.clone(), done: t.done, at: now, speed });
                t.speed = speed;
                if changed {
                    self.notify_transfer(&t, cx);
                }
                cx.emit(StoreEvent::Transfer(t.clone()));
                if finished(&t.state) {
                    // Done one way or another: from "in progress" to the history.
                    self.rates.remove(&t.job);
                    self.transfers.retain(|x| x.job != t.job);
                    if !self.history.iter().any(|h| h.job == t.job) {
                        let h = HistoryItem {
                            job: t.job,
                            peer: t.peer,
                            peer_name: t.peer_name,
                            incoming: t.incoming,
                            label: t.label,
                            count: t.count,
                            total: t.total,
                            state: t.state,
                            error: t.error,
                            dir: t.dir,
                            path: t.path,
                            at: now_ms(),
                        };
                        let mut list = vec![h];
                        list.append(&mut self.history);
                        self.set_history(list);
                    }
                } else if let Some(x) = self.transfers.iter_mut().find(|x| x.job == t.job) {
                    *x = t;
                } else {
                    self.transfers.insert(0, t);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn notify_transfer(&mut self, t: &Transfer, cx: &mut Context<Self>) {
        let who = &t.peer_name;
        let toast = match t.state.as_str() {
            "done" if t.incoming => Toast::ok(format!("Received {} from {who}", t.label)),
            "done" => Toast::ok(format!("Sent {} to {who}", t.label)),
            "failed" => Toast::err(format!("{}: {}", t.label, t.error.as_deref().unwrap_or("failed"))),
            "declined" if !t.incoming => Toast::info(format!("{who} declined {}", t.label)),
            _ => return,
        };
        self.toast(toast, cx);
    }

    pub fn add_msg(&mut self, peer: &str, m: ChatMsg) {
        let l = self.chats.entry(peer.to_string()).or_default();
        l.push(m);
        if l.len() > SHOWN {
            l.drain(..l.len() - SHOWN);
        }
    }

    /// A camera frame (base64 JPEG), decoded off the UI thread; none: that phone stopped.
    fn on_cam(&mut self, peer: String, d: Option<String>, cx: &mut Context<Self>) {
        let Some(d) = d else {
            self.cam_gen += 1;
            if self.cam_hidden.as_deref() == Some(peer.as_str()) {
                self.cam_hidden = None;
            }
            if self.cam.as_ref().is_some_and(|c| c.0 == peer) {
                self.cam_old.extend(self.cam.take().map(|c| c.1));
                cx.notify(); // else the last frame stays up until something else redraws
            }
            return;
        };
        if self.cam_hidden.as_deref() == Some(peer.as_str()) {
            return; // closed here until that phone stops and starts again
        }
        if cx.global::<crate::Shell>().main.is_none() {
            return; // nothing shows it: don't decode
        }
        let gen = self.cam_gen;
        let frame = cx.background_spawn(async move { crate::ui::decode_image(&d, false) });
        cx.spawn(async move |this, cx| {
            let Some(img) = frame.await else { return };
            let _ = this.update(cx, |s, cx| {
                if s.cam_hidden.as_deref() == Some(peer.as_str()) || s.cam_gen != gen {
                    return;
                }
                if let Some((_, old)) = s.cam.replace((peer, img)) {
                    s.cam_old.push(old);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_outputs(&mut self, cx: &mut Context<Self>) {
        self.run("audio_outputs", json!({}), cx, |s, v, cx| {
            let list: Vec<(String, String)> = serde_json::from_value(v["list"].clone()).unwrap_or_default();
            s.outputs = Some((list, v["selected"].as_str().unwrap_or_default().to_string()));
            cx.notify();
        });
    }

    pub fn refresh_info(&mut self, cx: &mut Context<Self>) {
        self.run("info", json!({}), cx, |s, v, cx| {
            s.info = serde_json::from_value(v).ok();
            cx.notify();
        });
    }

    pub fn close_cam(&mut self, cx: &mut Context<Self>) {
        if let Some((peer, img)) = self.cam.take() {
            self.cam_hidden = Some(peer);
            self.cam_old.push(img);
        }
        cx.notify();
    }

    /// Run a command; a failure shows as a toast. `then` gets the answer.
    pub fn run(&mut self, cmd: &str, args: Value, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, Value, &mut Context<Self>) + 'static) {
        let f = shell::call(cmd, args);
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |s, cx| match r {
                Ok(v) => then(s, v, cx),
                Err(e) => s.toast(Toast::err(e), cx),
            });
        })
        .detach();
    }

    /// Fire a command whose answer nobody waits for (errors still show).
    pub fn fire(&mut self, cmd: &str, args: Value, cx: &mut Context<Self>) {
        self.run(cmd, args, cx, |_, _, _| {});
    }

    pub fn send_to(&mut self, peer: &str, paths: Vec<String>, cx: &mut Context<Self>) {
        if !paths.is_empty() {
            self.fire("send", json!({"peer": peer, "paths": paths}), cx);
        }
    }

    pub fn answer(&mut self, peer: &str, job: u64, accept: bool, always: bool, cx: &mut Context<Self>) {
        let peer = peer.to_string();
        cx.spawn(async move |this, cx| {
            // shell::call starts the command at once, so only make it when it's wanted.
            if accept && always {
                let _ = shell::call("set_auto_accept", json!({"id": peer, "on": true})).await;
            }
            let r = shell::call("respond", json!({"peer": peer, "job": job, "accept": accept})).await;
            if let Err(e) = r {
                let _ = this.update(cx, |s, cx| s.toast(Toast::err(e), cx));
            }
        })
        .detach();
    }

    /// Chat: send files and show them in the conversation.
    pub fn attach(&mut self, peer: &str, paths: Vec<String>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let peer = peer.to_string();
        cx.spawn(async move |this, cx| {
            let r: Result<(), String> = async {
                let files: Vec<String> = shell::get("item_names", json!({"paths": paths})).await?;
                shell::call("send", json!({"peer": peer, "paths": paths})).await?;
                shell::call("ext_request", json!({"peer": peer, "v": {"op": "chat", "text": "", "files": files}})).await?;
                let path = (paths.len() == 1).then(|| paths[0].clone());
                let msg = ChatMsg { id: None, me: true, text: String::new(), at: now_ms(), files: Some(files), path };
                shell::call("chat_add", json!({"peer": peer, "msg": msg})).await?;
                Ok(())
            }
            .await;
            if let Err(e) = r {
                let _ = this.update(cx, |s, cx| s.toast(Toast::err(e), cx));
            }
        })
        .detach();
    }

    /// Ctrl+V in a chat box: files or a picture go as `attach` does. False for text: the box takes it.
    pub fn attach_pasted(&mut self, peer: &str, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let Some(f) = Self::pasted_files(item) else { return false };
        let peer = peer.to_string();
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |s, cx| match r {
                Ok(paths) => s.attach(&peer, paths, cx),
                Err(e) => s.toast(Toast::err(e), cx),
            });
        })
        .detach();
        true
    }

    /// Ctrl+V of files: what File Explorer copied, or a picture (a screenshot) saved as a file
    /// first. Nothing for a text paste.
    pub fn pasted_files(item: &ClipboardItem) -> Option<impl std::future::Future<Output = Result<Vec<String>, String>> + Send + 'static> {
        let mut paths = vec![];
        let mut images = vec![];
        for e in item.entries() {
            match e {
                ClipboardEntry::ExternalPaths(p) => paths.extend(p.paths().iter().map(|p| p.to_string_lossy().into_owned())),
                ClipboardEntry::Image(i) => images.push(i.clone()),
                ClipboardEntry::String(_) => {}
            }
        }
        if paths.is_empty() && images.is_empty() {
            return None;
        }
        // Local time, the way Windows names its own screenshots: "Screenshot 2026-12-14 213850".
        let stamp = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H%M%S").to_string();
        Some(async move {
            if !paths.is_empty() {
                return Ok(paths);
            }
            use base64::Engine;
            let many = images.len() > 1;
            let mut out = vec![];
            for (i, img) in images.into_iter().enumerate() {
                let png = crate::ui::to_png(&img)?;
                let name = format!("Screenshot {stamp}{}.png", if many { format!("-{}", i + 1) } else { String::new() });
                let data = base64::engine::general_purpose::STANDARD.encode(png);
                out.push(shell::get::<String>("save_temp", json!({"name": name, "data": data})).await?);
            }
            Ok(out)
        })
    }

    pub fn set_perm(&mut self, peer: &str, what: &str, on: bool, cx: &mut Context<Self>) {
        self.fire("set_allow", json!({"id": peer, "what": what, "on": on}), cx);
    }

    pub fn ensure_lock_leave(&mut self, peer: &str, cx: &mut Context<Self>) {
        if self.lock_leave.contains_key(peer) {
            return;
        }
        self.lock_leave.insert(peer.to_string(), false);
        let p = peer.to_string();
        self.run("lock_on_leave", json!({"peer": peer}), cx, move |s, v, cx| {
            s.lock_leave.insert(p, v.as_bool().unwrap_or(false));
            cx.notify();
        });
    }

    pub fn set_lock_leave(&mut self, peer: &str, on: bool, cx: &mut Context<Self>) {
        let p = peer.to_string();
        self.run("lock_on_leave", json!({"peer": peer, "on": on}), cx, move |s, v, cx| {
            s.lock_leave.insert(p, v.as_bool().unwrap_or(false));
            cx.notify();
        });
    }

    pub fn set_backup(&mut self, peer: &str, on: bool, cx: &mut Context<Self>) {
        if on {
            self.prefs.backup.insert(peer.to_string(), now_ms() / 1000);
            self.toast(Toast::info("Backup is on. On the phone, allow “Browse photos” for this PC if it asks."), cx);
        } else {
            self.prefs.backup.remove(peer);
        }
        self.save_prefs();
        cx.notify();
    }

    pub fn ring(&mut self, peer: &Peer, cx: &mut Context<Self>) {
        let (id, name) = (peer.id.clone(), peer.name.clone());
        self.run("ext_request", json!({"peer": peer.id, "v": {"op": "ring"}}), cx, move |s, _, cx| {
            s.toast(Toast::info(format!("Ringing {name} for 30 seconds")).act(ToastAct::StopRing(id)), cx);
        });
    }

    /// Make a device this PC's second screen, or stop that.
    pub fn second_screen(&mut self, peer: &str, cx: &mut Context<Self>) {
        if self.second.as_deref() == Some(peer) {
            return self.fire("second_screen_stop", json!({}), cx);
        }
        let (peer, name) = (peer.to_string(), self.peer(peer).map_or("the device".to_string(), |p| p.name.clone()));
        self.run("second_screen", json!({}), cx, move |s, v, cx| {
            if v["missing"].is_string() {
                s.second_setup = true;
                return cx.notify();
            }
            s.run("second_screen_open", json!({"peer": peer}), cx, move |s, _, cx| {
                s.toast(Toast::info(format!("Look at {name}")).text("It shows the second screen, or asks first."), cx);
            });
        });
    }

    pub fn set_modes_from_core(&mut self, cx: &mut Context<Self>) {
        self.run("notif_modes", json!({}), cx, |s, v, cx| {
            s.modes = serde_json::from_value(v).unwrap_or_default();
            cx.notify();
        });
    }

    /// Per app: no pop-ups ("silent"), hidden ("hide"), or back to normal ("show").
    pub fn set_notif_mode(&mut self, pkg: &str, mode: &str, cx: &mut Context<Self>) {
        let (pkg2, mode2) = (pkg.to_string(), mode.to_string());
        self.run("set_notif_mode", json!({"pkg": pkg, "mode": mode}), cx, move |s, _, cx| {
            if mode2 == "hide" {
                let list = s.notifs.iter().filter(|n| n.pkg != pkg2).cloned().collect();
                s.set_notifs(list);
            }
            s.set_modes_from_core(cx);
        });
    }
}
