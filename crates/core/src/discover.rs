//! Finding Bun Connect devices on the same Wi-Fi without a QR code, and pairing with them after
//! the user checks that both screens show the same 6-digit code (like Bluetooth pairing).
//!
//! Discovery is plain UDP broadcast and proves nothing: anyone on the network can answer. The
//! code is what protects pairing. It is derived from both devices' certificate fingerprints, so a
//! device in the middle would make the two screens show different codes.

use crate::node::{Event, Node};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::sync::oneshot;

/// UDP port devices answer discovery on. (47801 clashed with TwinDesk, which some phones have.)
pub const DISCOVERY_PORT: u16 = 29483;
const QUERY: &[u8] = b"BUNC?1";
/// How long the other device's user has to tap Allow.
pub(crate) const ASK_TIMEOUT: Duration = Duration::from_secs(60);

/// With no shared Wi-Fi, a phone hosts a Wi-Fi Direct network named `DIRECT-bc-<name> <tag>`.
pub const DIRECT_PREFIX: &str = "DIRECT-bc-";

/// That network's password, from its name, so other devices join with nothing to type
/// (the phone app, Bunc.kt `directPass`, makes the same one).
// ponytail: anyone with Bun Connect nearby can join the network while the phone shows it; the
// devices on it are still guarded by pairing (Allow + matching code) and TLS. Swap the secret
// over Bluetooth LE if the network itself must be private.
pub fn direct_pass(ssid: &str) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, format!("bunc-direct\n{ssid}").as_bytes());
    d.as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Nearby {
    pub id: String,
    pub name: String,
    pub platform: String,
    /// "ip:port" to dial.
    #[serde(default)]
    pub addr: String,
    /// Already paired with this device.
    #[serde(default)]
    pub paired: bool,
    /// Showing a pairing code right now (Pair → My code is open on it).
    #[serde(default)]
    pub pairing: bool,
}

#[derive(Serialize, Deserialize)]
struct Reply {
    id: String,
    name: String,
    platform: String,
    port: u16,
    #[serde(default)]
    pairing: bool,
}

/// The 6 digits both screens show while pairing, from both fingerprints (order doesn't matter).
pub fn confirm_code(a: &str, b: &str) -> String {
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    let d = ring::digest::digest(&ring::digest::SHA256, format!("bunc-pair\n{lo}\n{hi}").as_bytes());
    let n = u32::from_be_bytes(d.as_ref()[..4].try_into().unwrap()) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// Directed broadcast address of every private IPv4 interface, plus the global one.
fn targets(port: u16) -> Vec<SocketAddr> {
    let mut out = vec![SocketAddr::new(Ipv4Addr::BROADCAST.into(), port), SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port)];
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        if let if_addrs::IfAddr::V4(v4) = i.addr {
            if v4.ip.is_private() {
                let b = Ipv4Addr::from(u32::from(v4.ip) | !u32::from(v4.netmask));
                out.push(SocketAddr::new(b.into(), port));
            }
        }
    }
    out
}

pub(crate) struct PairAsk {
    pub answer: oneshot::Sender<bool>,
    pub at: Instant,
}

impl Node {
    /// Answer discovery queries on `port` (normally `DISCOVERY_PORT`). While the port is taken,
    /// e.g. by another copy of the app, it tries again every 10 s.
    pub async fn listen_discovery(&self, port: u16) {
        self.0.disc_port.store(port, std::sync::atomic::Ordering::Relaxed);
        let n = self.clone();
        tokio::spawn(async move {
            let sock = loop {
                match UdpSocket::bind(("0.0.0.0", port)).await {
                    Ok(s) => break s,
                    Err(_) => tokio::time::sleep(Duration::from_secs(10)).await,
                }
            };
            let mut buf = [0u8; 64];
            loop {
                let Ok((len, from)) = sock.recv_from(&mut buf).await else { continue };
                if &buf[..len] != QUERY {
                    continue;
                }
                let r = Reply { id: n.id().into(), name: n.name(), platform: std::env::consts::OS.into(), port: n.port(), pairing: n.showing_code() };
                let _ = sock.send_to(&serde_json::to_vec(&r).unwrap_or_default(), from).await;
            }
        });
    }

