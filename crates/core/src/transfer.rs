//! Reading files to send, writing received files (with resume), and path safety.
//!
//! Received bytes go to a hidden `.name.SIZE.bcpart` file next to the final location and are
//! renamed when complete. If a transfer is interrupted, sending the same file again resumes
//! from what the `.bcpart` already holds.

use crate::conn::{Out, PROGRESS_EVERY};
use crate::node::{Node, TransferView};
use crate::proto::{FileEntry, Message, CHUNK};
use std::io::{self, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::mpsc;

/// One file to send. `path` is the relative name the receiver sees (`/`-separated).
pub struct SendItem {
    pub path: String,
    pub size: u64,
    pub source: Source,
}

pub enum Source {
    Path(PathBuf),
    /// Already-open file (Android content URIs are opened by the app layer).
    File(std::fs::File),
}

/// Expand files and folders into send items. Folders keep their name as the top directory.
pub fn items_from_paths(paths: &[PathBuf]) -> io::Result<Vec<SendItem>> {
    let mut out = Vec::new();
    for p in paths {
        let name = p
            .file_name()
            .ok_or_else(|| io::Error::other(format!("{} has no name", p.display())))?
            .to_string_lossy()
            .into_owned();
        walk(p, name, &mut out, 0)?;
    }
    Ok(out)
}

fn walk(p: &Path, rel: String, out: &mut Vec<SendItem>, depth: usize) -> io::Result<()> {
    let meta = std::fs::metadata(p).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", p.display())))?;
    if meta.is_file() {
        out.push(SendItem { path: rel, size: meta.len(), source: Source::Path(p.to_path_buf()) });
    } else if meta.is_dir() && depth < 32 {
        for e in std::fs::read_dir(p)? {
            let e = e?;
            walk(&e.path(), format!("{rel}/{}", e.file_name().to_string_lossy()), out, depth + 1)?;
        }
    }
    Ok(())
}

/// Short label for a transfer: "photo.jpg", "Photos" (one folder) or "a.txt and 3 more".
pub(crate) fn label(paths: &[&str]) -> String {
    let first = paths.first().copied().unwrap_or("");
    let file = first.rsplit('/').next().unwrap_or(first);
    if paths.len() <= 1 {
        return file.to_string();
    }
    let top = first.split('/').next().unwrap_or(first);
    if first.contains('/') && paths.iter().all(|p| p.split('/').next() == Some(top)) {
        top.to_string()
    } else {
        format!("{file} and {} more", paths.len() - 1)
    }
}

/// Turn a peer-supplied relative path into a safe one, or `None`.
/// Blocks `..`, absolute paths, drive letters and empty parts; makes names valid on Windows.
pub fn safe_rel_path(p: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    let mut depth = 0;
    for comp in p.split(['/', '\\']) {
        if comp.is_empty() || comp == "." || comp == ".." {
            return None;
        }
        let clean: String = comp
            .chars()
            .map(|c| if c.is_control() || r#"<>:"|?*"#.contains(c) { '_' } else { c })
            .collect();
        let clean = clean.trim_end_matches(['.', ' ']); // Windows drops these silently
        if clean.is_empty() {
            return None;
        }
        let stem = clean.split('.').next().unwrap_or("").to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit());
        out.push(if reserved { format!("_{clean}") } else { clean.to_string() });
        depth += 1;
    }
    (depth > 0 && depth <= 64).then_some(out)
}

fn part_path(root: &Path, rel: &Path, size: u64) -> PathBuf {
    let name = rel.file_name().unwrap_or_default().to_string_lossy();
    let dir = rel.parent().map(|p| root.join(p)).unwrap_or_else(|| root.to_path_buf());
    dir.join(format!(".{name}.{size}.bcpart"))
}

/// `name.ext`, else `name (1).ext`, `name (2).ext`, ...
pub(crate) async fn unique(p: &Path) -> PathBuf {
    if fs::metadata(p).await.is_err() {
        return p.to_path_buf();
    }
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 1.. {
        let c = p.with_file_name(format!("{stem} ({n}){ext}"));
        if fs::metadata(&c).await.is_err() {
            return c;
        }
    }
    unreachable!()
}

/// Receiving side of one transfer.
pub(crate) struct Incoming {
    pub view: TransferView,
    pub last_emit: Instant,
    root: PathBuf,
    files: Vec<(u64, PathBuf)>, // (size, safe relative path)
    offsets: Vec<u64>,
    idx: usize,
    cur: Option<fs::File>,
    left: u64,
}

impl Incoming {
    /// Prepare to receive. Returns the resume offset of each file.
    pub async fn open(
        root: PathBuf,
        files: Vec<FileEntry>,
        mut view: TransferView,
    ) -> Result<(Self, Vec<u64>), (TransferView, io::Error)> {
        let mut rel = Vec::with_capacity(files.len());
        let mut offsets = Vec::with_capacity(files.len());
        for f in &files {
            let Some(r) = safe_rel_path(&f.path) else {
                return Err((view, io::Error::other("invalid file name")));
            };
            let off = match fs::metadata(part_path(&root, &r, f.size)).await {
                Ok(m) if m.len() <= f.size => m.len(),
                _ => 0,
            };
            offsets.push(off);
            rel.push((f.size, r));
        }
        view.done = offsets.iter().sum();
        let mut me = Self {
            view,
            last_emit: Instant::now(),
            root,
            files: rel,
            offsets: offsets.clone(),
            idx: 0,
            cur: None,
            left: 0,
        };
        match me.advance().await {
            Ok(()) => Ok((me, offsets)),
            Err(e) => Err((me.view, e)),
        }
    }

    /// Open the next file that still needs bytes; finish files that are already complete.
    async fn advance(&mut self) -> io::Result<()> {
        while self.cur.is_none() && self.idx < self.files.len() {
            let (size, rel) = &self.files[self.idx];
            let part = part_path(&self.root, rel, *size);
            if let Some(dir) = part.parent() {
                fs::create_dir_all(dir).await?;
            }
            let off = self.offsets[self.idx];
            let mut f = fs::OpenOptions::new().create(true).write(true).truncate(false).open(&part).await?;
            f.set_len(off).await?;
            f.seek(SeekFrom::End(0)).await?;
            if off == *size {
                drop(f);
                self.finish_file().await?;
            } else {
                self.left = size - off;
                self.cur = Some(f);
            }
        }
        Ok(())
    }

    async fn finish_file(&mut self) -> io::Result<()> {
        let (size, rel) = &self.files[self.idx];
        let dest = unique(&self.root.join(rel)).await;
        fs::rename(part_path(&self.root, rel, *size), &dest).await?;
        if self.idx == 0 {
            self.view.path = Some(dest.to_string_lossy().into_owned());
        }
        self.idx += 1;
        Ok(())
    }

    pub async fn write(&mut self, d: &[u8]) -> io::Result<()> {
        let f = self.cur.as_mut().ok_or_else(|| io::Error::other("unexpected data"))?;
        if d.len() as u64 > self.left {
            return Err(io::Error::other("more data than announced"));
        }
        f.write_all(d).await?;
        self.left -= d.len() as u64;
        self.view.done += d.len() as u64;
        if self.left == 0 {
            let mut f = self.cur.take().unwrap();
            f.flush().await?;
            drop(f); // must be closed before rename on Windows
            self.finish_file().await?;
            self.advance().await?;
        }
        Ok(())
    }

    pub fn is_complete(&self) -> bool {
        self.idx >= self.files.len()
    }
}

/// Push every file's bytes (from its resume offset) into the connection's data queue.
pub(crate) async fn send_job(
    job: u64,
    items: Vec<SendItem>,
    offsets: Vec<u64>,
    data: mpsc::Sender<Out>,
    cancel: Arc<AtomicBool>,
    mut view: TransferView,
    node: Node,
) -> Result<(), String> {
    let lost = |_| "Connection lost".to_string();
    let mut last = Instant::now();
    for (item, off) in items.into_iter().zip(offsets) {
        if off >= item.size {
            continue;
        }
        let err = |e: io::Error| format!("{}: {e}", item.path);
        let std_file = match item.source {
            Source::Path(p) => std::fs::File::open(p).map_err(err)?,
            Source::File(f) => f,
        };
        let mut f = fs::File::from_std(std_file);
        f.seek(SeekFrom::Start(off)).await.map_err(err)?;
        let mut left = item.size - off;
        while left > 0 {
            if cancel.load(Relaxed) {
                return Err("Cancelled".into());
            }
            let mut buf = vec![0u8; left.min(CHUNK as u64) as usize];
            let n = f.read(&mut buf).await.map_err(err)?;
            if n == 0 {
                return Err(format!("{} got smaller while sending", item.path));
            }
            buf.truncate(n);
            data.send(Out::Data(job, buf)).await.map_err(lost)?;
            left -= n as u64;
            view.done += n as u64;
            if last.elapsed() >= PROGRESS_EVERY {
                last = Instant::now();
                node.emit_transfer(&view);
            }
        }
    }
    data.send(Out::Msg(Message::FileEnd { job })).await.map_err(lost)?;
    node.emit_transfer(&view);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_escapes_and_fixes_windows_names() {
        for bad in ["../x", "a/../../x", "/etc/passwd", "\\\\server\\x", "a//b", "", ".", "a/./b", " . "] {
            assert!(safe_rel_path(bad).is_none(), "{bad:?} should be rejected");
        }
        assert_eq!(safe_rel_path("C:/Windows/x").unwrap(), PathBuf::from("C_").join("Windows").join("x"));
        assert_eq!(safe_rel_path("Photos/a.jpg").unwrap(), PathBuf::from("Photos").join("a.jpg"));
        assert_eq!(safe_rel_path("con.txt").unwrap(), PathBuf::from("_con.txt"));
        assert_eq!(safe_rel_path("COM1").unwrap(), PathBuf::from("_COM1"));
        assert_eq!(safe_rel_path("what?.txt").unwrap(), PathBuf::from("what_.txt"));
        assert_eq!(safe_rel_path("trailing. ").unwrap(), PathBuf::from("trailing"));
    }

    #[test]
    fn labels() {
        assert_eq!(label(&["a.txt"]), "a.txt");
        assert_eq!(label(&["Photos/a.jpg", "Photos/b/c.jpg"]), "Photos");
        assert_eq!(label(&["a.txt", "b.txt", "c.txt"]), "a.txt and 2 more");
    }
}
