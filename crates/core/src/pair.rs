//! QR pairing payload: `bunc://pair?h=ip1,ip2&p=47800&f=<fingerprint>&t=<token>&n=<name>`.

use crate::identity::hex;
use ring::rand::{SecureRandom, SystemRandom};

#[derive(Debug, Clone, PartialEq)]
pub struct PairInfo {
    pub hosts: Vec<String>,
    pub port: u16,
    /// SHA-256 hex of the listening device's cert. Dialer must pin it.
    pub fingerprint: String,
    /// One-time pairing token.
    pub token: String,
    pub name: String,
}

const PREFIX: &str = "bunc://pair?";

impl PairInfo {
    pub fn to_uri(&self) -> String {
        format!(
            "{PREFIX}h={}&p={}&f={}&t={}&n={}",
            self.hosts.join(","),
            self.port,
            self.fingerprint,
            self.token,
            pct_encode(&self.name)
        )
    }

    pub fn parse(uri: &str) -> Result<Self, String> {
        let query = uri.strip_prefix(PREFIX).ok_or("not a Bun Connect pairing code")?;
        let (mut h, mut p, mut f, mut t, mut n) = (None, None, None, None, None);
        for kv in query.split('&') {
            let (k, v) = kv.split_once('=').ok_or("malformed pairing code")?;
            match k {
                "h" => h = Some(v),
                "p" => p = Some(v),
                "f" => f = Some(v),
                "t" => t = Some(v),
                "n" => n = Some(v),
                _ => {} // ignore unknown keys from newer versions
            }
        }
        let hosts: Vec<String> = h
            .ok_or("missing hosts")?
            .split(',')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        if hosts.is_empty() {
            return Err("missing hosts".into());
        }
        let fingerprint = f.ok_or("missing fingerprint")?;
        if fingerprint.len() != 64 || !fingerprint.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("bad fingerprint".into());
        }
        Ok(Self {
            hosts,
            port: p.ok_or("missing port")?.parse().map_err(|_| "bad port")?,
            fingerprint: fingerprint.to_ascii_lowercase(),
            token: t.ok_or("missing token")?.to_string(),
            name: pct_decode(n.unwrap_or(""))?,
        })
    }
}

/// Random 6-digit pairing code ("042917"). Short enough to type; a few wrong tries cancel it.
pub fn new_code() -> String {
    loop {
        let mut b = [0u8; 4];
        SystemRandom::new().fill(&mut b).expect("OS RNG");
        let n = u32::from_le_bytes(b);
        if n < 4_294_000_000 {
            return format!("{:06}", n % 1_000_000); // below a multiple of 10^6: no digit is likelier
        }
    }
}

/// Random 128-bit token, hex.
pub fn new_token() -> String {
    let mut buf = [0u8; 16];
    SystemRandom::new().fill(&mut buf).expect("OS RNG");
    hex(&buf)
}

pub(crate) fn pct_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn pct_decode(s: &str) -> Result<String, String> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex: String = bytes.by_ref().take(2).map(char::from).collect();
            out.push(u8::from_str_radix(&hex, 16).map_err(|_| "bad name encoding")?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).map_err(|_| "bad name encoding".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PairInfo {
        PairInfo {
            hosts: vec!["192.168.1.5".into(), "10.0.0.3".into()],
            port: 47800,
            fingerprint: "ab".repeat(32),
            token: new_token(),
            name: "Desk PC & Ñoño ☕".into(),
        }
    }

    #[test]
    fn uri_roundtrip() {
        let info = sample();
        assert_eq!(PairInfo::parse(&info.to_uri()).unwrap(), info);
    }

    #[test]
    fn rejects_bad_input() {
        let ok = sample().to_uri();
        assert!(PairInfo::parse("https://evil.example").is_err());
        assert!(PairInfo::parse(&ok.replace(&"ab".repeat(32), "zz")).is_err());
        assert!(PairInfo::parse(&ok.replace("p=47800", "p=99999")).is_err());
        assert!(PairInfo::parse("bunc://pair?p=1&f=x&t=y").is_err());
    }

    #[test]
    fn tokens_are_unique_hex() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
    }
}
