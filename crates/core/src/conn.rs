//! One live connection to a trusted peer: a reader task, a writer task, and this actor that
//! owns every transfer on the connection.
//!
//! Control messages jump ahead of file data in the writer, so cancel/accept/etc. stay instant
//! during a big transfer. Live video goes ahead of file data too. `FileEnd` travels in the data queue so it can't overtake the last chunk.

use crate::node::{Node, TState, TransferView};
use crate::proto::{read_frame, write_data, write_msg, write_video, FileEntry, Frame, Message};
use crate::transfer::{self, Incoming, SendItem};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::BufReader;
use tokio::net::TcpStream;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::time::timeout;
use tokio_rustls::TlsStream;

const PING_EVERY: Duration = Duration::from_secs(15);
const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
pub(crate) const PROGRESS_EVERY: Duration = Duration::from_millis(200);

/// rustls reads the socket 4 KB at a time; a big buffer under it makes that one large read.
pub(crate) type Stream = TlsStream<BufReader<TcpStream>>;
pub(crate) fn buffered(tcp: TcpStream) -> BufReader<TcpStream> {
    BufReader::with_capacity(256 * 1024, tcp)
}

pub(crate) enum Cmd {
    Send { job: u64, items: Vec<SendItem>, view: TransferView, ticket: Option<String> },
    Msg(Message),
    Video(Vec<u8>),
    Respond { job: u64, accept: bool },
    Cancel { job: u64 },
}

pub(crate) enum Out {
    Data(u64, Vec<u8>),
    Msg(Message),
}

pub(crate) async fn run(
    node: Node,
    stream: Stream,
    peer: String,
    peer_name: String,
    conn_id: u64,
    mut cmds: UnboundedReceiver<Cmd>,
) {
    let (mut rd, mut wr) = tokio::io::split(stream);
    let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<Message>();
    // Not bounded here: whoever makes the video waits for the viewer's answers (shell, screen.rs).
    let (video_tx, mut video_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    // Small bound = at most ~1 MB of file data queued per connection.
    let (data_tx, mut data_rx) = mpsc::channel::<Out>(8);

    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(PING_EVERY);
        loop {
            let r = tokio::select! {
                biased;
                Some(m) = ctrl_rx.recv() => write_msg(&mut wr, &m).await,
                Some(d) = video_rx.recv() => write_video(&mut wr, &d).await,
                Some(o) = data_rx.recv() => match o {
                    Out::Data(job, d) => write_data(&mut wr, job, &d).await,
                    Out::Msg(m) => write_msg(&mut wr, &m).await,
                },
                _ = ping.tick() => write_msg(&mut wr, &Message::Ping).await,
            };
            if r.is_err() {
                break;
            }
        }
    });

    let (frame_tx, mut frames) = mpsc::channel(4);
    let reader = tokio::spawn(async move {
        while let Ok(Ok(f)) = timeout(IDLE_TIMEOUT, read_frame(&mut rd)).await {
            if frame_tx.send(f).await.is_err() {
                break;
            }
        }
    });

    let (done_tx, mut done_rx) = mpsc::unbounded_channel();
    let mut cx = Ctx {
        node: node.clone(),
        peer: peer.clone(),
        peer_name,
        ctrl: ctrl_tx,
        video: video_tx,
        data: data_tx,
        done: done_tx,
        offered: HashMap::new(),
        incoming: HashMap::new(),
        pending_out: HashMap::new(),
        active_out: HashMap::new(),
    };

    loop {
        tokio::select! {
            f = frames.recv() => match f {
                Some(f) => cx.on_frame(f).await,
                None => break,
            },
            c = cmds.recv() => match c {
                Some(c) => cx.on_cmd(c).await,
                None => break,
            },
            Some((job, r)) = done_rx.recv() => cx.on_sent(job, r),
        }
    }

    reader.abort();
    writer.abort();
    cx.fail_all("Connection lost");
    node.conn_closed(&peer, conn_id);
}

struct Ctx {
    node: Node,
    peer: String,
    peer_name: String,
    ctrl: UnboundedSender<Message>,
    video: UnboundedSender<Vec<u8>>,
    data: mpsc::Sender<Out>,
    done: UnboundedSender<(u64, Result<(), String>)>,
    /// Incoming offers waiting for the user.
    offered: HashMap<u64, (Vec<FileEntry>, TransferView)>,
    incoming: HashMap<u64, Incoming>,
    /// Outgoing offers waiting for the peer.
    pending_out: HashMap<u64, (Vec<SendItem>, TransferView)>,
    active_out: HashMap<u64, (Arc<AtomicBool>, TransferView)>,
}

