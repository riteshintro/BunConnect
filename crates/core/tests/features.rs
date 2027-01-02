//! Feature plumbing over loopback: requests and replies, in-order fire-and-forget messages,
//! per-device permissions, files asked for with a ticket, and the browser fallback server.

use bun_connect_core::{items_from_paths, Event, Node, TState, TransferView, WebFile};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

const WAIT: Duration = Duration::from_secs(5);

async fn node(name: &str) -> (Node, UnboundedReceiver<Event>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("bunc-feat-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (tx, rx) = unbounded_channel();
    let n = Node::new(&dir.join("data"), dir.join("Downloads"), name.into(), Arc::new(move |e| {
        let _ = tx.send(e);
    }))
    .unwrap();
    n.start(0).await.unwrap();
    (n, rx, dir)
}

async fn pair(a: &Node, b: &Node) {
    let mut c = a.pairing_code();
    c.hosts = vec!["127.0.0.1".into()];
    b.pair(&c.to_uri()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
}

async fn wait(rx: &mut UnboundedReceiver<Event>, f: impl Fn(&TransferView) -> bool) -> TransferView {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(Event::Transfer(v)) = rx.recv().await {
                if f(&v) {
                    return v;
                }
            }
        }
    })
    .await
    .expect("timed out waiting for transfer event")
}

#[tokio::test(flavor = "multi_thread")]
async fn live_video_arrives_in_order_during_a_transfer() {
    let (a, mut a_ev, a_dir) = node("va").await;
    let (b, _b_ev, b_dir) = node("vb").await;
    pair(&a, &b).await;
    a.send_video(b.id(), vec![9]).unwrap(); // nobody shows it: dropped, and the connection stays
    b.request(a.id(), json!({}), WAIT).await.unwrap_err();

    let seen = Arc::new(Mutex::new(Vec::<u8>::new()));
    let (s, id) = (seen.clone(), a.id().to_string());
    b.set_video_handler(Arc::new(move |peer: &str, d: Vec<u8>| {
        assert!(peer == id && d.len() == 50_000);
        s.lock().unwrap().push(d[0]);
    }));
    b.set_auto_accept(a.id(), true);
    let big = a_dir.join("big.bin");
    std::fs::write(&big, vec![7u8; 30 << 20]).unwrap();
    a.send(b.id(), items_from_paths(&[big]).unwrap()).unwrap();
    for n in 0..100u8 {
        a.send_video(b.id(), vec![n; 50_000]).unwrap();
    }
    wait(&mut a_ev, |v| v.state == TState::Done).await;
    assert_eq!(*seen.lock().unwrap(), (0..100).collect::<Vec<u8>>());
    let _ = (std::fs::remove_dir_all(a_dir), std::fs::remove_dir_all(b_dir));
}

