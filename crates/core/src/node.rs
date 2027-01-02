//! A device: listens, dials, pairs, remembers trusted peers, and owns live connections.

use crate::conn::{self, Cmd};
use crate::identity::{fingerprint, Identity};
use crate::pair::{new_code, new_token, PairInfo};
use crate::proto::{read_frame, write_msg, Frame, Message};
use crate::transfer::{self, SendItem};
use crate::{lan_hosts, tls};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering::Relaxed};
use serde_json::Value;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

const TOKEN_TTL: Duration = Duration::from_secs(180);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const RECONNECT_EVERY: Duration = Duration::from_secs(10);
/// What a device answers a dialer it doesn't have paired.
const NOT_PAIRED: &str = "This device is not paired. Pair it first.";
const TICKET_TTL: Duration = Duration::from_secs(60);
pub const MAX_FILES: usize = 50_000;

pub type Emit = Arc<dyn Fn(Event) + Send + Sync>;
/// Handles app feature messages from a peer: `(peer id, message) -> reply`.
/// Fire-and-forget messages are called on the connection's task, so it must return quickly.
pub type ExtHandler = Arc<dyn Fn(&str, Value) -> Result<Value, String> + Send + Sync>;

/// Takes live video from a peer. Called on the connection's task, so it must return quickly.
pub type VideoHandler = Arc<dyn Fn(&str, Vec<u8>) + Send + Sync>;

