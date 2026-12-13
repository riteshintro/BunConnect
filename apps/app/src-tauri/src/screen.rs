//! The PC screen on a phone, to use the PC from it: pictures of the screen go out, and the phone
//! moves the mouse to exact spots (clicks, drags and keys use the remote's usual messages).

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

type R<T> = Result<T, String>;

fn es(e: windows::core::Error) -> String {
    e.message().to_string()
}

/// The main screen as a JPEG, at most `max_w` pixels wide (for phones that can't play video).
pub fn frame(max_w: u64) -> R<Value> {
    let (px, w, h) = grab(max_w)?;
    let jpg = jpeg(&px, w as u32, h as u32).map_err(es)?;
    Ok(json!({"jpg": B64.encode(jpg), "w": w, "h": h}))
}

/// The main screen's pixels (BGRA, top row first), at most `max_w` wide, sides even (for video).
fn grab(max_w: u64) -> R<(Vec<u8>, i32, i32)> {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    if w <= 0 || h <= 0 {
        return Err("No screen".into());
    }
    let scale = (max_w.clamp(320, 3840) as f64 / w as f64).min(1.0);
    let (sw, sh) = (((w as f64 * scale) as i32 & !1).max(2), ((h as f64 * scale) as i32 & !1).max(2));
    // ponytail: the main screen only
    let px = unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: sw,
                biHeight: -sh, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let r = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).map(|dib| {
            let old = SelectObject(mem, dib.into());
            // CAPTUREBLT: include see-through windows too.
            let rop = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
            let ok = if (sw, sh) == (w, h) {
                BitBlt(mem, 0, 0, w, h, Some(screen), 0, 0, rop).is_ok()
            } else {
                SetStretchBltMode(mem, HALFTONE);
                StretchBlt(mem, 0, 0, sw, sh, Some(screen), 0, 0, w, h, rop).as_bool()
            };
            let px = ok.then(|| std::slice::from_raw_parts(bits as *const u8, (sw * sh * 4) as usize).to_vec());
            SelectObject(mem, old);
            let _ = DeleteObject(dib.into());
            px
        });
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        r.map_err(es)?.ok_or("Can't read the screen")?
    };
    Ok((px, sw, sh))
}

fn jpeg(px: &[u8], w: u32, h: u32) -> windows::core::Result<Vec<u8>> {
    use windows::core::HSTRING;
    use windows::Foundation::{PropertyType, PropertyValue};
    use windows::Graphics::Imaging::*;
    use windows::Storage::Streams::*;
    crate::winmedia::com();
    let stream = InMemoryRandomAccessStream::new()?;
    let opts = BitmapPropertySet::new()?;
    opts.Insert(&HSTRING::from("ImageQuality"), &BitmapTypedValue::Create(&PropertyValue::CreateSingle(0.6)?, PropertyType::Single)?)?;
    let enc = BitmapEncoder::CreateWithEncodingOptionsAsync(BitmapEncoder::JpegEncoderId()?, &stream, &opts)?.join()?;
    enc.SetPixelData(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore, w, h, 96.0, 96.0, px)?;
    enc.FlushAsync()?.join()?;
    let n = stream.Size()? as u32;
    let r = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    r.LoadAsync(n)?.join()?;
    let mut out = vec![0u8; n as usize];
    r.ReadBytes(&mut out)?;
    Ok(out)
}

/// The pixel of the main screen at x and y, each from 0 to 1 across it.
pub fn spot(v: &Value) -> R<(i32, i32)> {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let at = |k: &str| v[k].as_f64().filter(|n| (0.0..=1.0).contains(n)).ok_or("Bad request");
    let (x, y) = (at("x")?, at("y")?);
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    Ok(((x * (w - 1) as f64).round() as i32, (y * (h - 1) as f64).round() as i32))
}

// ---- Live video: the screen as H.264, made by Windows' own encoder, played by the phone's. ----

const FPS: u64 = 30;
const BITRATE: u32 = 6_000_000; // ponytail: fixed; adapt to the Wi-Fi if it ever chokes
/// After a change, the same picture is sent this many more times (it sharpens meanwhile).
const SETTLE: u32 = 15;
/// Stop making video this long after the phone stops asking.
const IDLE: Duration = Duration::from_secs(3);