#[tokio::test(flavor = "multi_thread")]
async fn ext_permissions_and_tickets() {
    let (a, mut a_ev, a_dir) = node("a").await;
    let (b, mut b_ev, b_dir) = node("b").await;
    pair(&a, &b).await;

    // No handler yet: requests are answered, not left hanging.
    assert_eq!(b.request(a.id(), json!({"op": "x"}), WAIT).await.unwrap_err(), "Not supported");

    let seen = Arc::new(Mutex::new(Vec::<i64>::new()));
    let s = seen.clone();
    a.set_ext_handler(Arc::new(move |peer: &str, v: Value| match v["op"].as_str() {
        Some("echo") => Ok(json!({"from": peer, "n": v["n"]})),
        Some("tick") => {
            s.lock().unwrap().push(v["n"].as_i64().unwrap());
            Ok(Value::Null)
        }
        _ => Err("unknown op".into()),
    }));
    let r = b.request(a.id(), json!({"op": "echo", "n": 7}), WAIT).await.unwrap();
    assert_eq!(r, json!({"from": b.id(), "n": 7}));
    assert_eq!(b.request(a.id(), json!({"op": "nope"}), WAIT).await.unwrap_err(), "unknown op");
    // A handler that answers null (chat, clipboard, …) is a success, not "No answer".
    assert_eq!(b.request(a.id(), json!({"op": "tick", "n": 0}), WAIT).await.unwrap(), Value::Null);
    seen.lock().unwrap().clear();

    // Fire-and-forget keeps its order (remote mouse/keyboard depends on it).
    for n in 0..200 {
        b.notify(a.id(), json!({"op": "tick", "n": n})).unwrap();
    }
    b.request(a.id(), json!({"op": "echo"}), WAIT).await.unwrap(); // after the ticks
    assert_eq!(*seen.lock().unwrap(), (0..200).collect::<Vec<_>>());

    // Offline peers fail fast.
    assert!(b.request("no-such-peer", json!({}), WAIT).await.is_err());

    // Permissions are per device, saved, and shown in the peer list.
    assert!(!a.allowed(b.id(), "control"));
    a.set_allow(b.id(), "control", true);
    a.set_allow(b.id(), "photos", true);
    a.set_allow(b.id(), "photos", false);
    assert!(a.allowed(b.id(), "control") && !a.allowed(b.id(), "photos"));
    assert_eq!(a.peers()[0].allow, vec!["control".to_string()]);
    let saved = std::fs::read_to_string(a_dir.join("data/trusted.json")).unwrap();
    assert!(saved.contains("\"control\""));

    // Files a asked b for arrive without a prompt; the ticket works once and only from b.
    let src = b_dir.join("photo.jpg");
    std::fs::write(&src, b"jpeg bytes").unwrap();
    let ticket = a.expect_files(b.id());
    let job = b.send_ticket(a.id(), items_from_paths(&[src.clone()]).unwrap(), Some(ticket.clone())).unwrap();
    wait(&mut b_ev, |v| v.job == job && v.state == TState::Done).await;
    assert_eq!(std::fs::read(a.device_dir(&b.name()).join("photo.jpg")).unwrap(), b"jpeg bytes");
    let again = b.send_ticket(a.id(), items_from_paths(&[src]).unwrap(), Some(ticket)).unwrap();
    wait(&mut a_ev, |v| v.job == again && v.state == TState::Offered).await;

    for d in [a_dir, b_dir] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Minimal HTTP/1.1 client: returns (status, body).
async fn http(url: &str, method: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_at(rest.find('/').unwrap());
    let mut tcp = tokio::net::TcpStream::connect(host).await.unwrap();
    let req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {}\r\n\r\n", body.len());
    tcp.write_all(req.as_bytes()).await.unwrap();
    tcp.write_all(body).await.unwrap();
    let mut resp = Vec::new();
    tcp.read_to_end(&mut resp).await.unwrap();
    let split = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let status = String::from_utf8_lossy(&resp[9..12]).parse().unwrap();
    (status, resp[split + 4..].to_vec())
}

#[tokio::test(flavor = "multi_thread")]
async fn browser_fallback() {
    let (a, mut ev, dir) = node("web").await;
    let shared = dir.join("notes.txt");
    let content: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&shared, &content).unwrap();
    let file = std::fs::File::open(&shared).unwrap();
    let info = a.web_start(vec![WebFile { name: "notes.txt".into(), size: content.len() as u64, file }]).await.unwrap();
    // Tests run on loopback; swap the LAN address for 127.0.0.1 (same port and token).
    let url = info.urls.first().cloned().unwrap_or_default();
    let tail = &url[url.find(':').unwrap() + 3..];
    let base = format!("http://127.0.0.1{}", &tail[tail.find(':').unwrap()..]);

    let (st, page) = http(&base, "GET", b"").await;
    assert_eq!(st, 200);
    assert!(String::from_utf8_lossy(&page).contains("Bun Connect"));
    let (_, list) = http(&format!("{base}list"), "GET", b"").await;
    assert_eq!(serde_json::from_slice::<Value>(&list).unwrap(), json!([{"name": "notes.txt", "size": 700000}]));
    let (st, got) = http(&format!("{base}f/0"), "GET", b"").await;
    assert_eq!((st, got.len()), (200, content.len()));
    assert!(got == content);

    // Upload lands in the download folder under its name, and shows up as a transfer.
    let (st, _) = http(&format!("{base}u/hello%20world.txt"), "PUT", b"hi from a browser").await;
    assert_eq!(st, 200);
    assert_eq!(std::fs::read(a.download_dir().join("Browser/hello world.txt")).unwrap(), b"hi from a browser");
    let done = wait(&mut ev, |v| v.peer == "browser" && v.state == TState::Done).await;
    assert_eq!(done.label, "hello world.txt");
    assert_eq!(done.path.map(std::path::PathBuf::from), Some(a.download_dir().join("Browser/hello world.txt")));

    // Path tricks and a wrong token get nothing.
    assert_eq!(http(&format!("{base}u/..%2F..%2Fevil.txt"), "PUT", b"x").await.0, 400);
    assert!(!dir.join("evil.txt").exists() && !a.download_dir().join("../evil.txt").exists());
    let wrong = base.replace(&base[base.len() - 33..base.len() - 1], &"0".repeat(32));
    assert_eq!(http(&format!("{wrong}list"), "GET", b"").await.0, 404);
    assert_eq!(http(&format!("{base}f/9"), "GET", b"").await.0, 404);

    // Sharing other files keeps the same link.
    let other = dir.join("b.txt");
    std::fs::write(&other, b"bee").unwrap();
    let f = std::fs::File::open(&other).unwrap();
    let again = a.web_start(vec![WebFile { name: "b.txt".into(), size: 3, file: f }]).await.unwrap();
    assert_eq!(again.urls, info.urls);
    assert_eq!(http(&format!("{base}f/0"), "GET", b"").await.1, b"bee");

    // Stopping closes the port.
    a.web_stop();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let host = &base[7..base[7..].find('/').unwrap() + 7];
    assert!(tokio::net::TcpStream::connect(host).await.is_err());

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn nearby_pairing_with_codes() {
    use bun_connect_core::confirm_code;
    let (a, mut a_ev, a_dir) = node("near-a").await;
    let (b, _b_ev, b_dir) = node("near-b").await;
    let (c, _c_ev, c_dir) = node("near-c").await;
    let port = 40_000 + (std::process::id() % 20_000) as u16;
    a.listen_discovery(port).await;

    let found = b.nearby(port, Duration::from_millis(800)).await.unwrap();
    let n = found.iter().find(|n| n.id == a.id()).expect("a should answer discovery").clone();
    assert!(!n.paired && n.name == "near-a" && !n.addr.is_empty());

    // Wait for a's prompt, check the code matches what b shows, then answer.
    async fn ask(rx: &mut UnboundedReceiver<Event>) -> (String, String) {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(Event::PairAsk { id, code, .. }) = rx.recv().await {
                    return (id, code);
                }
            }
        })
        .await
        .expect("no pairing prompt")
    }

    let b2 = b.clone();
    let n2 = n.clone();
    let pairing = tokio::spawn(async move { b2.pair_nearby(&n2).await });
    let (id, code) = ask(&mut a_ev).await;
    assert_eq!(id, b.id());
    assert_eq!(code, confirm_code(b.id(), a.id()), "both screens must show the same code");
    assert_eq!(code.len(), 7);
    a.answer_pair(&id, true);
    let peer = pairing.await.unwrap().unwrap();
    assert_eq!(peer.id, a.id());
    assert!(a.peers().iter().any(|p| p.id == b.id()));
    assert!(b.nearby(port, Duration::from_millis(500)).await.unwrap().iter().any(|x| x.id == a.id() && x.paired));

    // Declined: c stays unpaired.
    let c2 = c.clone();
    let declined = tokio::spawn(async move { c2.pair_nearby(&n).await });
    let (id, _) = ask(&mut a_ev).await;
    a.answer_pair(&id, false);
    assert!(declined.await.unwrap().unwrap_err().contains("declined"));
    assert!(!a.peers().iter().any(|p| p.id == c.id()));

    for d in [a_dir, b_dir, c_dir] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Rename and save folder both survive a restart, and neither overwrites the other.