impl Ctx {
    fn send(&self, m: Message) {
        let _ = self.ctrl.send(m);
    }

    fn emit(&self, v: &TransferView) {
        self.node.emit_transfer(v);
    }

    fn finish(&self, mut v: TransferView, state: TState, error: Option<String>) {
        v.state = state;
        v.error = error;
        if state == TState::Done {
            v.done = v.total;
        }
        self.emit(&v);
    }

    async fn on_frame(&mut self, f: Frame) {
        match f {
            Frame::Data(job, d) => self.on_data(job, &d).await,
            Frame::Video(d) => self.node.on_video(&self.peer, d),
            Frame::Msg(m) => match m {
                Message::FileOffer { job, files, ticket } => self.on_offer(job, files, ticket).await,
                Message::FileAccept { job, offsets } => self.on_accept(job, offsets),
                Message::FileReject { job } => {
                    if let Some((_, v)) = self.pending_out.remove(&job) {
                        self.finish(v, TState::Declined, None);
                    }
                }
                Message::FileEnd { job } => self.on_end(job),
                Message::FileDone { job } => {
                    if let Some((_, v)) = self.active_out.remove(&job) {
                        self.finish(v, TState::Done, None);
                    }
                }
                Message::FileCancel { job, reason } => {
                    let reason: String = reason.chars().take(200).collect();
                    self.cancel_job(job, reason, false);
                }
                Message::Ext { id, v } => self.on_ext(id, v),
                Message::ExtReply { id, ok, err } => {
                    // A `null` answer arrives as no `ok` at all (serde reads null as None): still a success.
                    let r = match err {
                        Some(e) => Err(e),
                        None => Ok(ok.unwrap_or(serde_json::Value::Null)),
                    };
                    self.node.resolve(&self.peer, id, r)
                }
                _ => {} // Ping, stray Hello/Error
            },
        }
    }

    async fn on_cmd(&mut self, c: Cmd) {
        match c {
            Cmd::Send { job, items, view, ticket } => {
                let files = items.iter().map(|i| FileEntry { path: i.path.clone(), size: i.size }).collect();
                self.send(Message::FileOffer { job, files, ticket });
                self.emit(&view);
                self.pending_out.insert(job, (items, view));
            }
            Cmd::Respond { job, accept } => {
                if let Some((files, view)) = self.offered.remove(&job) {
                    if accept {
                        self.start_incoming(job, files, view).await;
                    } else {
                        self.send(Message::FileReject { job });
                        self.finish(view, TState::Declined, None);
                    }
                }
            }
            Cmd::Cancel { job } => self.cancel_job(job, "Cancelled".into(), true),
            Cmd::Msg(m) => self.send(m),
            Cmd::Video(d) => drop(self.video.send(d)),
        }
    }

    /// Fire-and-forget messages run right here so they keep their order (remote input);
    /// requests run on a blocking thread (they may touch the OS) and are answered.
    fn on_ext(&self, id: u64, v: serde_json::Value) {
        let Some(h) = self.node.ext_handler() else {
            if id != 0 {
                self.send(Message::ExtReply { id, ok: None, err: Some("Not supported".into()) });
            }
            return;
        };
        if id == 0 {
            let _ = h(&self.peer, v);
            return;
        }
        let (peer, ctrl) = (self.peer.clone(), self.ctrl.clone());
        tokio::task::spawn_blocking(move || {
            let (ok, err) = match h(&peer, v) {
                Ok(v) => (Some(v), None),
                Err(e) => (None, Some(e)),
            };
            let _ = ctrl.send(Message::ExtReply { id, ok, err });
        });
    }

    async fn on_offer(&mut self, job: u64, files: Vec<FileEntry>, ticket: Option<String>) {
        let known = self.offered.contains_key(&job) || self.incoming.contains_key(&job);
        if known
            || files.is_empty()
            || files.len() > crate::node::MAX_FILES
            || files.iter().any(|f| transfer::safe_rel_path(&f.path).is_none())
        {
            self.send(Message::FileCancel { job, reason: "Invalid file list".into() });
            return;
        }
        let view = TransferView {
            job,
            peer: self.peer.clone(),
            peer_name: self.peer_name.clone(),
            incoming: true,
            label: transfer::label(&files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>()),
            count: files.len(),
            total: files.iter().map(|f| f.size).fold(0, u64::saturating_add),
            done: 0,
            state: TState::Offered,
            error: None,
            dir: Some(self.node.device_dir(&self.peer_name).to_string_lossy().into_owned()),
            path: None,
        };
        let asked_for = ticket.is_some_and(|t| self.node.take_ticket(&self.peer, &t));
        if asked_for || self.node.auto_accept(&self.peer) {
            self.start_incoming(job, files, view).await;
        } else {
            self.emit(&view);
            self.offered.insert(job, (files, view));
        }
    }