/// A trusted device, saved in `trusted.json`.
#[derive(Clone, Serialize, Deserialize)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub addrs: Vec<String>,
    #[serde(default)]
    pub auto_accept: bool,
    /// What this device lets the peer do beyond files, e.g. "control", "photos", "notifs".
    #[serde(default)]
    pub allow: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PeerView {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub online: bool,
    pub auto_accept: bool,
    pub allow: Vec<String>,
    /// It answered that it no longer has this device paired (removed there, or reinstalled):
    /// reconnecting can't work until the two pair again.
    pub unpaired: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TState {
    Offered,
    Waiting,
    Active,
    Done,
    Failed,
    Declined,
    Cancelled,
}

#[derive(Clone, Debug, Serialize)]
pub struct TransferView {
    pub job: u64,
    pub peer: String,
    pub peer_name: String,
    pub incoming: bool,
    pub label: String,
    pub count: usize,
    pub total: u64,
    pub done: u64,
    pub state: TState,
    pub error: Option<String>,
    /// Folder the files are saved to (incoming only).
    pub dir: Option<String>,
    /// The first file on this device, to show it later: received (once saved, after any renaming)
    /// or sent (when picked from a path).
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Peers { peers: Vec<PeerView> },
    Transfer(TransferView),
    /// A nearby device wants to pair: show `code` and ask the user (`Node::answer_pair`).
    PairAsk { id: String, name: String, platform: String, code: String },
}

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    download_dir: Option<PathBuf>,
    /// Set by the user; otherwise the name the app passes in (computer name, the phone's own name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Clone)]
pub struct Node(pub(crate) Arc<Inner>);

pub(crate) struct Inner {
    id: Identity,
    fp: String,
    name: Mutex<String>,
    dir: PathBuf,
    acceptor: TlsAcceptor,
    port: AtomicU16,
    /// Port discovery answers on (0 until `listen_discovery`): also used to find moved devices.
    pub(crate) disc_port: AtomicU16,
    next_conn: AtomicU64,
    state: Mutex<State>,
    emit: Emit,
    ext: OnceLock<ExtHandler>,
    video: OnceLock<VideoHandler>,
}

pub(crate) struct State {
    trusted: Vec<Peer>,
    download_dir: PathBuf,
    token: Option<(String, Instant)>,
    /// Wrong codes typed against the current one: it is cancelled after a few.
    token_misses: u32,
    conns: HashMap<String, ConnHandle>,
    dialing: HashSet<String>,
    /// Paired devices that told us they don't have us paired anymore.
    unpaired: HashSet<String>,
    /// Our requests waiting for a reply: id -> (peer asked, answer).
    pending: HashMap<u64, (String, oneshot::Sender<Result<Value, String>>)>,
    /// Files we asked a peer for: (peer, ticket, when).
    tickets: Vec<(String, String, Instant)>,
    pub(crate) web: Option<crate::web::Session>,
    /// Pairing requests from nearby devices waiting for the user.
    pub(crate) asks: HashMap<String, crate::discover::PairAsk>,
}

struct ConnHandle {
    conn_id: u64,
    dialer: String,
    cmd: mpsc::UnboundedSender<Cmd>,
}

impl Node {
    /// `data_dir` holds identity + trusted devices + settings.
    pub fn new(data_dir: &Path, default_download_dir: PathBuf, name: String, emit: Emit) -> io::Result<Self> {
        let id = Identity::load_or_create(data_dir)?;
        let acceptor = TlsAcceptor::from(Arc::new(tls::server_config(&id).map_err(io::Error::other)?));
        let settings: Settings = read_json(&data_dir.join("settings.json")).unwrap_or_default();
        let name = settings.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or(name);
        Ok(Self(Arc::new(Inner {
            fp: id.fingerprint(),
            id,
            name: Mutex::new(name),
            dir: data_dir.to_path_buf(),
            acceptor,
            port: AtomicU16::new(0),
            disc_port: AtomicU16::new(0),
            next_conn: AtomicU64::new(1),
            state: Mutex::new(State {
                trusted: read_json(&data_dir.join("trusted.json")).unwrap_or_default(),
                download_dir: settings.download_dir.unwrap_or(default_download_dir),
                token: None,
                token_misses: 0,
                conns: HashMap::new(),
                dialing: HashSet::new(),
                unpaired: HashSet::new(),
                pending: HashMap::new(),
                tickets: Vec::new(),
                web: None,
                asks: HashMap::new(),
            }),
            emit,
            ext: OnceLock::new(),
            video: OnceLock::new(),
        })))
    }

    pub fn id(&self) -> &str {
        &self.0.fp
    }
    pub fn name(&self) -> String {
        self.0.name.lock().unwrap().clone()
    }

    /// Rename this device. Paired devices see it the next time they connect.
    // ponytail: no live push of the new name; add a message if users want it at once.
    pub fn set_name(&self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            return Err("Use 1 to 40 characters.".into());
        }
        *self.0.name.lock().unwrap() = name.to_string();
        self.update_settings(|s| s.name = Some(name.to_string()));
        Ok(())
    }

    fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let path = self.0.dir.join("settings.json");
        let mut s: Settings = read_json(&path).unwrap_or_default();
        f(&mut s);
        save_json(&path, &s);
    }
    pub fn port(&self) -> u16 {
        self.0.port.load(Relaxed)
    }

    /// Listen on `port` (falls back to a free port if taken) and start reconnecting to trusted peers.
    /// Must be called inside a tokio runtime. Returns the port actually used.
    pub async fn start(&self, port: u16) -> io::Result<u16> {
        let listener = match TcpListener::bind(("0.0.0.0", port)).await {
            Ok(l) => l,
            Err(_) if port != 0 => TcpListener::bind(("0.0.0.0", 0)).await?,
            Err(e) => return Err(e),
        };
        let port = listener.local_addr()?.port();
        self.0.port.store(port, Relaxed);

        let n = self.clone();
        tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((tcp, remote)) => {
                        let n = n.clone();
                        tokio::spawn(async move { n.accept(tcp, remote).await });
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                }
            }
        });
        let n = self.clone();
        tokio::spawn(async move {
            loop {
                n.reconnect_all();
                n.find_moved().await;
                tokio::time::sleep(RECONNECT_EVERY).await;
            }
        });
        Ok(port)
    }

    /// New one-time pairing code (replaces the previous one). Valid for 3 minutes.
    pub fn pairing_code(&self) -> PairInfo {
        let token = new_code();
        let mut st = self.lock();
        st.token = Some((token.clone(), Instant::now()));
        st.token_misses = 0;
        drop(st);
        PairInfo {
            hosts: lan_hosts(),
            port: self.port(),
            fingerprint: self.0.fp.clone(),
            token,
            name: self.name(),
        }
    }

    /// Pair with the device that shows `code` (scanned QR or pasted text).
    pub async fn pair(&self, code: &str) -> Result<PeerView, String> {
        let info = PairInfo::parse(code.trim())?;
        if info.fingerprint == self.0.fp {
            return Err("That is this device's own code.".into());
        }
        let mut last = String::from("no address");
        // ponytail: hosts tried one by one; dial in parallel if multi-adapter PCs make this slow.
        for h in &info.hosts {
            let addr = format!("{h}:{}", info.port);
            match self.dial(&addr, &info.fingerprint, Some(info.token.clone())).await {
                Ok(()) => {
                    return self
                        .peers()
                        .into_iter()
                        .find(|p| p.id == info.fingerprint)
                        .ok_or_else(|| "Paired device was removed".into())
                }
                Err(e) => last = e,
            }
        }
        let who = if info.name.is_empty() { "the device" } else { &info.name };
        Err(format!("Could not reach {who} ({last}). Are both devices on the same Wi-Fi?"))
    }

    pub fn peers(&self) -> Vec<PeerView> {
        let st = self.lock();
        st.trusted
            .iter()
            .map(|p| PeerView {
                id: p.id.clone(),
                name: p.name.clone(),
                platform: p.platform.clone(),
                online: st.conns.contains_key(&p.id),
                auto_accept: p.auto_accept,
                allow: p.allow.clone(),
                unpaired: st.unpaired.contains(&p.id),
            })
            .collect()
    }

    pub fn forget(&self, id: &str) {
        {
            let mut st = self.lock();
            st.trusted.retain(|p| p.id != id);
            st.unpaired.remove(id);
            st.conns.remove(id); // dropping the handle closes the connection
            save_json(&self.0.dir.join("trusted.json"), &st.trusted);
        }
        self.emit_peers();
    }

    pub fn set_auto_accept(&self, id: &str, on: bool) {
        {
            let mut st = self.lock();
            if let Some(p) = st.trusted.iter_mut().find(|p| p.id == id) {
                p.auto_accept = on;
            }
            save_json(&self.0.dir.join("trusted.json"), &st.trusted);
        }
        self.emit_peers();
    }

    /// Let a peer do `what` on this device (or stop it).
    pub fn set_allow(&self, id: &str, what: &str, on: bool) {
        {
            let mut st = self.lock();
            if let Some(p) = st.trusted.iter_mut().find(|p| p.id == id) {
                p.allow.retain(|a| a != what);
                if on {
                    p.allow.push(what.to_string());
                }
            }
            save_json(&self.0.dir.join("trusted.json"), &st.trusted);
        }
        self.emit_peers();
    }

    pub fn allowed(&self, id: &str, what: &str) -> bool {
        self.lock().trusted.iter().any(|p| p.id == id && p.allow.iter().any(|a| a == what))
    }

    /// Set once at startup; feature messages that arrive before that are answered "Not supported".
    pub fn set_ext_handler(&self, h: ExtHandler) {
        let _ = self.0.ext.set(h);
    }

    /// Set once at startup by a device that shows live video; without it video is dropped.
    pub fn set_video_handler(&self, h: VideoHandler) {
        let _ = self.0.video.set(h);
    }

    pub(crate) fn on_video(&self, peer: &str, d: Vec<u8>) {
        if let Some(h) = self.0.video.get() {
            h(peer, d);
        }
    }

    /// Live video to a peer that asked for it (older builds would close the connection).
    pub fn send_video(&self, peer: &str, d: Vec<u8>) -> Result<(), String> {
        self.cmd(peer, Cmd::Video(d))
    }

    /// Fire-and-forget feature message (handled in order on the other side).
    pub fn notify(&self, peer: &str, v: Value) -> Result<(), String> {
        self.cmd(peer, Cmd::Msg(Message::Ext { id: 0, v }))
    }

    /// Feature request; waits up to `wait` for the peer's answer.
    pub async fn request(&self, peer: &str, v: Value, wait: Duration) -> Result<Value, String> {
        let id = new_job_id();
        let (tx, rx) = oneshot::channel();
        self.lock().pending.insert(id, (peer.to_string(), tx));
        if let Err(e) = self.cmd(peer, Cmd::Msg(Message::Ext { id, v })) {
            self.lock().pending.remove(&id);
            return Err(e);
        }
        match timeout(wait, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("Connection lost".into()),
            Err(_) => {
                self.lock().pending.remove(&id);
                Err("The other device did not answer".into())
            }
        }
    }

    /// A ticket for files we ask `peer` to send us; its offer carrying it is accepted unasked.
    pub fn expect_files(&self, peer: &str) -> String {
        let t = new_token();
        let mut st = self.lock();
        st.tickets.retain(|(_, _, at)| at.elapsed() < TICKET_TTL);
        st.tickets.push((peer.to_string(), t.clone(), Instant::now()));
        t
    }

    pub fn download_dir(&self) -> PathBuf {
        self.lock().download_dir.clone()
    }

    /// Where files from `device` are saved: a folder named after it inside the download folder,
    /// so each paired device keeps its own files.
    pub fn device_dir(&self, device: &str) -> PathBuf {
        let name = device.trim().replace(['/', '\\'], "_");
        let folder = transfer::safe_rel_path(&name).unwrap_or_else(|| PathBuf::from("Device"));
        self.download_dir().join(folder)
    }

    pub fn set_download_dir(&self, dir: PathBuf) -> io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        self.lock().download_dir = dir.clone();
        self.update_settings(|s| s.download_dir = Some(dir));
        Ok(())
    }

    /// Offer files to an online peer. Returns the job id; progress arrives as `Event::Transfer`.
    pub fn send(&self, peer: &str, items: Vec<SendItem>) -> Result<u64, String> {
        self.send_ticket(peer, items, None)
    }

    /// `send` for files the peer asked for with `expect_files`.
    pub fn send_ticket(&self, peer: &str, items: Vec<SendItem>, ticket: Option<String>) -> Result<u64, String> {
        if items.is_empty() {
            return Err("Nothing to send (empty folder?)".into());
        }
        if items.len() > MAX_FILES {
            return Err(format!("Too many files ({}). The limit is {MAX_FILES} per transfer.", items.len()));
        }
        let st = self.lock();
        let conn = st.conns.get(peer).ok_or("Device is offline")?;
        let peer_name = st.trusted.iter().find(|p| p.id == peer).map(|p| p.name.clone()).unwrap_or_default();
        let job = new_job_id();
        let view = TransferView {
            job,
            peer: peer.to_string(),
            peer_name,
            incoming: false,
            label: transfer::label(&items.iter().map(|i| i.path.as_str()).collect::<Vec<_>>()),
            count: items.len(),
            total: items.iter().map(|i| i.size).fold(0, u64::saturating_add),
            done: 0,
            state: TState::Waiting,
            error: None,
            dir: None,
            path: items.first().and_then(|i| match &i.source {
                transfer::Source::Path(p) => Some(p.to_string_lossy().into_owned()),
                transfer::Source::File(_) => None,
            }),
        };
        conn.cmd.send(Cmd::Send { job, items, view, ticket }).map_err(|_| "Device is offline")?;
        Ok(job)
    }

    /// Accept or decline an incoming offer.
    pub fn respond(&self, peer: &str, job: u64, accept: bool) -> Result<(), String> {
        self.cmd(peer, Cmd::Respond { job, accept })
    }

    pub fn cancel(&self, peer: &str, job: u64) -> Result<(), String> {
        self.cmd(peer, Cmd::Cancel { job })
    }

    // ---- crate internals ----

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.state.lock().unwrap()
    }

    fn cmd(&self, peer: &str, c: Cmd) -> Result<(), String> {
        let st = self.lock();
        let conn = st.conns.get(peer).ok_or("Device is offline")?;
        conn.cmd.send(c).map_err(|_| "Device is offline".into())
    }

    pub(crate) fn ext_handler(&self) -> Option<ExtHandler> {
        self.0.ext.get().cloned()
    }

    /// Answer to one of our requests. Ignored unless it comes from the peer we asked.
    pub(crate) fn resolve(&self, peer: &str, id: u64, r: Result<Value, String>) {
        let mut st = self.lock();
        if st.pending.get(&id).is_some_and(|(p, _)| p == peer) {
            let (_, tx) = st.pending.remove(&id).unwrap();
            let _ = tx.send(r);
        }
    }

    /// Use up a ticket we gave `peer`.
    pub(crate) fn take_ticket(&self, peer: &str, ticket: &str) -> bool {
        let mut st = self.lock();
        let i = st.tickets.iter().position(|(p, t, at)| p == peer && same(t, ticket) && at.elapsed() < TICKET_TTL);
        i.map(|i| st.tickets.remove(i)).is_some()
    }

    pub(crate) fn auto_accept(&self, peer: &str) -> bool {
        self.lock().trusted.iter().any(|p| p.id == peer && p.auto_accept)
    }

    pub(crate) fn emit_transfer(&self, v: &TransferView) {
        (self.0.emit)(Event::Transfer(v.clone()));
    }

    fn emit_peers(&self) {
        let peers = self.peers();
        (self.0.emit)(Event::Peers { peers });
    }

    pub(crate) fn emit(&self, e: Event) {
        (self.0.emit)(e);
    }

    fn hello(&self, token: Option<String>, ask: bool) -> Message {
        Message::Hello {
            name: self.name(),
            platform: std::env::consts::OS.into(),
            ver: env!("CARGO_PKG_VERSION").into(),
            port: self.port(),
            hosts: lan_hosts(),
            token,
            ask,
        }
    }

    pub(crate) async fn dial(&self, addr: &str, expect: &str, token: Option<String>) -> Result<(), String> {
        self.dial_with(addr, expect, token, false).await
    }

    /// Dial an unpaired device that will ask its user (see `discover`).
    pub(crate) async fn dial_ask(&self, addr: &str, expect: &str) -> Result<(), String> {
        self.dial_with(addr, expect, None, true).await
    }

    async fn dial_with(&self, addr: &str, expect: &str, token: Option<String>, ask: bool) -> Result<(), String> {
        let cfg = tls::client_config(&self.0.id, expect).map_err(|e| e.to_string())?;
        let tcp = timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| "no answer".to_string())?
            .map_err(|e| e.to_string())?;
        tcp.set_nodelay(true).ok();
        let remote = tcp.peer_addr().map_err(|e| e.to_string())?;
        let handshake = async {
            let mut tls = TlsConnector::from(Arc::new(cfg))
                .connect(tls::server_name(), conn::buffered(tcp))
                .await
                .map_err(|e| e.to_string())?;
            write_msg(&mut tls, &self.hello(token, ask)).await.map_err(|e| e.to_string())?;
            match read_frame(&mut tls).await.map_err(|e| e.to_string())? {
                Frame::Msg(m @ Message::Hello { .. }) => Ok((tls, m)),
                Frame::Msg(Message::Error { msg }) => Err(msg),
                _ => Err("unexpected reply".to_string()),
            }
        };
        let wait = if ask { HANDSHAKE_TIMEOUT + crate::discover::ASK_TIMEOUT } else { HANDSHAKE_TIMEOUT };
        let (tls, hello) = match timeout(wait, handshake).await.map_err(|_| "timed out".to_string())? {
            Err(e) if e == NOT_PAIRED && self.lock().unpaired.insert(expect.to_string()) => {
                self.emit_peers();
                return Err(e);
            }
            r => r?,
        };
        self.attach(TlsStream::Client(tls), expect.to_string(), hello, self.0.fp.clone(), remote);
        Ok(())
    }

    async fn accept(&self, tcp: TcpStream, remote: SocketAddr) -> Result<(), String> {
        tcp.set_nodelay(true).ok();
        let handshake = async {
            let mut tls = self.0.acceptor.accept(conn::buffered(tcp)).await.map_err(|e| e.to_string())?;
            let peer = tls
                .get_ref()
                .1
                .peer_certificates()
                .and_then(|c| c.first())
                .map(|c| fingerprint(c))
                .ok_or_else(|| "no client certificate".to_string())?;
            match read_frame(&mut tls).await.map_err(|e| e.to_string())? {
                Frame::Msg(m @ Message::Hello { .. }) => Ok((tls, peer, m)),
                _ => Err("expected hello".to_string()),
            }
        };
        let (mut tls, peer, hello) = timeout(HANDSHAKE_TIMEOUT, handshake).await.map_err(|_| "timed out".to_string())??;
        let Message::Hello { token, ask, name, platform, .. } = &hello else { return Err("expected hello".into()) };
        let known = self.lock().trusted.iter().any(|p| p.id == peer);
        let ok = if !known && token.is_none() && *ask {
            self.ask_pair(&peer, name, platform).await
        } else {
            self.authorize(&peer, token.as_deref())
        };
        if let Err(msg) = ok {
            let _ = write_msg(&mut tls, &Message::Error { msg: msg.clone() }).await;
            return Err(msg);
        }
        write_msg(&mut tls, &self.hello(None, false)).await.map_err(|e| e.to_string())?;
        self.attach(TlsStream::Server(tls), peer.clone(), hello, peer, remote);
        Ok(())
    }

    /// This device is showing a pairing code that still works.
    pub fn showing_code(&self) -> bool {
        self.lock().token.as_ref().is_some_and(|(_, at)| at.elapsed() < TOKEN_TTL)
    }

    /// Trusted device, or the current one-time code (which is then used up). Five wrong codes
    /// cancel it, so six digits can't be guessed in the three minutes it lives.
    fn authorize(&self, peer: &str, token: Option<&str>) -> Result<(), String> {
        const MAX_MISSES: u32 = 5;
        let mut st = self.lock();
        if st.trusted.iter().any(|p| p.id == peer) {
            return Ok(());
        }
        let Some(given) = token else { return Err(NOT_PAIRED.into()) };
        let live = st.token.as_ref().filter(|(_, at)| at.elapsed() < TOKEN_TTL).map(|(t, _)| t.clone());
        let Some(t) = live else { return Err("This pairing code has expired. Show a new code and try again.".into()) };
        if same(&t, given) {
            st.token = None;
            return Ok(());
        }
        st.token_misses += 1;
        if st.token_misses >= MAX_MISSES {
            st.token = None;
            return Err("Too many wrong codes. Show a new code and try again.".into());
        }
        Err("Wrong code. Check the 6 digits and try again.".into())
    }

    /// Save the peer as trusted and start the connection, unless a connection to it already
    /// exists and wins the tie-break (both sides keep the one dialed by the lower fingerprint).
    fn attach(&self, stream: conn::Stream, peer: String, hello: Message, dialer: String, remote: SocketAddr) {
        let Message::Hello { name, platform, port, hosts, .. } = hello else { return };
        let mut addrs = vec![SocketAddr::new(remote.ip(), port).to_string()];
        for h in hosts {
            let a = format!("{h}:{port}");
            if !addrs.contains(&a) {
                addrs.push(a);
            }
        }
        let conn_id = self.0.next_conn.fetch_add(1, Relaxed);
        let (tx, rx) = mpsc::unbounded_channel();
        {
            let mut st = self.lock();
            match st.trusted.iter_mut().find(|p| p.id == peer) {
                Some(p) => {
                    p.name = name.clone();
                    p.platform = platform;
                    p.addrs = addrs;
                }
                None => st.trusted.push(Peer {
                    id: peer.clone(),
                    name: name.clone(),
                    platform,
                    addrs,
                    auto_accept: false,
                    allow: Vec::new(),
                }),
            }
            save_json(&self.0.dir.join("trusted.json"), &st.trusted);
            st.unpaired.remove(&peer);
            if let Some(old) = st.conns.get(&peer) {
                let low = if self.0.fp < peer { &self.0.fp } else { &peer };
                if old.dialer != dialer && dialer != *low {
                    return; // keep the existing connection; this one is dropped
                }
            }
            st.conns.insert(peer.clone(), ConnHandle { conn_id, dialer, cmd: tx });
        }
        self.emit_peers();
        tokio::spawn(conn::run(self.clone(), stream, peer, name, conn_id, rx));
    }

    pub(crate) fn conn_closed(&self, peer: &str, conn_id: u64) {
        let removed = {
            let mut st = self.lock();
            if st.conns.get(peer).is_some_and(|c| c.conn_id == conn_id) {
                st.conns.remove(peer);
                true
            } else {
                false
            }
        };
        if removed {
            self.emit_peers();
        }
    }

    /// Paired devices that aren't connected may be at a new address (another network, such as a
    /// phone's private one): ask who's on the network and dial them where they answer.
    async fn find_moved(&self) {
        let port = self.0.disc_port.load(Relaxed);
        let offline = {
            let st = self.lock();
            st.trusted.iter().any(|p| !st.conns.contains_key(&p.id))
        };
        if port == 0 || !offline {
            return;
        }
        let Ok(found) = self.nearby(port, Duration::from_millis(700)).await else { return };
        for f in found {
            if f.paired && !self.lock().conns.contains_key(&f.id) {
                let n = self.clone();
                tokio::spawn(async move {
                    let _ = n.dial(&f.addr, &f.id, None).await;
                });
            }
        }
    }

    fn reconnect_all(&self) {
        let todo: Vec<Peer> = {
            let mut g = self.lock();
            let st = &mut *g;
            let list: Vec<Peer> = st
                .trusted
                .iter()
                .filter(|p| !st.conns.contains_key(&p.id) && !st.dialing.contains(&p.id))
                .cloned()
                .collect();
            for p in &list {
                st.dialing.insert(p.id.clone());
            }
            list
        };
        for p in todo {
            let n = self.clone();
            tokio::spawn(async move {
                for a in &p.addrs {
                    if n.dial(a, &p.id, None).await.is_ok() {
                        break;
                    }
                }
                n.lock().dialing.remove(&p.id);
            });
        }
    }
}

/// Constant-time string compare (pairing token).
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Random job id that fits in a JS number (53 bits).
pub(crate) fn new_job_id() -> u64 {
    let mut b = [0u8; 8];
    SystemRandom::new().fill(&mut b).expect("OS RNG");
    (u64::from_le_bytes(b) & ((1 << 53) - 1)).max(1)
}

fn read_json<T: DeserializeOwned>(p: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

/// Write via temp file + rename so a crash never leaves a half-written file.
fn save_json<T: Serialize>(p: &Path, v: &T) {
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(v).unwrap()).is_ok() {
        let _ = std::fs::rename(&tmp, p);
    }
}