struct Chunk {
    key: bool,
    t: u64, // microseconds
    data: Vec<u8>,
}
struct Live {
    q: Vec<Chunk>,
    want_key: bool,
    asked: Instant,
    size: (i32, i32),
    ms: (u32, u32), // time the PC took for the last picture: converting, encoding
}
static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static FRESH: Condvar = Condvar::new();

/// The video made since the last ask (waits up to a second for some). `key`: start over from a
/// whole picture (a new viewer, or a decoder that lost track). One viewer at a time.
pub fn video(v: &Value) -> R<Value> {
    let max_w = v["w"].as_u64().unwrap_or(1920);
    let mut g = LIVE.lock().unwrap();
    if g.is_none() {
        *g = Some(Live { q: vec![], want_key: true, asked: Instant::now(), size: (0, 0), ms: (0, 0) });
        std::thread::spawn(move || {
            if let Err(e) = run(max_w) {
                eprintln!("Bun Connect video stopped: {e}");
            }
            *LIVE.lock().unwrap() = None;
            FRESH.notify_all();
        });
    }
    let live = g.as_mut().unwrap();
    live.asked = Instant::now();
    if v["key"].as_bool() == Some(true) {
        live.want_key = true;
        live.q.clear();
    }
    let (mut g, _) = FRESH.wait_timeout_while(g, Duration::from_secs(1), |l| l.as_ref().is_some_and(|l| l.q.is_empty())).unwrap();
    let Some(live) = g.as_mut() else { return Err("The video stopped. Try again.".into()) };
    let chunks: Vec<Value> = live.q.drain(..).map(|c| json!({"k": c.key, "t": c.t, "d": B64.encode(&c.data)})).collect();
    Ok(json!({"w": live.size.0, "h": live.size.1, "ms": live.ms, "chunks": chunks}))
}

/// Capture, convert and encode up to 30 times a second while the phone keeps asking.
fn run(max_w: u64) -> R<()> {
    crate::winmedia::com();
    unsafe { windows::Win32::Media::MediaFoundation::MFStartup(windows::Win32::Media::MediaFoundation::MF_VERSION, 0) }.map_err(es)?;
    let tick = Duration::from_micros(1_000_000 / FPS);
    let (mut dup, mut gdi) = (None::<Dup>, false);
    let (mut enc, mut px, mut small, mut yuv) = (None::<Encoder>, vec![], vec![], vec![]);
    let (mut w, mut h): (usize, usize);
    let (mut still, mut n) = (SETTLE, 0u64);
    loop {
        let top = Instant::now();
        let key = {
            let mut g = LIVE.lock().unwrap();
            let Some(l) = g.as_mut() else { return Ok(()) };
            if l.asked.elapsed() > IDLE {
                return Ok(());
            }
            std::mem::take(&mut l.want_key)
        };
        // Wait for the screen to change (briefly while a change is still sharpening).
        let wait = if still < SETTLE && !px.is_empty() { tick.as_millis() as u32 } else { 100 };
        if dup.is_none() && !gdi {
            dup = Dup::new().ok();
            gdi = dup.is_none(); // ponytail: GDI (slower) for PCs without Desktop Duplication
        }
        let changed = match dup.as_mut() {
            Some(d) => match d.next(wait, &mut px) {
                Ok(c) => {
                    (w, h) = (d.w as usize, d.h as usize);
                    c
                }
                Err(_) => {
                    dup = None; // the screen changed mode, or a secure screen came up: start over
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }
            },
            None => {
                std::thread::sleep(Duration::from_millis(wait as u64).min(tick));
                let (p, gw, gh) = grab(max_w)?;
                let c = p != px;
                (px, w, h) = (p, gw as usize, gh as usize);
                c
            }
        };
        if px.is_empty() {
            continue;
        }
        still = if changed { 0 } else { still + 1 };
        if still > SETTLE && !key {
            continue;
        }
        let started = Instant::now();
        // Big screens go at half size, to keep up.
        let (src, stride, sw, sh) = if w as u64 > max_w {
            let (s, hw, hh) = half(&px, w, h, &mut small);
            (s, hw, hw, hh)
        } else {
            (&px[..], w, w & !1, h & !1)
        };
        if enc.as_ref().is_none_or(|e| (e.w, e.h) != (sw as u32, sh as u32)) {
            enc = Some(Encoder::new(sw as u32, sh as u32).map_err(es)?);
        }
        nv12(src, stride, sw, sh, &mut yuv);
        let conv = started.elapsed();
        let new_enc = enc.as_ref().unwrap().n == 0;
        let out = enc.as_mut().unwrap().encode(&yuv, key || new_enc).map_err(es)?;
        let mut g = LIVE.lock().unwrap();
        let Some(l) = g.as_mut() else { return Ok(()) };
        l.size = (sw as i32, sh as i32);
        l.ms = (conv.as_millis() as u32, (started.elapsed() - conv).as_millis() as u32);
        for (k, data) in out {
            l.q.push(Chunk { key: k, t: n * 1_000_000 / FPS, data });
        }
        n += 1;
        // The phone fell behind: drop what it hasn't taken and start again from a whole picture.
        if l.q.len() > 2 * FPS as usize {
            l.q.clear();
            l.want_key = true;
        }
        drop(g);
        FRESH.notify_all();
        std::thread::sleep(tick.saturating_sub(top.elapsed()));
    }
}

