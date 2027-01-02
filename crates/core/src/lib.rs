//! Shared core for Bun Connect. Runs on desktop and Android (no Tauri dependency).

mod conn;
pub mod discover;
pub mod identity;
pub mod node;
pub mod pair;
pub mod proto;
mod tls;
pub mod transfer;
pub mod web;

pub use discover::{confirm_code, direct_pass, Nearby, DIRECT_PREFIX, DISCOVERY_PORT};
pub use node::{Event, ExtHandler, Node, PeerView, TState, TransferView, VideoHandler};
pub use transfer::{items_from_paths, SendItem, Source};
pub use web::{WebFile, WebInfo};

/// Default TCP port a device listens on.
pub const DEFAULT_PORT: u16 = 47800;

/// Private LAN IPv4 addresses (skips loopback, link-local and public ones).
pub fn lan_hosts() -> Vec<String> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            std::net::IpAddr::V4(v4) if v4.is_private() => Some(v4.to_string()),
            _ => None,
        })
        .collect()
}
