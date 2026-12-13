//! Device identity: a self-signed cert made on first run. Its SHA-256 fingerprint is the device id.

use std::{fs, io, path::Path};

pub struct Identity {
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
}

impl Identity {
    /// Load `cert.der` / `key.der` from `dir`, or create and save them.
    pub fn load_or_create(dir: &Path) -> io::Result<Self> {
        let (cert_path, key_path) = (dir.join("cert.der"), dir.join("key.der"));
        if let (Ok(cert_der), Ok(key_der)) = (fs::read(&cert_path), fs::read(&key_path)) {
            return Ok(Self { cert_der, key_der });
        }
        let ck = rcgen::generate_simple_self_signed(vec!["bun-connect".into()])
            .map_err(io::Error::other)?;
        let id = Self {
            cert_der: ck.cert.der().to_vec(),
            key_der: ck.signing_key.serialize_der(),
        };
        fs::create_dir_all(dir)?;
        fs::write(&key_path, &id.key_der)?;
        fs::write(&cert_path, &id.cert_der)?;
        Ok(id)
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.cert_der)
    }
}

/// Lowercase hex SHA-256 of a DER cert.
pub fn fingerprint(cert_der: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, cert_der).as_ref())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_then_reload_keeps_fingerprint() {
        let dir = std::env::temp_dir().join(format!("bunc-id-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let a = Identity::load_or_create(&dir).unwrap();
        let b = Identity::load_or_create(&dir).unwrap();
        assert_eq!(a.fingerprint(), b.fingerprint());
        assert_eq!(a.fingerprint().len(), 64);
        fs::remove_dir_all(&dir).unwrap();
    }
}