#[tokio::test(flavor = "multi_thread")]
async fn rename_and_folder_persist() {
    let (a, _ev, dir) = node("rename").await;
    assert!(a.set_name("   ").is_err());
    assert!(a.set_name(&"x".repeat(41)).is_err());
    a.set_name("  Ritu's PC ").unwrap();
    assert_eq!(a.name(), "Ritu's PC");
    a.set_download_dir(dir.join("Elsewhere")).unwrap();
    a.set_name("Desk PC").unwrap();
    drop(a);
    let again = Node::new(&dir.join("data"), dir.join("Downloads"), "default".into(), Arc::new(|_| {})).unwrap();
    assert_eq!(again.name(), "Desk PC");
    assert_eq!(again.download_dir(), dir.join("Elsewhere"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Folder names for devices: safe on every OS, never outside the download folder.
#[tokio::test(flavor = "multi_thread")]
async fn device_folders() {
    let (a, _ev, dir) = node("folders").await;
    let dl = a.download_dir();
    assert_eq!(a.device_dir("Android phone"), dl.join("Android phone"));
    assert_eq!(a.device_dir("Ritu's PC: home"), dl.join("Ritu's PC_ home"));
    assert_eq!(a.device_dir("../../etc"), dl.join(".._.._etc"));
    assert_eq!(a.device_dir(".."), dl.join("Device"));
    assert_eq!(a.device_dir("CON"), dl.join("_CON"));
    assert_eq!(a.device_dir("  "), dl.join("Device"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Typing the 6-digit code another device shows pairs with it; guessing cancels the code.
#[tokio::test(flavor = "multi_thread")]
async fn pair_with_six_digits() {
    let (a, _ae, ad) = node("code-a").await;
    let (b, _be, bd) = node("code-b").await;
    let (c, _ce, cd) = node("code-c").await;
    let port = 40_000 + ((std::process::id() + 7_777) % 20_000) as u16;
    a.listen_discovery(port).await;

    assert!(b.pair_with_code("12345", port).await.unwrap_err().contains("6-digit"));
    assert!(b.pair_with_code("123456", port).await.unwrap_err().contains("showing a code"));

    let code = a.pairing_code().token;
    assert!(code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()));
    let wrong = |c: &str| if c == "000000" { "111111".to_string() } else { "000000".to_string() };
    assert!(b.pair_with_code(&wrong(&code), port).await.unwrap_err().contains("Wrong code"));
    let p = b.pair_with_code(&format!("{} {}", &code[..3], &code[3..]), port).await.unwrap();
    assert_eq!(p.id, a.id());
    assert!(!a.showing_code(), "a code works once");

    // Five wrong guesses cancel the code, so the right one no longer works.
    let code = a.pairing_code().token;
    for _ in 0..5 {
        let _ = c.pair_with_code(&wrong(&code), port).await;
    }
    assert!(!a.showing_code());
    assert!(c.pair_with_code(&code, port).await.is_err());
    assert!(!a.peers().iter().any(|p| p.id == c.id()));

    for d in [ad, bd, cd] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// A paired device that moved (another network, a new address) is found again by discovery.
#[tokio::test(flavor = "multi_thread")]
async fn finds_a_moved_device() {
    let (a, _a_ev, a_dir) = node("moved-a").await;
    let (b, _b_ev, b_dir) = node("moved-b").await;
    let port = 40_000 + (std::process::id() % 20_000) as u16 + 7;
    a.listen_discovery(port).await;
    pair(&a, &b).await;

    // b again, from a copy of its data that only knows a wrong address for a.
    let b2_dir = b_dir.join("b2");
    std::fs::create_dir_all(&b2_dir).unwrap();
    for e in std::fs::read_dir(b_dir.join("data")).unwrap().flatten() {
        std::fs::copy(e.path(), b2_dir.join(e.file_name())).unwrap();
    }
    let path = b2_dir.join("trusted.json");
    let mut trusted: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    trusted[0]["addrs"] = json!(["127.0.0.1:9"]);
    std::fs::write(&path, serde_json::to_vec(&trusted).unwrap()).unwrap();
    let b2 = Node::new(&b2_dir, b_dir.join("Downloads"), "moved-b".into(), Arc::new(|_| {})).unwrap();
    b2.start(0).await.unwrap();
    b2.listen_discovery(port).await; // a holds the port: b2 only asks on it

    let found = tokio::time::timeout(Duration::from_secs(25), async {
        while !b2.peers().iter().any(|p| p.id == a.id() && p.online) {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await;
    assert!(found.is_ok(), "b2 should find a by discovery");
    drop(b);
    for d in [a_dir, b_dir] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Removed on one side: the other side says so instead of reconnecting forever.
#[tokio::test(flavor = "multi_thread")]
async fn shows_when_the_other_side_unpaired() {
    let (a, _a_ev, a_dir) = node("unpair-a").await;
    let (b, _b_ev, b_dir) = node("unpair-b").await;
    pair(&a, &b).await;
    a.forget(&b.id());
    let shown = tokio::time::timeout(Duration::from_secs(25), async {
        while !b.peers().iter().any(|p| p.id == a.id() && p.unpaired && !p.online) {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await;
    assert!(shown.is_ok(), "b should show a as unpaired");
    for d in [a_dir, b_dir] {
        let _ = std::fs::remove_dir_all(d);
    }
}
