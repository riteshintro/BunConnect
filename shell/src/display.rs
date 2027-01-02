//! The extra screen made by the Virtual Display Driver, which our website's driver installer puts
//! on the PC (driver/). Finding it, putting it on the desktop and taking it off again, all
//! without admin. The installer uses this file too, so it needs nothing else of this crate.

use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;

type R<T> = Result<T, String>;

#[derive(Debug, Clone, PartialEq)]
pub struct Extra {
    /// Windows' name for it: `\\.\DISPLAY5`.
    pub name: String,
    /// On the desktop now: where (left, top, width, height), in real pixels.
    pub at: Option<(i32, i32, i32, i32)>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn text(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

fn mode(name: &str, which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut m = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    let n = wide(name);
    unsafe { EnumDisplaySettingsW(PCWSTR(n.as_ptr()), which, &mut m) }.as_bool().then_some(m)
}

/// The driver's screen, on the desktop or not. None: the driver isn't installed.
pub fn extra() -> Option<Extra> {
    (0..).map_while(|i| {
        let mut d = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut d, 0) }.as_bool().then_some(d)
    })
    .filter(|d| text(&d.DeviceString) == "Virtual Display Driver")
    .map(|d| {
        let name = text(&d.DeviceName);
        let on = d.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP.0 != 0;
        let at = on.then(|| mode(&name, ENUM_CURRENT_SETTINGS)).flatten().map(|m| {
            let p = unsafe { m.Anonymous1.Anonymous2.dmPosition };
            (p.x, p.y, m.dmPelsWidth as i32, m.dmPelsHeight as i32)
        });
        Extra { name, at }
    })
    // The adapter lists a source per possible screen: the one in use comes first if there is one.
    .max_by_key(|e| e.at.is_some())
}

/// The sizes the driver offers.
pub fn sizes(name: &str) -> Vec<(u32, u32, u32)> {
    let mut v: Vec<_> = (0..).map_while(|i| mode(name, ENUM_DISPLAY_SETTINGS_MODE(i))).map(|m| (m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency)).collect();
    v.sort();
    v.dedup();
    v
}

/// The size that suits a viewer's screen: its shape, about 720 high, or 1080 if `sharp`.
fn pick(sizes: &[(u32, u32, u32)], w: u32, h: u32, sharp: bool) -> Option<(u32, u32)> {
    let high = if sharp { 1080.0 } else { 720.0 };
    let shape = w.max(h).max(1) as f32 / w.min(h).max(1) as f32; // lying down
    let off = |&(w, h, _): &(u32, u32, u32)| (h as f32 / high - 1.0).abs() + 2.0 * (w as f32 / h as f32 / shape - 1.0).abs();
    sizes.iter().min_by(|a, b| off(a).total_cmp(&off(b))).map(|s| (s.0, s.1))
}

/// Put the extra screen on the desktop in the size that suits a viewer's `w`x`h` screen.
pub fn fit(w: u32, h: u32, sharp: bool) -> R<Extra> {
    let e = extra().ok_or("The screen driver isn't installed")?;
    let (w, h) = pick(&sizes(&e.name), if w == 0 { 16 } else { w }, if h == 0 { 9 } else { h }, sharp).unwrap_or((1920, 1080));
    if e.at.is_some_and(|a| (a.2, a.3) == (w as i32, h as i32)) {
        return Ok(e); // already so
    }
    attach(w, h)
}

fn change(name: &str, m: &DEVMODEW) -> R<()> {
    let n = wide(name);
    let r = unsafe { ChangeDisplaySettingsExW(PCWSTR(n.as_ptr()), Some(m), None, CDS_UPDATEREGISTRY | CDS_NORESET, None) };
    if r != DISP_CHANGE_SUCCESSFUL {
        return Err(format!("Windows refused the screen change ({})", r.0));
    }
    let r = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
    (r == DISP_CHANGE_SUCCESSFUL).then_some(()).ok_or(format!("Windows didn't apply the screen change ({})", r.0))
}

/// Put it on the desktop, to the right of everything else, `w`x`h` at 60 Hz.
pub fn attach(w: u32, h: u32) -> R<Extra> {
    let mut e = extra().ok_or("The screen driver isn't installed")?;
    if e.at.is_none() {
        #[link(name = "user32")]
        extern "system" {
            fn SetDisplayConfig(n: u32, paths: *const u8, m: u32, modes: *const u8, flags: u32) -> i32;
        }
        // SDC_APPLY | SDC_TOPOLOGY_EXTEND. ponytail: changes every screen's arrangement to Extend;
        // give it the one path to turn on for PCs with more real monitors.
        let r = unsafe { SetDisplayConfig(0, std::ptr::null(), 0, std::ptr::null(), 0x84) };
        if r != 0 {
            return Err(format!("Windows didn't extend the desktop ({r})"));
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while e.at.is_none() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
            e = extra().ok_or("The screen driver went away")?;
        }
        if e.at.is_some_and(|a| (a.2, a.3) == (w as i32, h as i32)) {
            return Ok(e);
        }
    }
    let right = (0..)
        .map_while(|i| {
            let mut d = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut d, 0) }.as_bool().then_some(d)
        })
        .filter(|d| d.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP.0 != 0 && text(&d.DeviceName) != e.name)
        .filter_map(|d| mode(&text(&d.DeviceName), ENUM_CURRENT_SETTINGS))
        .map(|m| unsafe { m.Anonymous1.Anonymous2.dmPosition.x } + m.dmPelsWidth as i32)
        .max()
        .unwrap_or(0);
    let mut m = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        dmFields: DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_BITSPERPEL,
        dmPelsWidth: w,
        dmPelsHeight: h,
        dmDisplayFrequency: 60,
        dmBitsPerPel: 32,
        ..Default::default()
    };
    m.Anonymous1.Anonymous2.dmPosition.x = right;
    change(&e.name, &m)?;
    extra().filter(|e| e.at.is_some()).ok_or("Windows didn't show the extra screen".into())
}

/// Take it off the desktop: Windows moves its windows back to the other screens.
pub fn detach() -> R<()> {
    let Some(e) = extra().filter(|e| e.at.is_some()) else { return Ok(()) };
    let m = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        dmFields: DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT, // 0x0: not part of the desktop
        ..Default::default()
    };
    change(&e.name, &m)
}

#[cfg(test)]
mod tests {
    #[test]
    fn picks_a_size_for_the_viewer() {
        let s = [(1280, 800, 60), (1600, 720, 60), (1920, 1080, 60), (1920, 1200, 60), (2400, 1080, 60)];
        let pick = |w, h, sharp| super::pick(&s, w, h, sharp).unwrap();
        assert_eq!(pick(1080, 2400, false), (1600, 720)); // a phone, upright or not
        assert_eq!(pick(2400, 1080, true), (2400, 1080));
        assert_eq!(pick(2000, 1200, false), (1280, 800)); // a tablet
        assert_eq!(pick(1920, 1080, true), (1920, 1080)); // a laptop
        assert_eq!(super::pick(&[], 1, 1, false), None);
    }
}