/// The main screen straight from the graphics card (Desktop Duplication, as OBS and game
/// streaming use): a millisecond or two a picture, and it says when nothing changed.
struct Dup {
    ctx: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    dup: windows::Win32::Graphics::Dxgi::IDXGIOutputDuplication,
    stage: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
    w: u32,
    h: u32,
}

impl Dup {
    fn new() -> windows::core::Result<Self> {
        use windows::core::Interface;
        use windows::Win32::Graphics::{Direct3D::*, Direct3D11::*, Dxgi::Common::*, Dxgi::*};
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx): (ID3D11Device, _) = (dev.unwrap(), ctx.unwrap());
            // ponytail: the first screen of the main graphics card; pick by position for laptops with two
            let out: IDXGIOutput1 = dev.cast::<IDXGIDevice>()?.GetAdapter()?.EnumOutputs(0)?.cast()?;
            let dup = out.DuplicateOutput(&dev)?;
            let m = dup.GetDesc().ModeDesc;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: m.Width,
                Height: m.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut stage = None;
            dev.CreateTexture2D(&desc, None, Some(&mut stage))?;
            Ok(Self { ctx, dup, stage: stage.unwrap(), w: m.Width, h: m.Height })
        }
    }

    /// Waits up to `ms` for the screen to change; then copies it into `px` (BGRA, top row first).
    fn next(&mut self, ms: u32, px: &mut Vec<u8>) -> windows::core::Result<bool> {
        use windows::core::Interface;
        use windows::Win32::Graphics::{Direct3D11::*, Dxgi::*};
        unsafe {
            let (mut info, mut res) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.dup.AcquireNextFrame(ms, &mut info, &mut res) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                r => r?,
            }
            // LastPresentTime 0: only the mouse moved (it isn't in the picture). The first time,
            // take the picture anyway: it's the whole screen.
            let copied = (info.LastPresentTime != 0 || px.is_empty())
                .then(|| res.unwrap().cast::<ID3D11Texture2D>().map(|t| self.ctx.CopyResource(&self.stage, &t)))
                .transpose();
            self.dup.ReleaseFrame()?;
            if copied?.is_none() {
                return Ok(false);
            }
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&self.stage, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let row = self.w as usize * 4;
            px.resize(row * self.h as usize, 0);
            for (y, dst) in px.chunks_exact_mut(row).enumerate() {
                dst.copy_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), row));
            }
            self.ctx.Unmap(&self.stage, 0);
            Ok(true)
        }
    }
}

/// Half size (each 2x2 block averaged), sides even.
fn half<'a>(px: &[u8], w: usize, h: usize, out: &'a mut Vec<u8>) -> (&'a [u8], usize, usize) {
    let (hw, hh) = ((w / 2) & !1, (h / 2) & !1);
    out.resize(hw * hh * 4, 0);
    for (src, dst) in px.chunks(w * 8).zip(out.chunks_exact_mut(hw * 4)) {
        let (r0, r1) = src.split_at(w * 4);
        for ((a, b), d) in r0.chunks_exact(8).zip(r1.chunks_exact(8)).zip(dst.chunks_exact_mut(4)) {
            for c in 0..4 {
                d[c] = ((a[c] as u16 + a[c + 4] as u16 + b[c] as u16 + b[c + 4] as u16) / 4) as u8;
            }
        }
    }
    (&out[..], hw, hh)
}

