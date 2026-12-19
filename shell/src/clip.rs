//! Shared clipboard between devices that both turned on "Share clipboard" for each other.
//!
//! PC: whatever is copied (text, or a picture up to 10 MB) goes to those devices, and what they
//! send lands on this PC's clipboard. Copies a password manager marks private stay here.
//! Phone: Android lets apps read the clipboard only while on screen, so the phone sends with the
//! "Send clipboard" quick setting tile; what PCs send is put on its clipboard.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use crate::features::Feat;

type R<T> = Result<T, String>;

const MAX_IMG: usize = 10 << 20;
#[cfg(windows)]
const MAX_TEXT: usize = 1 << 20;

/// Hash of the last clipboard we sent or received: never send it (back) twice. Stops two PCs
/// from bouncing one copy between them.
static LAST: Mutex<u64> = Mutex::new(0);

/// The PC clipboard's change counter right after we last wrote to it: the watcher skips that
/// change. (Reading a picture back doesn't give the same bytes: Windows pads clipboard memory.)
#[cfg(windows)]
static OWN: Mutex<u32> = Mutex::new(0);

fn hash(b: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

/// True the first time this content is seen.
fn fresh(b: &[u8]) -> bool {
    let h = hash(b);
    let mut last = LAST.lock().unwrap();
    std::mem::replace(&mut *last, h) != h
}

/// Send to every connected device we share the clipboard with. Returns their names.
pub fn broadcast(f: &Feat, v: &Value) -> Vec<String> {
    f.node
        .peers()
        .into_iter()
        .filter(|p| p.online && p.allow.iter().any(|a| a == "clipboard"))
        .filter(|p| f.node.notify(&p.id, v.clone()).is_ok())
        .map(|p| p.name)
        .collect()
}

/// "clip_sync" from a device we share with (already checked): put it on our clipboard.
pub fn receive(v: &Value) -> R<Value> {
    if let Some(t) = v["text"].as_str() {
        fresh(t.as_bytes());
        return set_text(t).map(|_| Value::Null);
    }
    let img = B64.decode(v["img"].as_str().ok_or("Bad request")?).map_err(|e| e.to_string())?;
    if img.len() > MAX_IMG {
        return Err("Picture too big".into());
    }
    fresh(&img);
    set_image(&img, v["mime"].as_str().unwrap_or("image/png")).map(|_| Value::Null)
}

// ---------------------------------------------------------------- PC

/// Watch the PC's clipboard and send new copies to the devices we share it with.
#[cfg(windows)]
pub fn watch(f: std::sync::Arc<Feat>) {
    let mut seq = clipboard_win::raw::seq_num();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(700));
        let own = OWN.lock().unwrap();
        let now = clipboard_win::raw::seq_num();
        if now == seq {
            continue;
        }
        seq = now;
        if now.map(|n| n.get()) == Some(*own) {
            continue;
        }
        drop(own);
        let sharing = f.node.peers().iter().any(|p| p.online && p.allow.iter().any(|a| a == "clipboard"));
        if let Some(v) = sharing.then(read).flatten() {
            broadcast(&f, &v);
        }
    }
}

