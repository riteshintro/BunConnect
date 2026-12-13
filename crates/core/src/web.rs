//! Browser fallback: a phone without the app (an iPhone, a friend's phone) opens a link from a QR
//! code to send files to this device and download the ones it shares.
//!
//! Plain HTTP on the LAN (a browser can't pin our certificate), so the session is guarded by a
//! random 128-bit path token, lives only while the user keeps it open, saves uploads under
//! sanitized names in the download folder and serves only the files picked for it.

use crate::node::{new_job_id, same, Node, TState, TransferView};
use crate::pair::{new_token, pct_decode};
use crate::transfer::{safe_rel_path, unique};
use crate::{lan_hosts, conn::PROGRESS_EVERY};
use serde::Serialize;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

const HEAD_MAX: usize = 16 * 1024;
const CHUNK: usize = 256 * 1024;

/// A file offered for download. Kept open, read by offset, so downloads can run side by side.
pub struct WebFile {
    pub name: String,
    pub size: u64,
    pub file: std::fs::File,
}

#[derive(Serialize)]
pub struct WebInfo {
    /// One address per LAN interface; the first is usually the right one.
    pub urls: Vec<String>,
}

type Files = Arc<std::sync::Mutex<Arc<Vec<WebFile>>>>;

pub(crate) struct Session {
    task: tokio::task::JoinHandle<()>,
    files: Files,
    urls: Vec<String>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Node {
    /// Start a browser session sharing `files`, or swap the files of the running one (same link).
    /// Runs until `web_stop`.
    pub async fn web_start(&self, files: Vec<WebFile>) -> io::Result<WebInfo> {
        if let Some(s) = &self.lock().web {
            *s.files.lock().unwrap() = Arc::new(files);
            return Ok(WebInfo { urls: s.urls.clone() });
        }
        let listener = TcpListener::bind(("0.0.0.0", 0)).await?;
        let port = listener.local_addr()?.port();
        let token: Arc<str> = new_token().into();
        let files: Files = Arc::new(std::sync::Mutex::new(Arc::new(files)));
        let (n, t, shared) = (self.clone(), token.clone(), files.clone());
        let task = tokio::spawn(async move {
            loop {
                if let Ok((tcp, _)) = listener.accept().await {
                    let (n, t, f) = (n.clone(), t.clone(), shared.lock().unwrap().clone());
                    tokio::spawn(async move {
                        let mut tcp = tcp;
                        let _ = serve(n, t, f, &mut tcp).await;
                        close(tcp).await;
                    });
                }
            }
        });
        let urls: Vec<String> = lan_hosts().iter().map(|h| format!("http://{h}:{port}/{token}/")).collect();
        // ponytail: a second web_start racing this one replaces it (the first port closes). Only the UI calls it.
        self.lock().web = Some(Session { task, files, urls: urls.clone() });
        Ok(WebInfo { urls })
    }

    pub fn web_stop(&self) {
        self.lock().web = None;
    }
}

/// Close gracefully: if we answered without reading the whole upload (bad name, wrong link),
/// dropping the socket with unread data would reset it and the browser would show
/// "connection lost" instead of our answer.
async fn close(mut tcp: TcpStream) {
    let _ = tcp.shutdown().await;
    let mut sink = [0u8; 16 * 1024];
    let _ = timeout(Duration::from_secs(2), async {
        let mut left = 8 * 1024 * 1024; // give up on huge bodies
        while left > 0 {
            match tcp.read(&mut sink).await {
                Ok(0) | Err(_) => break,
                Ok(n) => left -= n.min(left),
            }
        }
    })
    .await;
}

async fn serve(node: Node, token: Arc<str>, files: Arc<Vec<WebFile>>, tcp: &mut TcpStream) -> io::Result<()> {
    let (head, body) = timeout(Duration::from_secs(15), read_head(tcp))
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let len = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<u64>().ok());