/// BGRA (`stride` pixels a row) to NV12, the encoder's input: `w`x`h` brightness, then colour for
/// each 2x2 block. BT.601, studio range. Two rows at a time, no indexing: fast even in a size build.
fn nv12(bgra: &[u8], stride: usize, w: usize, h: usize, out: &mut Vec<u8>) {
    out.resize(w * h * 3 / 2, 0);
    let (ys, uvs) = out.split_at_mut(w * h);
    let luma = |p: &[u8]| (((66 * p[2] as i32 + 129 * p[1] as i32 + 25 * p[0] as i32 + 128) >> 8) + 16) as u8;
    for ((src, y2), uv) in bgra.chunks(stride * 8).zip(ys.chunks_exact_mut(w * 2)).zip(uvs.chunks_exact_mut(w)).take(h / 2) {
        let (r0, r1) = src.split_at(stride * 4);
        let (y0, y1) = y2.split_at_mut(w);
        let pairs = r0[..w * 4].chunks_exact(8).zip(r1[..w * 4].chunks_exact(8));
        for ((((a, b), ya), yb), c) in pairs.zip(y0.chunks_exact_mut(2)).zip(y1.chunks_exact_mut(2)).zip(uv.chunks_exact_mut(2)) {
            (ya[0], ya[1], yb[0], yb[1]) = (luma(a), luma(&a[4..]), luma(b), luma(&b[4..]));
            let sum = |i: usize| (a[i] as i32 + a[i + 4] as i32 + b[i] as i32 + b[i + 4] as i32) / 4;
            let (b, g, r) = (sum(0), sum(1), sum(2));
            c[0] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
            c[1] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
        }
    }
}

/// Windows' H.264 encoder, set up for low delay: no waiting for later frames, steady bitrate.
struct Encoder {
    mft: windows::Win32::Media::MediaFoundation::IMFTransform,
    api: windows::Win32::Media::MediaFoundation::ICodecAPI,
    w: u32,
    h: u32,
    n: i64,
}

impl Encoder {
    fn new(w: u32, h: u32) -> windows::core::Result<Self> {
        use windows::core::Interface;
        use windows::Win32::Media::MediaFoundation::*;
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        use windows::Win32::System::Variant::VARIANT;
        unsafe {
            let mft: IMFTransform = CoCreateInstance(&CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)?;
            let api: ICodecAPI = mft.cast()?;
            let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
            let _ = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32));
            let _ = api.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(FPS as u32 * 10));
            let kind = |sub: &windows::core::GUID| -> windows::core::Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64)?;
                t.SetUINT64(&MF_MT_FRAME_RATE, FPS << 32 | 1)?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT601.0 as u32)?;
                t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                Ok(t)
            };
            let out = kind(&MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, BITRATE)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
            mft.SetOutputType(0, &out, 0)?;
            mft.SetInputType(0, &kind(&MFVideoFormat_NV12)?, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self { mft, api, w, h, n: 0 })
        }
    }

    /// One frame in; whatever the encoder has ready out, each marked whole-picture (key) or not.
    fn encode(&mut self, nv12: &[u8], key: bool) -> windows::core::Result<Vec<(bool, Vec<u8>)>> {
        use std::mem::ManuallyDrop;
        use windows::Win32::Media::MediaFoundation::*;
        use windows::Win32::System::Variant::VARIANT;
        unsafe {
            if key {
                let _ = self.api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
            }
            let buf = MFCreateMemoryBuffer(nv12.len() as u32)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), p, nv12.len());
            buf.Unlock()?;
            buf.SetCurrentLength(nv12.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            let dur = 10_000_000 / FPS as i64; // 100 ns units
            sample.SetSampleTime(self.n * dur)?;
            sample.SetSampleDuration(dur)?;
            self.n += 1;
            self.mft.ProcessInput(0, &sample, 0)?;

            let mut out = vec![];
            loop {
                let info = self.mft.GetOutputStreamInfo(0)?;
                let own = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32 != 0;
                let given = if own {
                    None
                } else {
                    let s = MFCreateSample()?;
                    s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(1 << 20))?)?;
                    Some(s)
                };
                let mut db = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(given), dwStatus: 0, pEvents: ManuallyDrop::new(None) }];
                let mut status = 0;
                let r = self.mft.ProcessOutput(0, &mut db, &mut status);
                let got = ManuallyDrop::take(&mut db[0].pSample);
                drop(ManuallyDrop::take(&mut db[0].pEvents));
                match r {
                    Ok(()) => {
                        let Some(s) = got else { continue };
                        let b = s.ConvertToContiguousBuffer()?;
                        let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                        b.Lock(&mut p, None, Some(&mut len))?;
                        let data = std::slice::from_raw_parts(p, len as usize).to_vec();
                        b.Unlock()?;
                        let clean = s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) == 1;
                        out.push((clean || has_idr(&data), data));
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        let t = self.mft.GetOutputAvailableType(0, 0)?;
                        self.mft.SetOutputType(0, &t, 0)?;
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok(out)
        }
    }
}

