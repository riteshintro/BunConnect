//! Puts the second screen's driver (Virtual Display Driver, MIT) on this PC, as an administrator,
//! and takes it off again. The setup program on the website (installer.nsi) runs it: NSIS is a
//! 32-bit program, and Windows takes drivers only from a 64-bit one.
//!   second-screen-driver install     the driver's files are next to this program
//!   second-screen-driver remove
//! Says what happened in one line; the exit code is 0 if the PC has the driver (or hasn't, after
//! `remove`), else 1. It adds no certificate: Windows asks the user about the driver's publisher.

#[cfg(windows)]
#[path = "../../shell/src/display.rs"]
#[allow(dead_code)]
mod display;

#[cfg(windows)]
fn main() {
    let r = match std::env::args().nth(1).as_deref() {
        Some("install") => win::install(),
        Some("remove") => win::remove(),
        _ => Err("Use the setup program.".into()),
    };
    match r {
        Ok(s) => println!("{s}"),
        Err(e) => {
            println!("{e}");
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod win {
    use super::display;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows::core::{w, BOOL, HSTRING, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows::Win32::Devices::Properties::{DEVPKEY_Device_DriverInfPath, DEVPROPTYPE};
    use windows::Win32::Foundation::ERROR_NO_MORE_ITEMS;

    type R<T> = Result<T, String>;

    const HARDWARE: PCWSTR = w!("Root\\MttVDD");
    /// Where the driver reads its settings.
    const SETTINGS: &str = "C:\\VirtualDisplayDriver\\vdd_settings.xml";

    fn es(e: windows::core::Error) -> String {
        format!("{} (0x{:08X})", e.message(), e.code().0)
    }

    /// The folder this program is in: only administrators can write there.
    fn here() -> R<PathBuf> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(exe.parent().ok_or("No folder")?.to_path_buf())
    }

    /// Notes the device this program made: that one, and no other, is taken off again.
    fn note() -> R<PathBuf> {
        Ok(here()?.join("device.txt"))
    }

    fn wide(b: &[u8]) -> String {
        String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
    }

    /// A list of devices, given back to Windows at the end.
    struct Set(HDEVINFO);
    impl Drop for Set {
        fn drop(&mut self) {
            let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }

    fn data() -> SP_DEVINFO_DATA {
        SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() }
    }

    fn id(set: &Set, d: &SP_DEVINFO_DATA) -> R<String> {
        let mut b = [0u16; 256];
        unsafe { SetupDiGetDeviceInstanceIdW(set.0, d, Some(&mut b), None) }.map_err(es)?;
        Ok(String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]))
    }

    /// The driver's device, if this PC has one.
    fn find() -> R<Option<(Set, SP_DEVINFO_DATA)>> {
        unsafe {
            let set = Set(SetupDiGetClassDevsW(Some(&GUID_DEVCLASS_DISPLAY), w!("ROOT"), None, SETUP_DI_GET_CLASS_DEVS_FLAGS(0)).map_err(es)?);
            for i in 0.. {
                let mut d = data();
                if SetupDiEnumDeviceInfo(set.0, i, &mut d).is_err() {
                    break;
                }
                let mut b = [0u8; 1024];
                let mut n = 0;
                let got = SetupDiGetDeviceRegistryPropertyW(set.0, &d, SPDRP_HARDWAREID, None, Some(&mut b), Some(&mut n)).is_ok();
                if got && wide(&b[..n as usize]).split('\0').any(|h| h.eq_ignore_ascii_case("Root\\MttVDD")) {
                    return Ok(Some((set, d)));
                }
            }
            Ok(None)
        }
    }

    /// Makes the device the driver belongs to, as a driver's own setup does for hardware that isn't there.
    fn create() -> R<(Set, SP_DEVINFO_DATA)> {
        unsafe {
            let set = Set(SetupDiCreateDeviceInfoList(Some(&GUID_DEVCLASS_DISPLAY), None).map_err(es)?);
            let mut d = data();
            SetupDiCreateDeviceInfoW(set.0, w!("Display"), &GUID_DEVCLASS_DISPLAY, None, None, DICD_GENERATE_ID, Some(&mut d)).map_err(es)?;
            let ids: Vec<u8> = HARDWARE.as_wide().iter().chain(&[0, 0]).flat_map(|c| c.to_le_bytes()).collect();
            SetupDiSetDeviceRegistryPropertyW(set.0, &mut d, SPDRP_HARDWAREID, Some(&ids)).map_err(es)?;
            SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set.0, Some(&d)).map_err(es)?;
            Ok((set, d))
        }
    }

    pub fn install() -> R<String> {
        let dir = here()?;
        x64()?;
        let noted = std::fs::read_to_string(note()?).unwrap_or_default();
        let found = find()?;
        let ours = match &found {
            Some((set, d)) => id(set, d)?.eq_ignore_ascii_case(noted.trim()),
            None => false,
        };
        if found.is_some() && !ours {
            return Ok("This PC already has the same screen driver from another program. Bun Connect uses that one; nothing was changed.".into());
        }
        settings(&dir)?;
        let (set, d) = match found {
            Some(f) => f,
            None => create()?,
        };
        std::fs::write(note()?, id(&set, &d)?).map_err(|e| e.to_string())?;
        // Windows asks the user about the publisher here.
        let inf = HSTRING::from(dir.join("MttVDD.inf").as_os_str());
        let mut reboot = BOOL(0);
        let r = unsafe { UpdateDriverForPlugAndPlayDevicesW(None, HARDWARE, &inf, UPDATEDRIVERFORPLUGANDPLAYDEVICES_FLAGS(0), Some(&mut reboot)) };
        match r {
            Ok(()) => {}
            Err(e) if ours && e.code() == ERROR_NO_MORE_ITEMS.to_hresult() => {} // it has this version already
            Err(e) => {
                if !ours {
                    let _ = take_off(&set, &d);
                }
                return Err(format!("Windows didn't take the driver: {}", es(e)));
            }
        }
        // Windows puts a new screen on the desktop at once; it waits for a device instead.
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until && display::extra().is_none_or(|e| e.at.is_none()) {
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = display::detach();
        if reboot.as_bool() {
            return Ok("The second screen's driver is installed. Restart the PC to finish.".into());
        }
        if display::extra().is_none() {
            return Err("The driver is installed, but its screen didn't come up. Restart the PC and try again.".into());
        }
        Ok("This PC is ready for a second screen.".into())
    }

    pub fn remove() -> R<String> {
        let noted = std::fs::read_to_string(note()?).unwrap_or_default();
        let found = find()?;
        let ours = match &found {
            Some((set, d)) => id(set, d)?.eq_ignore_ascii_case(noted.trim()),
            None => false,
        };
        let mut reboot = false;
        if let (Some((set, d)), true) = (&found, ours) {
            let _ = display::detach(); // its windows move to the other screens first
            reboot = take_off(set, d)?;
            unsettle();
        } else if found.is_some() {
            return Ok("The screen driver on this PC came from another program, and stays.".into());
        }
        let _ = std::fs::remove_file(note()?);
        Ok(if reboot { "Removed. Restart the PC to finish." } else { "Removed." }.into())
    }

    /// Takes the device off, and its driver out of Windows' store. True: after a restart.
    fn take_off(set: &Set, d: &SP_DEVINFO_DATA) -> R<bool> {
        unsafe {
            let (mut kind, mut b) = (DEVPROPTYPE(0), [0u8; 512]);
            let inf = SetupDiGetDevicePropertyW(set.0, d, &DEVPKEY_Device_DriverInfPath, &mut kind, Some(&mut b), None, 0).ok().map(|_| wide(&b)).unwrap_or_default();
            let mut reboot = BOOL(0);
            DiUninstallDevice(Default::default(), set.0, d, 0, Some(&mut reboot)).map_err(es)?;
            let inf = inf.split('\0').next().unwrap_or("").to_string();
            if inf.to_ascii_lowercase().starts_with("oem") {
                let _ = SetupUninstallOEMInfW(&HSTRING::from(inf), SUOI_FORCEDELETE, None);
            }
            Ok(reboot.as_bool())
        }
    }

    /// The driver's settings: the sizes second.rs picks from, and the graphics card.
    fn settings(dir: &Path) -> R<()> {
        let to = Path::new(SETTINGS);
        let es = |e: std::io::Error| format!("{SETTINGS}: {e}");
        let text = std::fs::read_to_string(dir.join("vdd_settings.xml")).map_err(es)?;
        let text = with_card(&text, &card().unwrap_or_else(|| "default".into()));
        std::fs::create_dir_all(to.parent().unwrap()).map_err(es)?;
        // Someone's own, from a driver that is gone: kept.
        let old = to.with_extension("before-bun-connect.xml");
        if to.exists() && !note()?.exists() && !old.exists() {
            let _ = std::fs::rename(to, old);
        }
        std::fs::write(to, text).map_err(es)
    }

    fn unsettle() {
        let to = Path::new(SETTINGS);
        let _ = std::fs::remove_file(to);
        let _ = std::fs::rename(to.with_extension("before-bun-connect.xml"), to);
        let _ = std::fs::remove_dir(to.parent().unwrap()); // only if it's empty now
    }

    fn with_card(xml: &str, name: &str) -> String {
        let name = name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        xml.replace("<friendlyname>default</friendlyname>", &format!("<friendlyname>{name}</friendlyname>"))
    }

    /// The graphics card that should draw the extra screen: one that can also make the video, and
    /// of those the one the PC's main screen is on. None: no card can; any will do.
    fn card() -> Option<String> {
        use windows::Win32::Graphics::Dxgi::*;
        let makers = encoders().unwrap_or_default();
        let mut best = None;
        unsafe {
            let f: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            for a in (0..).map_while(|i| f.EnumAdapters1(i).ok()) {
                let Ok(d) = a.GetDesc1() else { continue };
                let name = String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_string();
                if !makers.contains(&d.VendorId) || best.as_ref().is_some_and(|(main, _)| *main) {
                    continue;
                }
                let main = (0..).map_while(|i| a.EnumOutputs(i).ok()).filter_map(|o| o.GetDesc().ok()).any(|o| o.AttachedToDesktop.as_bool() && (o.DesktopCoordinates.left, o.DesktopCoordinates.top) == (0, 0));
                if main || best.is_none() {
                    best = Some((main, name));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// The makers (PCI numbers) of the graphics cards here with an H.264 encoder.
    fn encoders() -> windows::core::Result<Vec<u32>> {
        use windows::Win32::Media::MediaFoundation::*;
        use windows::Win32::System::Com::*;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, 0)?;
            let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
            let (mut list, mut n) = (std::ptr::null_mut(), 0);
            MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, None, Some(&output), &mut list, &mut n)?;
            let all: Vec<IMFActivate> = (0..n as usize).filter_map(|i| (*list.add(i)).take()).collect();
            CoTaskMemFree(Some(list as *const _));
            Ok(all
                .iter()
                .filter_map(|a| {
                    let (mut b, mut n) = ([0u16; 64], 0);
                    a.GetString(&MFT_ENUM_HARDWARE_VENDOR_ID_Attribute, &mut b, Some(&mut n)).ok()?;
                    vendor(&String::from_utf16_lossy(&b[..n as usize]))
                })
                .collect())
        }
    }

    /// "VEN_8086" -> 0x8086
    fn vendor(s: &str) -> Option<u32> {
        u32::from_str_radix(s.trim().strip_prefix("VEN_")?, 16).ok()
    }

    /// The driver is for 64-bit Intel and AMD processors.
    fn x64() -> R<()> {
        use windows::Win32::System::SystemInformation::{IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64};
        use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
        let (mut me, mut pc) = (IMAGE_FILE_MACHINE(0), IMAGE_FILE_MACHINE(0));
        unsafe { IsWow64Process2(GetCurrentProcess(), &mut me, Some(&mut pc)) }.map_err(es)?;
        (pc == IMAGE_FILE_MACHINE_AMD64).then_some(()).ok_or("This driver is for PCs with an Intel or AMD processor.".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn settings_name_the_card() {
            let xml = include_str!("../vdd_settings.xml");
            assert!(with_card(xml, "A & B").contains("<friendlyname>A &amp; B</friendlyname>"));
            assert_eq!(vendor("VEN_8086"), Some(0x8086));
            assert_eq!(vendor("Intel"), None);
        }

        /// What this PC would get: cargo test -p bunc-driver -- --ignored --nocapture
        #[test]
        #[ignore]
        fn this_pc() {
            println!("encoders {:x?}, card {:?}, driver {:?}", encoders(), card(), find().unwrap().map(|(s, d)| id(&s, &d)));
        }
    }
}