    async fn start_incoming(&mut self, job: u64, files: Vec<FileEntry>, mut view: TransferView) {
        let root = self.node.device_dir(&self.peer_name);
        view.dir = Some(root.to_string_lossy().into_owned());
        view.state = TState::Active;
        match Incoming::open(root, files, view).await {
            Ok((inc, offsets)) => {
                self.send(Message::FileAccept { job, offsets });
                self.emit(&inc.view);
                self.incoming.insert(job, inc);
            }
            Err((view, e)) => {
                self.send(Message::FileCancel { job, reason: format!("Receiver could not save: {e}") });
                self.finish(view, TState::Failed, Some(e.to_string()));
            }
        }
    }

    async fn on_data(&mut self, job: u64, d: &[u8]) {
        let Some(inc) = self.incoming.get_mut(&job) else { return };
        match inc.write(d).await {
            Ok(()) => {
                if inc.last_emit.elapsed() >= PROGRESS_EVERY {
                    inc.last_emit = Instant::now();
                    self.node.emit_transfer(&inc.view);
                }
            }
            Err(e) => {
                let inc = self.incoming.remove(&job).unwrap();
                self.send(Message::FileCancel { job, reason: format!("Receiver could not save: {e}") });
                self.finish(inc.view, TState::Failed, Some(e.to_string()));
            }
        }
    }

    fn on_end(&mut self, job: u64) {
        let Some(inc) = self.incoming.remove(&job) else { return };
        if inc.is_complete() {
            self.send(Message::FileDone { job });
            self.finish(inc.view, TState::Done, None);
        } else {
            self.send(Message::FileCancel { job, reason: "Transfer ended early".into() });
            self.finish(inc.view, TState::Failed, Some("Transfer ended early".into()));
        }
    }

    fn on_accept(&mut self, job: u64, offsets: Vec<u64>) {
        let Some((items, mut view)) = self.pending_out.remove(&job) else { return };
        if offsets.len() != items.len() || offsets.iter().zip(&items).any(|(o, i)| *o > i.size) {
            self.send(Message::FileCancel { job, reason: "Bad resume data".into() });
            self.finish(view, TState::Failed, Some("Bad resume data from receiver".into()));
            return;
        }
        view.state = TState::Active;
        view.done = offsets.iter().sum();
        self.emit(&view);
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_out.insert(job, (cancel.clone(), view.clone()));
        let (data, done, node) = (self.data.clone(), self.done.clone(), self.node.clone());
        tokio::spawn(async move {
            let r = transfer::send_job(job, items, offsets, data, cancel, view, node).await;
            let _ = done.send((job, r));
        });
    }

    /// A sender task finished pushing data. Success waits for the receiver's `FileDone`.
    fn on_sent(&mut self, job: u64, r: Result<(), String>) {
        if let Err(e) = r {
            if let Some((_, v)) = self.active_out.remove(&job) {
                self.send(Message::FileCancel { job, reason: e.clone() });
                self.finish(v, TState::Failed, Some(e));
            }
        }
    }

    fn cancel_job(&mut self, job: u64, reason: String, notify_peer: bool) {
        let view = if let Some((_, v)) = self.offered.remove(&job) {
            Some(v)
        } else if let Some(i) = self.incoming.remove(&job) {
            Some(i.view) // the .part file stays, so a re-send resumes
        } else if let Some((_, v)) = self.pending_out.remove(&job) {
            Some(v)
        } else if let Some((flag, v)) = self.active_out.remove(&job) {
            flag.store(true, Relaxed);
            Some(v)
        } else {
            None
        };
        if let Some(v) = view {
            if notify_peer {
                self.send(Message::FileCancel { job, reason: reason.clone() });
            }
            self.finish(v, TState::Cancelled, Some(reason));
        }
    }

    fn fail_all(&mut self, reason: &str) {
        let mut views: Vec<TransferView> = self.offered.drain().map(|(_, (_, v))| v).collect();
        views.extend(self.incoming.drain().map(|(_, i)| i.view));
        views.extend(self.pending_out.drain().map(|(_, (_, v))| v));
        views.extend(self.active_out.drain().map(|(_, (flag, v))| {
            flag.store(true, Relaxed);
            v
        }));
        for v in views {
            self.finish(v, TState::Failed, Some(reason.to_string()));
        }
    }
}