/// What's on the clipboard now, unless it's private, empty, too big or already sent.
#[cfg(windows)]
fn read() -> Option<Value> {
    use clipboard_win::{formats, raw};
    let _open = clipboard_win::Clipboard::new_attempts(10).ok()?;
    let fmt = |name: &str| raw::register_format(name).map(|f| f.get()).filter(|f| raw::is_format_avail(*f));
    // Password managers mark their copies with these.
    if fmt("ExcludeClipboardContentFromMonitorProcessing").is_some() || fmt("Clipboard Viewer Ignore").is_some() {
        return None;
    }
    if let Some(f) = fmt("CanIncludeInClipboardHistory") {
        let mut v = vec![];
        if raw::get_vec(f, &mut v).is_ok() && v.starts_with(&[0, 0, 0, 0]) {
            return None;
        }
    }
    if raw::is_format_avail(formats::CF_UNICODETEXT) {
        let mut b = vec![];
        raw::get_string(&mut b).ok()?;
        let s = String::from_utf8(b).ok()?;
        return (!s.trim().is_empty() && s.len() <= MAX_TEXT && fresh(s.as_bytes())).then(|| json!({"op": "clip_sync", "text": s}));
    }
    let mut data = vec![];
    let mime = if let Some(f) = fmt("PNG") {
        raw::get_vec(f, &mut data).ok()?;
        "image/png"
    } else if raw::is_format_avail(formats::CF_DIB) {
        raw::get_bitmap(&mut data).ok()?;
        "image/bmp"
    } else {
        return None;
    };
    (data.len() <= MAX_IMG && fresh(&data)).then(|| json!({"op": "clip_sync", "img": B64.encode(&data), "mime": mime}))
}

#[cfg(windows)]
fn set_text(t: &str) -> R<()> {
    let mut own = OWN.lock().unwrap();
    clipboard_win::set_clipboard_string(t).map_err(|e| e.to_string())?;
    *own = clipboard_win::raw::seq_num().map_or(0, |n| n.get());
    Ok(())
}

/// Put `t` in the focused app by pasting it (`ctrl_v` presses the keys), then put back what was on the
/// clipboard. Typing it key by key isn't reliable: other apps' keyboard hooks (dictation, text
/// expanders) drop or reorder injected keys. Kept out of clipboard history and clipboard sharing.
#[cfg(windows)]
pub fn paste(t: &str, ctrl_v: impl FnOnce() -> R<()>) -> R<()> {
    use clipboard_win::raw;
    // Handles to GDI objects, not memory: can't be copied (Windows rebuilds the bitmap from CF_DIB).
    const HANDLES: &[u32] = &[2, 3, 9, 14, 0x80, 0x82, 0x83, 0x8E];
    let mut own = OWN.lock().unwrap();
    let saved: Vec<(u32, Vec<u8>)> = {
        let _open = clipboard_win::Clipboard::new_attempts(10).map_err(|e| e.to_string())?;
        let formats: Vec<u32> = raw::EnumFormats::new().filter(|f| !HANDLES.contains(f)).collect();
        let saved = formats
            .into_iter()
            .filter_map(|f| {
                let mut b = vec![];
                raw::get_vec(f, &mut b).ok().map(|_| (f, b))
            })
            .collect();
        raw::set_string(t).map_err(|e| e.to_string())?;
        for (name, v) in [("ExcludeClipboardContentFromMonitorProcessing", &[][..]), ("CanIncludeInClipboardHistory", &[0; 4][..]), ("CanUploadToCloudClipboard", &[0; 4][..])] {
            if let Some(f) = raw::register_format(name) {
                let _ = raw::set_without_clear(f.get(), v);
            }
        }
        saved
    };
    let ours = raw::seq_num().map_or(0, |n| n.get());
    *own = ours;
    let r = ctrl_v();
    // The app reads the clipboard when it handles Ctrl+V, a little later.
    std::thread::sleep(std::time::Duration::from_millis(400));
    // Unless something else was copied meanwhile.
    if raw::seq_num().map_or(0, |n| n.get()) == ours {
        if let Ok(_open) = clipboard_win::Clipboard::new_attempts(10) {
            let _ = raw::empty();
            for (f, b) in &saved {
                let _ = raw::set_without_clear(*f, b);
            }
        }
        *own = raw::seq_num().map_or(0, |n| n.get());
    }
    r
}

