//! Windows-only media pieces: PC sound capture (for the phone to listen), playing the phone's mic
//! into an output device (pick VB-Cable to use it as a microphone), and printing PDFs.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

type R<T> = Result<T, String>;
fn es(e: windows::core::Error) -> String {
    e.message()
}

pub(crate) fn com() {
    // Already-initialized threads return S_FALSE / RPC_E_CHANGED_MODE; either is fine for MTA use.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

fn enumerator() -> R<IMMDeviceEnumerator> {
    com();
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(es)
}

/// Speakers and virtual cables the phone's mic can play into.
pub fn outputs() -> R<Vec<(String, String)>> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    let en = enumerator()?;
    let mut out = Vec::new();
    unsafe {
        let list = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).map_err(es)?;
        for i in 0..list.GetCount().map_err(es)? {
            let d = list.Item(i).map_err(es)?;
            let id_p = d.GetId().map_err(es)?;
            let id = id_p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id_p.0 as _));
            let props = d.OpenPropertyStore(STGM_READ).map_err(es)?;
            let v = props.GetValue(&PKEY_Device_FriendlyName).map_err(es)?;
            let name = match PropVariantToStringAlloc(&v) {
                Ok(p) => {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as _));
                    s
                }
                Err(_) => id.clone(),
            };
            out.push((id, name));
        }
    }
    Ok(out)
}

/// Capture what the PC plays (default output) and hand 16-bit stereo chunks of ~40 ms to `sink`
/// until `stop` is set or `sink` returns false.
pub fn capture(stop: Arc<AtomicBool>, mut sink: impl FnMut(&[i16], u32) -> bool) -> R<()> {
    let en = enumerator()?;
    unsafe {
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).map_err(es)?;
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(es)?;
        let fmt = client.GetMixFormat().map_err(es)?;
        let (rate, ch, bits) = ((*fmt).nSamplesPerSec, (*fmt).nChannels as usize, (*fmt).wBitsPerSample);
        let r = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, fmt, None);
        CoTaskMemFree(Some(fmt as _));
        r.map_err(es)?;
        let cap: IAudioCaptureClient = client.GetService().map_err(es)?;
        client.Start().map_err(es)?;
        let chunk = rate as usize * 2 / 25; // 40 ms of stereo samples
        let mut out: Vec<i16> = Vec::with_capacity(chunk * 2);
        let res = loop {
            if stop.load(Relaxed) {
                break Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
            loop {
                match cap.GetNextPacketSize() {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) => return Err(es(e)),
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None).map_err(es)?;
                let n = frames as usize * ch;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    out.extend(std::iter::repeat_n(0, frames as usize * 2));
                } else if bits == 32 {
                    let s = std::slice::from_raw_parts(data as *const f32, n);
                    for f in s.chunks_exact(ch) {
                        let to = |x: f32| (x.clamp(-1.0, 1.0) * 32767.0) as i16;
                        out.push(to(f[0]));
                        out.push(to(*f.get(1).unwrap_or(&f[0])));
                    }
                } else if bits == 16 {
                    let s = std::slice::from_raw_parts(data as *const i16, n);
                    for f in s.chunks_exact(ch) {
                        out.push(f[0]);
                        out.push(*f.get(1).unwrap_or(&f[0]));
                    }
                }
                cap.ReleaseBuffer(frames).map_err(es)?;
            }
            if out.len() >= chunk {
                if !sink(&out, rate) {
                    break Ok(());
                }
                out.clear();
            }
        };
        let _ = client.Stop();
        res
    }
}