/// Whether H.264 data (Annex B) holds a whole picture (an IDR slice).
fn has_idr(d: &[u8]) -> bool {
    d.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nv12_colours() {
        // 2x2 white, then 2x2 black, side by side (4x2): BGRA.
        let mut px = vec![];
        for _row in 0..2 {
            px.extend([255u8, 255, 255, 255].repeat(2));
            px.extend([0u8, 0, 0, 255].repeat(2));
        }
        let mut out = vec![];
        nv12(&px, 4, 4, 2, &mut out);
        assert_eq!(&out[..4], &[235, 235, 16, 16]); // brightness, studio range
        assert_eq!(&out[8..], &[128, 128, 128, 128]); // grey: no colour
        let red = [0u8, 0, 255, 255].repeat(4);
        nv12(&red, 2, 2, 2, &mut out);
        assert_eq!(out, vec![82, 82, 82, 82, 90, 240]);
    }

    #[test]
    fn finds_whole_pictures() {
        assert!(has_idr(&[0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x65, 9]));
        assert!(!has_idr(&[0, 0, 0, 1, 0x41, 9]));
    }

    /// Time of each step at full size: cargo test screen::tests::speed -- --ignored --nocapture
    #[test]
    #[ignore]
    fn speed() {
        crate::winmedia::com();
        unsafe { windows::Win32::Media::MediaFoundation::MFStartup(windows::Win32::Media::MediaFoundation::MF_VERSION, 0) }.unwrap();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetProcessDPIAware() };
        let mut d = Dup::new().unwrap();
        let mut px = vec![];
        let first = d.next(500, &mut px);
        assert!(first.as_ref().is_ok_and(|&c| c), "no first picture: {first:?}");
        let t = Instant::now();
        let got = d.next(0, &mut px).unwrap();
        let g = t.elapsed();
        let (w, h) = (d.w as usize, d.h as usize);
        let t = Instant::now();
        let mut yuv = vec![];
        nv12(&px, w, w, h, &mut yuv);
        let c = t.elapsed();
        let mut enc = Encoder::new(w as u32, h as u32).unwrap();
        enc.encode(&yuv, true).unwrap();
        let t = Instant::now();
        let mut n = 0;
        for k in 0..10 {
            yuv[k * 997] ^= 0xff; // a small change each time
            n += enc.encode(&yuv, false).unwrap().len();
        }
        println!("{w}x{h}: duplication {g:?} (changed: {got}), nv12 {c:?} (debug build), encode {:?} ({n} out of 10)", t.elapsed() / 10);
    }

    #[test]
    fn halves() {
        let px = [10u8, 20, 30, 255, 30, 40, 50, 255, 50, 60, 70, 255, 70, 80, 90, 255].repeat(4); // 4x4
        let mut out = vec![];
        let (got, w, h) = half(&px, 4, 4, &mut out);
        assert_eq!((w, h), (2, 2));
        assert_eq!(&got[..8], &[20, 30, 40, 255, 60, 70, 80, 255]);
    }

    /// Encodes a moving picture with Windows' encoder and checks it starts with a whole picture.
    #[test]
    fn encodes_h264() {
        crate::winmedia::com();
        unsafe { windows::Win32::Media::MediaFoundation::MFStartup(windows::Win32::Media::MediaFoundation::MF_VERSION, 0) }.unwrap();
        let (w, h) = (320usize, 240usize);
        let mut enc = Encoder::new(w as u32, h as u32).unwrap();
        let mut got = vec![];
        let mut yuv = vec![];
        for f in 0..10 {
            let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w + f * 8) as u8, (i / w) as u8, 128, 255]).collect();
            nv12(&px, w, w, h, &mut yuv);
            got.extend(enc.encode(&yuv, f == 0).unwrap());
        }
        assert!(!got.is_empty(), "no video out");
        assert!(got[0].0, "first chunk is not a whole picture");
        assert!(got[0].1.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7), "no SPS");
        assert!(got.len() >= 8, "only {} frames out of 10: the encoder is holding frames back", got.len());
    }
}