/// A picture as a bitmap (every app pastes that) plus PNG (keeps transparency).
#[cfg(windows)]
fn set_image(img: &[u8], mime: &str) -> R<()> {
    use clipboard_win::raw;
    let bmp = if mime == "image/bmp" { img.to_vec() } else { png_to_bmp(img)? };
    let mut own = OWN.lock().unwrap();
    {
        let _open = clipboard_win::Clipboard::new_attempts(10).map_err(|e| e.to_string())?;
        raw::set_bitmap(&bmp).map_err(|e| e.to_string())?;
        if mime == "image/png" {
            if let Some(f) = raw::register_format("PNG") {
                let _ = raw::set_without_clear(f.get(), img);
            }
        }
    }
    *own = raw::seq_num().map_or(0, |n| n.get());
    Ok(())
}

/// PNG to a top-down 32-bit BMP file.
#[cfg(not(target_os = "android"))]
#[cfg_attr(not(windows), allow(dead_code))]
fn png_to_bmp(png: &[u8]) -> R<Vec<u8>> {
    let mut d = png::Decoder::new(std::io::Cursor::new(png));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; r.output_buffer_size().ok_or("Picture too big")?];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h, ch) = (info.width as usize, info.height as usize, info.color_type.samples());
    let mut px = Vec::with_capacity(w * h * 4);
    for row in buf.chunks(info.line_size).take(h) {
        for p in row[..w * ch].chunks(ch) {
            let (r, g, b, a) = match ch {
                1 => (p[0], p[0], p[0], 255),
                2 => (p[0], p[0], p[0], p[1]),
                3 => (p[0], p[1], p[2], 255),
                _ => (p[0], p[1], p[2], p[3]),
            };
            px.extend_from_slice(&[b, g, r, a]);
        }
    }
    let mut out = Vec::with_capacity(54 + px.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + px.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes()); // negative: rows top to bottom
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    out.extend_from_slice(&px);
    Ok(out)
}

// ---------------------------------------------------------------- phone

#[cfg(target_os = "android")]
fn set_text(t: &str) -> R<()> {
    crate::android::call(&json!({"op": "clip_set", "text": t})).map(|_| ())
}

#[cfg(target_os = "android")]
fn set_image(img: &[u8], mime: &str) -> R<()> {
    crate::android::call(&json!({"op": "clip_set", "img": B64.encode(img), "mime": mime})).map(|_| ())
}

#[cfg(all(not(windows), not(target_os = "android")))]
fn set_text(_: &str) -> R<()> {
    Err("Only on Windows for now".into())
}

#[cfg(all(not(windows), not(target_os = "android")))]
fn set_image(_: &[u8], _: &str) -> R<()> {
    Err("Only on Windows for now".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pasting leaves the clipboard as it was (the user's own clipboard is put back after).
    #[test]
    #[cfg(windows)]
    fn paste_puts_the_clipboard_back() {
        let before: Option<String> = clipboard_win::get_clipboard_string().ok();
        clipboard_win::set_clipboard_string("kept by the test").unwrap();
        let mut seen = String::new();
        paste("pasted by the test", || {
            seen = clipboard_win::get_clipboard_string().unwrap();
            Ok(())
        })
        .unwrap();
        let after: String = clipboard_win::get_clipboard_string().unwrap();
        if let Some(b) = before {
            let _ = clipboard_win::set_clipboard_string(&b);
        }
        assert_eq!(seen, "pasted by the test");
        assert_eq!(after, "kept by the test");
    }

    #[test]
    #[cfg(not(target_os = "android"))]
    fn png_becomes_bmp() {
        let mut png = vec![];
        {
            let mut e = png::Encoder::new(&mut png, 2, 1);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&[255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        }
        let bmp = png_to_bmp(&png).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 54 + 8);
        assert_eq!(i32::from_le_bytes(bmp[22..26].try_into().unwrap()), -1);
        assert_eq!(&bmp[54..], &[0, 0, 255, 255, 255, 0, 0, 128]); // BGRA
    }

    #[test]
    fn same_copy_sent_once() {
        assert!(fresh(b"hello"));
        assert!(!fresh(b"hello"));
        assert!(fresh(b"other"));
    }
}