    // "/<token>/<rest>"
    let mut parts = path.splitn(3, '/').skip(1);
    if !parts.next().is_some_and(|t| same(t, &token)) {
        return respond(tcp, 404, "text/plain", b"Not found").await;
    }
    let rest = parts.next();
    match (method, rest) {
        ("GET", None) => {
            let head = format!("HTTP/1.1 301 Moved\r\nLocation: /{token}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            tcp.write_all(head.as_bytes()).await
        }
        ("GET", Some("")) => respond(tcp, 200, "text/html; charset=utf-8", PAGE.as_bytes()).await,
        ("GET", Some("list")) => {
            #[derive(Serialize)]
            struct Item<'a> {
                name: &'a str,
                size: u64,
            }
            let list: Vec<Item> = files.iter().map(|f| Item { name: &f.name, size: f.size }).collect();
            respond(tcp, 200, "application/json", &serde_json::to_vec(&list)?).await
        }
        ("GET", Some(r)) if r.starts_with("f/") => match r[2..].parse::<usize>().ok().filter(|i| *i < files.len()) {
            Some(i) => download(tcp, files, i).await,
            None => respond(tcp, 404, "text/plain", b"Not found").await,
        },
        ("PUT", Some(r)) if r.starts_with("u/") => {
            // Uploads land flat in the download folder: keep only the file name.
            let name = pct_decode(&r[2..])
                .ok()
                .and_then(|n| safe_rel_path(&n))
                .and_then(|p| p.file_name().map(PathBuf::from));
            match (name, len) {
                (Some(name), Some(len)) => upload(tcp, &node, name, len, body).await,
                (None, _) => respond(tcp, 400, "text/plain", b"Bad file name").await,
                (_, None) => respond(tcp, 411, "text/plain", b"Length required").await,
            }
        }
        _ => respond(tcp, 404, "text/plain", b"Not found").await,
    }
}

/// Request line + headers, and whatever body bytes came with them.
async fn read_head(tcp: &mut TcpStream) -> io::Result<(String, Vec<u8>)> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let body = buf.split_off(i + 4);
            buf.truncate(i);
            return Ok((String::from_utf8_lossy(&buf).into_owned(), body));
        }
        if buf.len() > HEAD_MAX {
            return Err(io::Error::other("headers too large"));
        }
        let n = tcp.read(&mut chunk).await?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

async fn respond(tcp: &mut TcpStream, code: u16, ctype: &str, body: &[u8]) -> io::Result<()> {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        411 => "Length Required",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\r\n",
        body.len()
    );
    tcp.write_all(head.as_bytes()).await?;
    tcp.write_all(body).await?;
    tcp.flush().await
}

async fn download(tcp: &mut TcpStream, files: Arc<Vec<WebFile>>, i: usize) -> io::Result<()> {
    let f = &files[i];
    let base = f.name.rsplit('/').next().unwrap_or(&f.name);
    let ascii: String = base.chars().map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' { c } else { '_' }).collect();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\
         Content-Disposition: attachment; filename=\"{ascii}\"; filename*=UTF-8''{}\r\nCache-Control: no-store\r\n\r\n",
        f.size,
        crate::pair::pct_encode(base)
    );
    tcp.write_all(head.as_bytes()).await?;
    let size = f.size;
    let mut off = 0u64;
    while off < size {
        let want = (size - off).min(CHUNK as u64) as usize;
        let files = files.clone();
        let buf = tokio::task::spawn_blocking(move || -> io::Result<Vec<u8>> {
            let mut buf = vec![0u8; want];
            let n = read_at(&files[i].file, &mut buf, off)?;
            buf.truncate(n);
            Ok(buf)
        })
        .await
        .map_err(io::Error::other)??;
        if buf.is_empty() {
            return Err(io::Error::other("file got smaller"));
        }
        tcp.write_all(&buf).await?;
        off += buf.len() as u64;
    }
    tcp.flush().await
}

/// Positional read, so several downloads of one open file don't fight over its offset.
fn read_at(f: &std::fs::File, buf: &mut [u8], off: u64) -> io::Result<usize> {
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_at(f, buf, off);
    #[cfg(windows)]
    return std::os::windows::fs::FileExt::seek_read(f, buf, off);
}