/// Play 16-bit mono chunks (the phone's mic) into output `device` (None = default) until the
/// channel closes or nothing arrives for a few seconds. Windows converts the rate for us.
pub fn play(device: Option<String>, rate: u32, rx: Receiver<Vec<i16>>) -> R<()> {
    let en = enumerator()?;
    unsafe {
        let dev = match &device {
            Some(id) => en.GetDevice(&HSTRING::from(id.as_str())).or_else(|_| en.GetDefaultAudioEndpoint(eRender, eConsole)),
            None => en.GetDefaultAudioEndpoint(eRender, eConsole),
        }
        .map_err(es)?;
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(es)?;
        let fmt = WAVEFORMATEX {
            wFormatTag: 1, // PCM
            nChannels: 1,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 3_000_000, 0, &fmt, None).map_err(es)?; // 300 ms
        let size = client.GetBufferSize().map_err(es)?;
        let render: IAudioRenderClient = client.GetService().map_err(es)?;
        let mut started = false;
        loop {
            let pcm = match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(p) => p,
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
            };
            let free = size.saturating_sub(client.GetCurrentPadding().map_err(es)?) as usize;
            let n = pcm.len().min(free); // a full buffer means we're behind: drop the rest
            if n == 0 {
                continue;
            }
            let buf = render.GetBuffer(n as u32).map_err(es)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr(), buf as *mut i16, n);
            render.ReleaseBuffer(n as u32, 0).map_err(es)?;
            if !started {
                client.Start().map_err(es)?;
                started = true;
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}

/// Printers on this PC: (name, is default).
pub fn printers() -> R<Vec<(String, bool)>> {
    use windows::Win32::Graphics::Printing::*;
    let mut out = Vec::new();
    unsafe {
        let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
        let (mut need, mut count) = (0u32, 0u32);
        let _ = EnumPrintersW(flags, PCWSTR::null(), 4, None, &mut need, &mut count);
        let mut buf = vec![0u8; need as usize];
        if need > 0 {
            EnumPrintersW(flags, PCWSTR::null(), 4, Some(&mut buf), &mut need, &mut count).map_err(es)?;
        }
        let list = std::slice::from_raw_parts(buf.as_ptr() as *const PRINTER_INFO_4W, count as usize);
        let mut len = 0u32;
        let _ = GetDefaultPrinterW(None, &mut len);
        let mut def = vec![0u16; len as usize];
        let default = if len > 0 && GetDefaultPrinterW(Some(windows::core::PWSTR(def.as_mut_ptr())), &mut len).as_bool() {
            String::from_utf16_lossy(&def[..len.saturating_sub(1) as usize])
        } else {
            String::new()
        };
        for p in list {
            let name = p.pPrinterName.to_string().unwrap_or_default();
            out.push((name.clone(), name == default));
        }
    }
    Ok(out)
}

/// Print a PDF on `printer`: Windows renders each page (Windows.Data.Pdf), GDI prints it scaled
/// to fit the printable area. `output` prints to a file (for printers like "Microsoft Print to PDF").
pub fn print_pdf(pdf: &[u8], printer: &str, copies: u32, output: Option<&str>) -> R<u32> {
    use windows::Data::Pdf::*;
    use windows::Graphics::Imaging::*;
    use windows::Storage::Streams::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Storage::Xps::*;
    com();
    let doc = (|| -> windows::core::Result<PdfDocument> {
        let stream = InMemoryRandomAccessStream::new()?;
        let w = DataWriter::CreateDataWriter(&stream)?;
        w.WriteBytes(pdf)?;
        w.StoreAsync()?.join()?;
        w.DetachStream()?;
        stream.Seek(0)?;
        PdfDocument::LoadFromStreamAsync(&stream)?.join()
    })()
    .map_err(|e| format!("Can't read this document: {}", e.message()))?;
    let pages = doc.PageCount().map_err(es)?;

    unsafe {
        let hdc = CreateDCW(PCWSTR::null(), &HSTRING::from(printer), PCWSTR::null(), None);
        if hdc.is_invalid() {
            return Err(format!("Printer not found: {printer}"));
        }
        let out_w = output.map(HSTRING::from);
        let di = DOCINFOW {
            cbSize: std::mem::size_of::<DOCINFOW>() as i32,
            lpszDocName: windows::core::w!("Bun Connect"),
            lpszOutput: out_w.as_ref().map(|h| PCWSTR(h.as_ptr())).unwrap_or(PCWSTR::null()),
            ..Default::default()
        };
        if StartDocW(hdc, &di) <= 0 {
            let _ = DeleteDC(hdc);
            return Err("The printer refused the job".into());
        }
        let (pw, ph) = (GetDeviceCaps(Some(hdc), HORZRES), GetDeviceCaps(Some(hdc), VERTRES));
        let dpi = GetDeviceCaps(Some(hdc), LOGPIXELSX).clamp(72, 300) as f64; // cap memory per page
        let mut result = Ok(pages);
        'copies: for _ in 0..copies.clamp(1, 99) {
            for i in 0..pages {
                let r = (|| -> windows::core::Result<(Vec<u8>, i32, i32)> {
                    let page = doc.GetPage(i)?;
                    let size = page.Size()?; // in 1/96 inch
                    let (w, h) = ((size.Width as f64 / 96.0 * dpi) as u32, (size.Height as f64 / 96.0 * dpi) as u32);
                    let opts = PdfPageRenderOptions::new()?;
                    opts.SetDestinationWidth(w.max(1))?;
                    opts.SetDestinationHeight(h.max(1))?;
                    let png = InMemoryRandomAccessStream::new()?;
                    page.RenderWithOptionsToStreamAsync(&png, &opts)?.join()?;
                    let dec = BitmapDecoder::CreateAsync(&png)?.join()?;
                    let px = dec
                        .GetPixelDataTransformedAsync(
                            BitmapPixelFormat::Bgra8,
                            BitmapAlphaMode::Ignore,
                            &BitmapTransform::new()?,
                            ExifOrientationMode::IgnoreExifOrientation,
                            ColorManagementMode::DoNotColorManage,
                        )?
                        .join()?
                        .DetachPixelData()?;
                    Ok((px.to_vec(), dec.PixelWidth()? as i32, dec.PixelHeight()? as i32))
                })();
                let (px, w, h) = match r {
                    Ok(v) => v,
                    Err(e) => {
                        result = Err(format!("Page {}: {}", i + 1, e.message()));
                        break 'copies;
                    }
                };
                // Fit into the printable area, keep the aspect ratio, center.
                let s = (pw as f64 / w as f64).min(ph as f64 / h as f64);
                let (dw, dh) = ((w as f64 * s) as i32, (h as f64 * s) as i32);
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h, // top-down rows
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                StartPage(hdc);
                StretchDIBits(hdc, (pw - dw) / 2, (ph - dh) / 2, dw, dh, 0, 0, w, h, Some(px.as_ptr() as _), &bmi, DIB_RGB_COLORS, SRCCOPY);
                EndPage(hdc);
            }
        }
        if result.is_ok() {
            EndDoc(hdc);
        } else {
            AbortDoc(hdc);
        }
        let _ = DeleteDC(hdc);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF with correct xref offsets.
    fn tiny_pdf() -> Vec<u8> {
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>",
            "<< /Length 35 >>\nstream\n0 0 1 rg 20 20 160 160 re f\nendstream",
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = vec![];
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offs {
            out.extend(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    /// Prints to a file through "Microsoft Print to PDF" (no paper, no dialog). Skipped if absent.
    #[test]
    fn prints_pdf_to_file() {
        let list = printers().unwrap();
        let Some((name, _)) = list.iter().find(|(n, _)| n == "Microsoft Print to PDF") else {
            eprintln!("Microsoft Print to PDF not installed; skipped");
            return;
        };
        let out = std::env::temp_dir().join(format!("bunc-print-{}.pdf", std::process::id()));
        let _ = std::fs::remove_file(&out);
        assert_eq!(print_pdf(&tiny_pdf(), name, 1, Some(&out.to_string_lossy())).unwrap(), 1);
        // The spooler writes the file shortly after EndDoc.
        for _ in 0..50 {
            if std::fs::metadata(&out).map(|m| m.len() > 0).unwrap_or(false) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let bytes = std::fs::read(&out).expect("no output file");
        assert!(bytes.starts_with(b"%PDF"));
        let _ = std::fs::remove_file(&out);
        assert!(print_pdf(b"not a pdf", name, 1, None).unwrap_err().contains("Can't read"));
    }

    #[test]
    fn lists_outputs() {
        // Just has to work; a PC without sound devices returns an empty list.
        outputs().unwrap();
    }

    /// Opens loopback capture and plays silence: checks the WASAPI plumbing without a sound.
    #[test]
    fn audio_plumbing() {
        if outputs().unwrap().is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            s2.store(true, Relaxed);
        });
        // Windows sends nothing while the PC is silent, so chunks are optional here.
        capture(stop, |pcm, rate| {
            assert!(rate >= 8000 && pcm.len() % 2 == 0);
            true
        })
        .unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..5 {
            tx.send(vec![0i16; 1920]).unwrap();
        }
        drop(tx);
        play(None, 48_000, rx).unwrap();
        play(Some("no-such-device".into()), 16_000, std::sync::mpsc::channel().1).unwrap();
    }
}
