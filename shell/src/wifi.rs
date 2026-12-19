//! PC: join a phone's Wi-Fi Direct network (for devices with no shared Wi-Fi) through a temporary
//! Windows Wi-Fi profile. Leaving deletes the profile, and Windows goes back to its usual network.

use bun_connect_core::{direct_pass, DIRECT_PREFIX};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static JOINED: Mutex<Option<String>> = Mutex::new(None);

pub fn joined() -> Option<String> {
    JOINED.lock().unwrap().clone()
}

/// Phones showing Pair → No shared Wi-Fi nearby: their networks' names. Each call also starts a
/// Wi-Fi scan, whose results the next call sees.
pub fn phones() -> Vec<String> {
    scan();
    let out = netsh(&["wlan", "show", "networks"]).unwrap_or_default();
    let mut v: Vec<String> = out
        .lines()
        .filter_map(|l| l.split_once(':').filter(|(k, _)| k.trim_start().starts_with("SSID")).map(|(_, v)| v.trim().to_string()))
        .filter(|s| s.starts_with(DIRECT_PREFIX))
        .collect();
    v.sort();
    v.dedup();
    v
}

pub fn join(ssid: &str) -> Result<(), String> {
    if !ssid.starts_with(DIRECT_PREFIX) || ssid.contains('"') {
        return Err("That isn't a Bun Connect phone's network.".into());
    }
    let pass = direct_pass(ssid);
    leave()?;
    let before = addrs();
    let file = std::env::temp_dir().join(format!("bunc-wifi-{}.xml", std::process::id()));
    std::fs::write(&file, profile(ssid, &pass)).map_err(|e| e.to_string())?;
    let added = netsh(&["wlan", "add", "profile", &format!("filename=\"{}\"", file.display()), "user=current"]);
    let _ = std::fs::remove_file(&file); // it holds the password
    added.map_err(|e| format!("Windows didn't take this network: {e}"))?;
    *JOINED.lock().unwrap() = Some(ssid.to_string());
    let name = format!("name=\"{ssid}\"");
    if let Err(e) = netsh(&["wlan", "connect", &name, &format!("ssid=\"{ssid}\"")]) {
        let _ = leave();
        return Err(format!("Couldn't connect: {e}"));
    }
    // Joined once the phone's network gives this PC an address (netsh's own words are translated).
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(500));
        if addrs().iter().any(|a| !before.contains(a)) {
            return Ok(());
        }
    }
    let _ = leave();
    Err("Couldn't connect. Check the phone still shows No shared Wi-Fi, then try again.".into())
}

pub fn leave() -> Result<(), String> {
    let Some(ssid) = JOINED.lock().unwrap().take() else { return Ok(()) };
    netsh(&["wlan", "delete", "profile", &format!("name=\"{ssid}\"")]).map(|_| ())
}

/// This PC's IPv4 addresses, leaving out loopback and the 169.254 ones Windows picks when DHCP fails.
fn addrs() -> Vec<std::net::Ipv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            std::net::IpAddr::V4(v) if !v.is_loopback() && !v.is_link_local() => Some(v),
            _ => None,
        })
        .collect()
}

/// Ask Windows to scan for Wi-Fi networks now (it otherwise scans only now and then).
fn scan() {
    use std::ffi::c_void;
    #[repr(C)]
    struct Iface {
        guid: [u8; 16],
        desc: [u16; 256],
        state: u32,
    }
    #[repr(C)]
    struct List {
        n: u32,
        index: u32,
        items: [Iface; 1],
    }
    #[link(name = "wlanapi")]
    extern "system" {
        fn WlanOpenHandle(ver: u32, r: *const c_void, negotiated: *mut u32, h: *mut isize) -> u32;
        fn WlanEnumInterfaces(h: isize, r: *const c_void, list: *mut *mut List) -> u32;
        fn WlanScan(h: isize, guid: *const [u8; 16], ssid: *const c_void, ie: *const c_void, r: *const c_void) -> u32;
        fn WlanFreeMemory(p: *mut c_void);
        fn WlanCloseHandle(h: isize, r: *const c_void) -> u32;
    }
    let null = std::ptr::null();
    unsafe {
        let (mut ver, mut h) = (0u32, 0isize);
        if WlanOpenHandle(2, null, &mut ver, &mut h) != 0 {
            return;
        }
        let mut list: *mut List = std::ptr::null_mut();
        if WlanEnumInterfaces(h, null, &mut list) == 0 && !list.is_null() {
            for i in std::slice::from_raw_parts((*list).items.as_ptr(), (*list).n as usize) {
                WlanScan(h, &i.guid, null, null, null);
            }
            WlanFreeMemory(list.cast());
        }
        WlanCloseHandle(h, null);
    }
}

fn netsh(args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("netsh");
    c.creation_flags(0x0800_0000); // no console window
    for a in args {
        c.raw_arg(a); // keeps name="..." quoting as netsh expects
    }
    let out = c.output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        Ok(text)
    } else {
        Err(text)
    }
}

/// A manual-connect WPA2 profile (Wi-Fi Direct networks are WPA2): Windows never joins it on its own.
fn profile(ssid: &str, pass: &str) -> String {
    let x = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;");
    let (ssid, pass) = (x(ssid), x(pass));
    format!(
        r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{ssid}</name>
  <SSIDConfig><SSID><name>{ssid}</name></SSID></SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>manual</connectionMode>
  <MSM><security>
    <authEncryption><authentication>WPA2PSK</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption>
    <sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{pass}</keyMaterial></sharedKey>
  </security></MSM>
</WLANProfile>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_without_crashing() {
        let _ = phones(); // starts a real scan; nothing nearby to assert
    }

    /// Windows accepts the profile (added and removed again; nothing connects).
    #[test]
    fn profile_is_valid() {
        let ssid = format!("BuncTest{}", std::process::id());
        let file = std::env::temp_dir().join(format!("{ssid}.xml"));
        std::fs::write(&file, profile(&ssid, "pa<ss>&'\"word")).unwrap();
        let added = netsh(&["wlan", "add", "profile", &format!("filename=\"{}\"", file.display()), "user=current"]);
        let _ = std::fs::remove_file(&file);
        added.unwrap();
        netsh(&["wlan", "delete", "profile", &format!("name=\"{ssid}\"")]).unwrap();
    }
}