async fn upload(tcp: &mut TcpStream, node: &Node, name: PathBuf, len: u64, mut first: Vec<u8>) -> io::Result<()> {
    let root = node.device_dir("Browser");
    tokio::fs::create_dir_all(&root).await?;
    let job = new_job_id();
    let part = root.join(format!(".{}.{job}.bcweb", name.to_string_lossy()));
    let mut view = TransferView {
        job,
        peer: "browser".into(),
        peer_name: "Browser".into(),
        incoming: true,
        label: name.to_string_lossy().into_owned(),
        count: 1,
        total: len,
        done: 0,
        state: TState::Active,
        error: None,
        dir: Some(root.to_string_lossy().into_owned()),
        path: None,
    };
    node.emit_transfer(&view);

    let r: io::Result<()> = async {
        let mut out = tokio::fs::File::create(&part).await?;
        first.truncate(len.min(first.len() as u64) as usize);
        out.write_all(&first).await?;
        view.done = first.len() as u64;
        let mut buf = vec![0u8; CHUNK];
        let mut last = Instant::now();
        while view.done < len {
            let want = (len - view.done).min(CHUNK as u64) as usize;
            let n = timeout(Duration::from_secs(30), tcp.read(&mut buf[..want]))
                .await
                .map_err(|_| io::Error::other("the browser stopped sending"))??;
            if n == 0 {
                return Err(io::Error::other("the browser disconnected"));
            }
            out.write_all(&buf[..n]).await?;
            view.done += n as u64;
            if last.elapsed() >= PROGRESS_EVERY {
                last = Instant::now();
                node.emit_transfer(&view);
            }
        }
        out.flush().await?;
        drop(out); // closed before rename (Windows)
        let dest = unique(&root.join(&name)).await;
        tokio::fs::rename(&part, &dest).await?;
        view.path = Some(dest.to_string_lossy().into_owned());
        Ok(())
    }
    .await;

    match r {
        Ok(()) => {
            view.state = TState::Done;
            node.emit_transfer(&view);
            respond(tcp, 200, "application/json", b"{\"ok\":true}").await
        }
        Err(e) => {
            let _ = tokio::fs::remove_file(&part).await;
            view.state = TState::Failed;
            view.error = Some(e.to_string());
            node.emit_transfer(&view);
            let _ = respond(tcp, 500, "text/plain", e.to_string().as_bytes()).await;
            Err(e)
        }
    }
}

const PAGE: &str = r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Bun Connect</title>
<style>
:root{color-scheme:light dark;font-family:system-ui,sans-serif}
body{max-width:34rem;margin:0 auto;padding:1rem}
h1{font-size:1.25rem}h2{font-size:1rem;margin-top:1.5rem}
.drop{display:block;border:2px dashed #888;border-radius:12px;padding:2rem 1rem;text-align:center;cursor:pointer}
.drop.over{border-color:#3b82f6}
input{display:none}
.row{display:flex;justify-content:space-between;gap:.5rem;padding:.5rem 0;border-bottom:1px solid #8884;overflow-wrap:anywhere}
a{color:#3b82f6}progress{width:100%}.muted{opacity:.7;font-size:.875rem}
</style></head><body>
<h1>Bun Connect</h1>
<p class="muted">Keep this page open until your files finish.</p>
<h2>Send files to this device</h2>
<label class="drop" id="drop">Tap to pick files, or drop them here<input id="pick" type="file" multiple></label>
<div id="up"></div>
<h2>Files shared with you</h2>
<div id="list" class="muted">Loading…</div>
<script>
const fmt=n=>n<1024?n+" B":n<1048576?(n/1024).toFixed(1)+" KB":n<1073741824?(n/1048576).toFixed(1)+" MB":(n/1073741824).toFixed(2)+" GB";
const esc=s=>s.replace(/[&<>"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"})[c]);
fetch("list").then(r=>r.json()).then(l=>{list.innerHTML=l.length?l.map((f,i)=>`<div class="row"><a href="f/${i}" download>${esc(f.name)}</a><span class="muted">${fmt(f.size)}</span></div>`).join(""):"Nothing shared yet."}).catch(()=>list.textContent="This link has expired.");
let queue=Promise.resolve();
function send(files){for(const f of files){const row=document.createElement("div");row.className="row";row.innerHTML=`<span>${esc(f.name)}</span><span class="muted">waiting</span>`;const bar=document.createElement("progress");bar.max=1;bar.value=0;up.append(row,bar);
queue=queue.then(()=>new Promise(done=>{const x=new XMLHttpRequest();x.open("PUT","u/"+encodeURIComponent(f.name));
x.upload.onprogress=e=>{bar.value=e.total?e.loaded/e.total:0;row.lastChild.textContent=fmt(e.loaded)+" of "+fmt(f.size)};
x.onload=()=>{row.lastChild.textContent=x.status==200?"Sent ✓":"Failed: "+x.responseText;bar.value=x.status==200?1:0;done()};
x.onerror=()=>{row.lastChild.textContent="Failed: connection lost";done()};x.send(f)}))}}
pick.onchange=()=>{send(pick.files);pick.value=""};
drop.ondragover=e=>{e.preventDefault();drop.classList.add("over")};drop.ondragleave=()=>drop.classList.remove("over");
drop.ondrop=e=>{e.preventDefault();drop.classList.remove("over");send(e.dataTransfer.files)};
</script></body></html>"##;