    /// Ask the network who's there, for `wait`. Leaves out this device.
    pub async fn nearby(&self, port: u16, wait: Duration) -> std::io::Result<Vec<Nearby>> {
        let sock = UdpSocket::bind(("0.0.0.0", 0)).await?;
        sock.set_broadcast(true)?;
        for t in targets(port) {
            let _ = sock.send_to(QUERY, t).await; // some targets fail (no route); fine
        }
        let mut found: HashMap<String, Nearby> = HashMap::new();
        let end = tokio::time::Instant::now() + wait;
        let mut buf = [0u8; 1024];
        while let Ok(Ok((len, from))) = tokio::time::timeout_at(end, sock.recv_from(&mut buf)).await {
            let Ok(r) = serde_json::from_slice::<Reply>(&buf[..len]) else { continue };
            if r.id == self.id() || r.id.len() != 64 {
                continue;
            }
            // Prefer a LAN address over loopback when one device answers on both.
            let ip = from.ip();
            let better = found.get(&r.id).is_none_or(|old| old.addr.starts_with("127.") && !ip.is_loopback());
            if better {
                let paired = self.peers().iter().any(|p| p.id == r.id);
                let addr = SocketAddr::new(ip, r.port).to_string();
                found.insert(r.id.clone(), Nearby { id: r.id, name: r.name, platform: r.platform, addr, paired, pairing: r.pairing });
            }
        }
        let mut v: Vec<Nearby> = found.into_values().collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(v)
    }

    /// Pair with a device found by `nearby`. Waits until its user allows it (up to a minute).
    /// Show `confirm_code(self.id(), &n.id)` meanwhile.
    pub async fn pair_nearby(&self, n: &Nearby) -> Result<crate::PeerView, String> {
        self.dial_ask(&n.addr, &n.id).await?;
        self.peers().into_iter().find(|p| p.id == n.id).ok_or_else(|| "Paired device was removed".into())
    }

    /// Pair by typing the 6-digit code another device shows: find the devices on this Wi-Fi
    /// that are showing a code, and offer it to them.
    // ponytail: the code isn't bound to the certificate, so on a hostile network a device that
    // answers discovery first could take the code; the QR code (which pins the certificate) or
    // Nearby's matching codes are the safe ways there.
    pub async fn pair_with_code(&self, code: &str, port: u16) -> Result<crate::PeerView, String> {
        let code: String = code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
        if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
            return Err("Enter the 6-digit code shown on the other device.".into());
        }
        let found = self.nearby(port, Duration::from_millis(1500)).await.map_err(|e| e.to_string())?;
        let showing: Vec<Nearby> = found.into_iter().filter(|n| n.pairing && !n.paired).collect();
        if showing.is_empty() {
            return Err("No device on this Wi-Fi is showing a code. On the other device open Pair → My code.".into());
        }
        let mut last = String::new();
        for n in showing {
            match self.dial(&n.addr, &n.id, Some(code.clone())).await {
                Ok(()) => return self.peers().into_iter().find(|p| p.id == n.id).ok_or_else(|| "Paired device was removed".into()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// The user's answer to an `Event::PairAsk`.
    pub fn answer_pair(&self, id: &str, accept: bool) {
        if let Some(a) = self.lock().asks.remove(id) {
            let _ = a.answer.send(accept);
        }
    }

    /// Someone unknown wants to pair: ask the user. One question at a time.
    pub(crate) async fn ask_pair(&self, peer: &str, name: &str, platform: &str) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        {
            let mut st = self.lock();
            st.asks.retain(|_, a| a.at.elapsed() < ASK_TIMEOUT);
            if !st.asks.is_empty() {
                return Err("The other device is busy with another pairing request. Try again in a minute.".into());
            }
            st.asks.insert(peer.to_string(), PairAsk { answer: tx, at: Instant::now() });
        }
        let code = confirm_code(self.id(), peer);
        self.emit(Event::PairAsk { id: peer.into(), name: name.into(), platform: platform.into(), code });
        let ok = matches!(tokio::time::timeout(ASK_TIMEOUT, rx).await, Ok(Ok(true)));
        self.lock().asks.remove(peer);
        if ok {
            Ok(())
        } else {
            Err("Pairing was declined on the other device.".into())
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn direct_pass_is_stable() {
        // Bunc.kt directPass must make the same one (seen working when the PC joins a phone).
        assert_eq!(super::direct_pass("DIRECT-bc-Phone 1a2b"), "6f5501f1836b78b1");
    }
}
