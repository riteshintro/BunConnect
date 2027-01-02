//! Wire format. Every frame is `[u32 BE length][u8 kind][payload]` inside TLS.
//! kind 0 = JSON `Message`, kind 1 = file data `[u64 BE job][bytes]`, kind 2 = live video `[bytes]`.
//! Older builds close the connection on kind 2: send it only to a device that asked for it.

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// One file in a transfer. `path` is relative, `/`-separated, and includes the file name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Message {
    /// First message each way. `token` only when pairing via QR.
    Hello {
        name: String,
        platform: String,
        ver: String,
        port: u16,
        hosts: Vec<String>,
        token: Option<String>,
        /// Unpaired and no token: ask the user to allow pairing (codes shown on both screens).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        ask: bool,
    },
    Error { msg: String },
    Ping,

    /// Sender -> receiver. `ticket` marks files the receiver asked for, which it accepts unasked.
    FileOffer {
        job: u64,
        files: Vec<FileEntry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ticket: Option<String>,
    },
    /// Receiver -> sender. Bytes already on disk per file (resume).
    FileAccept { job: u64, offsets: Vec<u64> },
    FileReject { job: u64 },
    /// Sender -> receiver, after the last data chunk.
    FileEnd { job: u64 },
    /// Receiver -> sender: every file saved.
    FileDone { job: u64 },
    /// Either way.
    FileCancel { job: u64, reason: String },

    /// App features (remote input, media, notifications, photos). The core only routes them.
    /// `id` 0 = fire and forget, handled in order; otherwise answered by an `ExtReply`.
    Ext { id: u64, v: serde_json::Value },
    ExtReply {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ok: Option<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        err: Option<String>,
    },
}

/// Big enough for a 50k-file offer list.
pub const MAX_FRAME: usize = 16 << 20;
pub const CHUNK: usize = 128 * 1024;

pub enum Frame {
    Msg(Message),
    Data(u64, Vec<u8>),
    Video(Vec<u8>),
}

pub async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, m: &Message) -> std::io::Result<()> {
    write_frame(w, 0, &[&serde_json::to_vec(m)?]).await
}

pub async fn write_data<W: AsyncWrite + Unpin>(w: &mut W, job: u64, data: &[u8]) -> std::io::Result<()> {
    write_frame(w, 1, &[&job.to_be_bytes(), data]).await
}

pub async fn write_video<W: AsyncWrite + Unpin>(w: &mut W, data: &[u8]) -> std::io::Result<()> {
    write_frame(w, 2, &[data]).await
}

async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, kind: u8, parts: &[&[u8]]) -> std::io::Result<()> {
    let len = 1 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut buf = Vec::with_capacity(4 + len);
    buf.extend_from_slice(&(len as u32).to_be_bytes());
    buf.push(kind);
    for p in parts {
        buf.extend_from_slice(p);
    }
    w.write_all(&buf).await?;
    w.flush().await
}

pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<Frame> {
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    let len = r.read_u32().await? as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(bad("bad frame length"));
    }
    let mut buf = vec![0; len];
    r.read_exact(&mut buf).await?;
    match buf[0] {
        0 => Ok(Frame::Msg(serde_json::from_slice(&buf[1..])?)),
        1 if len >= 9 => {
            let job = u64::from_be_bytes(buf[1..9].try_into().unwrap());
            Ok(Frame::Data(job, buf.split_off(9)))
        }
        2 => Ok(Frame::Video(buf.split_off(1))),
        _ => Err(bad("bad frame kind")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_tagged() {
        let m = Message::FileDone { job: 7 };
        let s = serde_json::to_string(&m).unwrap();
        assert_eq!(s, r#"{"t":"file_done","job":7}"#);
        assert_eq!(serde_json::from_str::<Message>(&s).unwrap(), m);
        // Offers from older builds (no ticket) still parse, and no ticket isn't sent.
        let old = r#"{"t":"file_offer","job":1,"files":[]}"#;
        let m: Message = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&m).unwrap(), old);
    }

    #[tokio::test]
    async fn frames_roundtrip_and_reject_oversize() {
        let mut buf = Vec::new();
        write_msg(&mut buf, &Message::Ping).await.unwrap();
        write_data(&mut buf, 42, b"hello").await.unwrap();
        write_video(&mut buf, b"picture").await.unwrap();
        let mut r = &buf[..];
        assert!(matches!(read_frame(&mut r).await.unwrap(), Frame::Msg(Message::Ping)));
        match read_frame(&mut r).await.unwrap() {
            Frame::Data(42, d) => assert_eq!(d, b"hello"),
            _ => panic!("expected data"),
        }
        assert!(matches!(read_frame(&mut r).await.unwrap(), Frame::Video(d) if d == b"picture"));
        let huge = ((MAX_FRAME + 1) as u32).to_be_bytes();
        assert!(read_frame(&mut &huge[..]).await.is_err());
    }
}
