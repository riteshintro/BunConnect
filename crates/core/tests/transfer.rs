//! End-to-end over loopback: pair two nodes, reject a bad code, send files + a folder,
//! resume a partial file, and decline an offer.

use bun_connect_core::{items_from_paths, Event, Node, TState, TransferView};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bunc-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

async fn node(name: &str) -> (Node, UnboundedReceiver<Event>, PathBuf) {
    let dir = tmp(name);
    let (tx, rx) = unbounded_channel();
    let n = Node::new(&dir.join("data"), dir.join("Downloads"), name.into(), Arc::new(move |e| {
        let _ = tx.send(e);
    }))
    .unwrap();
    n.start(0).await.unwrap();
    (n, rx, dir)
}

/// Wait for a transfer event matching `f`.
async fn wait(rx: &mut UnboundedReceiver<Event>, f: impl Fn(&TransferView) -> bool) -> TransferView {
    tokio::time::timeout(Duration::from_secs(20), async {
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

fn code_for(n: &Node) -> String {
    let mut c = n.pairing_code();
    c.hosts = vec!["127.0.0.1".into()];
    c.to_uri()
}

fn data(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
}

fn read(p: &Path) -> Vec<u8> {
    std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[tokio::test(flavor = "multi_thread")]
async fn pair_send_resume_decline() {
    let (a, mut a_ev, a_dir) = node("a").await;
    let (b, mut b_ev, b_dir) = node("b").await;
    let (c, _c_ev, _) = node("c").await;

    // Pairing: a wrong token is refused, the right one works, and it is single-use.
    let mut bad = a.pairing_code();
    bad.hosts = vec!["127.0.0.1".into()];
    bad.token = "00".repeat(16);
    assert!(b.pair(&bad.to_uri()).await.unwrap_err().contains("Wrong code"));
    let code = code_for(&a);
    let peer = b.pair(&code).await.unwrap();
    assert_eq!(peer.name, "a");
    assert!(c.pair(&code).await.is_err(), "token must be single-use");
    assert!(a.peers().iter().any(|p| p.id == b.id() && p.online));
    assert!(!a.peers().iter().any(|p| p.id == c.id()), "unpaired device must not be trusted");

    // Files to send: a 3 MB file (first 1 MB already received earlier), a folder, an empty file.
    let src = b_dir.join("src");
    std::fs::create_dir_all(src.join("Album/Sub")).unwrap();
    let big = data(3 * 1024 * 1024 + 123, 7);
    std::fs::write(src.join("big.bin"), &big).unwrap();
    std::fs::write(src.join("Album/one.txt"), b"one").unwrap();
    std::fs::write(src.join("Album/Sub/two.txt"), data(200_000, 3)).unwrap();
    std::fs::write(src.join("empty.txt"), b"").unwrap();
    let dl = a.device_dir(&b.name()); // each device's files go to its own folder
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join(format!(".big.bin.{}.bcpart", big.len())), &big[..1024 * 1024]).unwrap();
    std::fs::write(dl.join("empty.txt"), b"existing").unwrap(); // name clash -> "empty (1).txt"

    let items = items_from_paths(&[src.join("big.bin"), src.join("Album"), src.join("empty.txt")]).unwrap();
    assert_eq!(items.len(), 4);
    let job = b.send(a.id(), items).unwrap();

    let offer = wait(&mut a_ev, |v| v.job == job && v.state == TState::Offered).await;
    assert!(offer.incoming && offer.count == 4);
    a.respond(b.id(), job, true).unwrap();
    let started = wait(&mut a_ev, |v| v.job == job && v.state == TState::Active).await;
    assert_eq!(started.done, 1024 * 1024, "receiver must resume from the .bcpart");
    let got = wait(&mut a_ev, |v| v.job == job && v.state == TState::Done).await;
    let sent = wait(&mut b_ev, |v| v.job == job && v.state != TState::Waiting && v.state != TState::Active).await;
    assert_eq!(sent.state, TState::Done, "sender error: {:?}", sent.error);
    // History can show the first file on each side.
    assert_eq!(got.path.map(PathBuf::from), Some(dl.join("big.bin")));
    assert_eq!(sent.path.map(PathBuf::from), Some(src.join("big.bin")));

    assert_eq!(read(&dl.join("big.bin")), big);
    assert_eq!(read(&dl.join("Album/one.txt")), b"one");
    assert_eq!(read(&dl.join("Album/Sub/two.txt")), data(200_000, 3));
    assert_eq!(read(&dl.join("empty (1).txt")), b"");
    assert_eq!(read(&dl.join("empty.txt")), b"existing");
    assert!(!dl.join(format!(".big.bin.{}.bcpart", big.len())).exists());

    // Declining tells the sender.
    let job2 = b.send(a.id(), items_from_paths(&[src.join("Album/one.txt")]).unwrap()).unwrap();
    wait(&mut a_ev, |v| v.job == job2 && v.state == TState::Offered).await;
    a.respond(b.id(), job2, false).unwrap();
    wait(&mut b_ev, |v| v.job == job2 && v.state == TState::Declined).await;

    // Auto-accept skips the prompt.
    a.set_auto_accept(b.id(), true);
    let job3 = b.send(a.id(), items_from_paths(&[src.join("Album/one.txt")]).unwrap()).unwrap();
    wait(&mut b_ev, |v| v.job == job3 && v.state == TState::Done).await;
    assert_eq!(read(&dl.join("one.txt")), b"one");
    // A renamed file: the path is where it really went.
    let job4 = b.send(a.id(), items_from_paths(&[src.join("Album/one.txt")]).unwrap()).unwrap();
    let got = wait(&mut a_ev, |v| v.job == job4 && v.state == TState::Done).await;
    assert_eq!(got.path.map(PathBuf::from), Some(dl.join("one (1).txt")));

    // Forgetting drops the link, and the forgotten side can't reconnect.
    a.forget(b.id());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(b.send(a.id(), items_from_paths(&[src.join("Album/one.txt")]).unwrap()).is_err());

    for d in [a_dir, b_dir] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Throughput over loopback (TLS, framing, disk; no Wi-Fi). Run on demand:
/// `cargo test --release --test transfer -- --ignored --nocapture speed`
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn speed() {
    let (a, _a_ev, a_dir) = node("speed-a").await;
    let (b, mut b_ev, b_dir) = node("speed-b").await;
    b.pair(&code_for(&a)).await.unwrap();
    a.set_auto_accept(b.id(), true);
    let src = b_dir.join("big.bin");
    // Zeros with no disk writes: NTFS/ext4 read unwritten space back without touching the disk.
    std::fs::File::create(&src).unwrap().set_len(1 << 30).unwrap();
    let t = std::time::Instant::now();
    let job = b.send(a.id(), items_from_paths(&[src]).unwrap()).unwrap();
    let end = tokio::time::timeout(Duration::from_secs(300), async {
        loop {
            if let Some(Event::Transfer(v)) = b_ev.recv().await {
                if v.job == job && matches!(v.state, TState::Done | TState::Failed) {
                    return v;
                }
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(end.state, TState::Done, "{:?}", end.error);
    let s = t.elapsed().as_secs_f64();
    println!("1 GiB in {s:.2} s = {:.0} MB/s", (1u64 << 30) as f64 / s / 1e6);
    for d in [a_dir, b_dir] {
        let _ = std::fs::remove_dir_all(d);
    }
}
