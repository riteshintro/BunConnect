//! Work that goes on with or without a window: the phones' status, photo backup, updates.

use crate::shell;
use crate::store::{PhoneStatus, Toast, ToastAct};
use gpui_kit::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

/// A downloaded, checked installer.
#[derive(Clone)]
pub struct Ready {
    pub version: String,
    pub path: PathBuf,
}

const LATEST: &str = "https://github.com/riteshintro/BunConnect/releases/latest/download/latest.json";
/// The release signing key (tauri.conf.json's updater pubkey).
const PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEUzNTlBQkUwODA1QjA1MjMKUldRakJWdUE0S3RaNDNYUjhhY1hpYjZzeEcxT0ZOQUhkUHZyK2I0MUxSTktjYUtmZUpmOHZrYnUK";

pub fn start(cx: &mut App) {
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(Duration::from_secs(60)).await;
        cx.update(|cx| {
            for id in crate::store(cx).read(cx).online_phones().to_vec() {
                phone_status(id, cx);
            }
        });
    })
    .detach();
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(Duration::from_secs(600)).await;
        cx.update(|cx| {
            for id in crate::store(cx).read(cx).online_phones().to_vec() {
                backup(id, cx);
            }
        });
    })
    .detach();
    // Updates come from the Store for its copy; test copies and debug builds don't update.
    let forced = std::env::var_os("BUNC_UPDATE_TEST").is_some();
    if crate::sys::packaged() || ((cx.global::<crate::Shell>().test || cfg!(debug_assertions)) && !forced) {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(60)).await;
        loop {
            auto_check(cx).await;
            cx.background_executor().timer(Duration::from_secs(6 * 3600)).await;
        }
    })
    .detach();
}

/// A phone's battery, storage and Wi-Fi (phones also push battery changes).
pub fn phone_status(id: String, cx: &mut App) {
    let f = shell::get::<PhoneStatus>("ext_request", json!({"peer": id, "v": {"op": "phone_status"}}));
    cx.spawn(async move |cx| {
        if let Ok(st) = f.await {
            cx.update(|cx| {
                crate::store(cx).update(cx, |s, cx| {
                    s.status.insert(id, st);
                    cx.notify();
                })
            });
        }
    })
    .detach();
}

thread_local! {
    static BACKING_UP: RefCell<HashSet<String>> = RefCell::default();
}

/// Phones with backup on: their photos and videos newer than the last ones saved, to this PC.
pub fn backup(id: String, cx: &mut App) {
    cx.spawn(async move |cx| {
        let Some(since) = cx.update(|cx| crate::store(cx).read(cx).prefs.backup.get(&id).copied()) else { return };
        if !BACKING_UP.with_borrow_mut(|r| r.insert(id.clone())) {
            return;
        }
        let r = run_backup(&id, since).await;
        BACKING_UP.with_borrow_mut(|r| r.remove(&id));
        if let Ok(Some(newest)) = r {
            cx.update(|cx| {
                crate::store(cx).update(cx, |s, _| {
                    if s.prefs.backup.contains_key(&id) {
                        s.prefs.backup.insert(id, newest);
                        s.save_prefs();
                    }
                })
            });
        }
    })
    .detach();
}

async fn run_backup(id: &str, since: i64) -> Result<Option<i64>, String> {
    let (mut uris, mut newest) = (Vec::<Value>::new(), since);
    // Newest first: stop at the first one already saved. ponytail: 600 per run, the rest next run.
    for offset in (0..600).step_by(60) {
        let page = shell::call("ext_request", json!({"peer": id, "v": {"op": "photos", "album": "", "offset": offset, "limit": 60}})).await?;
        let items = page["items"].as_array().cloned().unwrap_or_default();
        let date = |it: &Value| it["date"].as_f64().unwrap_or(0.) as i64;
        let fresh: Vec<&Value> = items.iter().filter(|it| date(it) > since).collect();
        for it in &fresh {
            uris.push(it["uri"].clone());
            newest = newest.max(date(it));
        }
        if fresh.len() < items.len() || items.len() < 60 {
            break;
        }
    }
    if uris.is_empty() {
        return Ok(None);
    }
    shell::call("fetch_photos", json!({"peer": id, "uris": uris})).await?;
    Ok(Some(newest))
}

// ---------------------------------------------------------------------------------- updates

fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    use std::os::windows::process::CommandExt;
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32").join("curl.exe");
    let out = std::process::Command::new(exe).args(args).creation_flags(0x0800_0000).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if e.is_empty() { "No connection".into() } else { e });
    }
    Ok(out.stdout)
}

fn newer(a: &str, b: &str) -> bool {
    let parse = |s: &str| s.trim_start_matches('v').split(['.', '-', '+']).take(3).map(|n| n.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parse(a) > parse(b)
}

fn verify(bytes: &[u8], sig: &str) -> Result<(), String> {
    use base64::Engine;
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.decode(s.trim()).ok().and_then(|b| String::from_utf8(b).ok());
    let pk = minisign_verify::PublicKey::decode(&b64(PUBKEY).ok_or("Bad key")?).map_err(|e| e.to_string())?;
    let sig = minisign_verify::Signature::decode(&b64(sig).ok_or("Bad signature")?).map_err(|e| e.to_string())?;
    pk.verify(bytes, &sig, true).map_err(|_| "The download isn't signed by Bun Connect".to_string())
}

/// A newer version, downloaded and checked (none: this is the latest).
fn check() -> Result<Option<Ready>, String> {
    let v: Value = serde_json::from_slice(&curl(&["-fsSL", "--max-time", "30", LATEST])?).map_err(|e| e.to_string())?;
    let version = v["version"].as_str().unwrap_or_default().trim_start_matches('v').to_string();
    if !newer(&version, env!("CARGO_PKG_VERSION")) && std::env::var_os("BUNC_UPDATE_TEST").is_none() {
        return Ok(None);
    }
    let p = &v["platforms"]["windows-x86_64"];
    let (url, sig) = (p["url"].as_str().ok_or("No Windows download")?, p["signature"].as_str().ok_or("No signature")?);
    let bytes = curl(&["-fsSL", "--max-time", "900", url])?;
    verify(&bytes, sig)?;
    let path = std::env::temp_dir().join(format!("Bun Connect {version} setup.exe"));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(Some(Ready { version, path }))
}

/// Settings' "Check for updates": `done` gets the new version, if any.
pub fn check_now(cx: &mut App, done: impl FnOnce(Result<Option<String>, String>, &mut App) + 'static) {
    cx.spawn(async move |cx| {
        let r = shell::runtime().spawn_blocking(check).await.map_err(|e| e.to_string()).and_then(|r| r);
        cx.update(|cx| {
            let v = r.map(|r| {
                r.map(|ready| {
                    let v = ready.version.clone();
                    crate::store(cx).update(cx, |s, _| s.update = Some(ready));
                    v
                })
            });
            done(v, cx);
        });
    })
    .detach();
}

/// The automatic check. Installs at once while nobody uses the PC (window closed, no device
/// connected); otherwise the window offers a restart.
async fn auto_check(cx: &mut AsyncApp) {
    if !cx.update(|cx| crate::store(cx).read(cx).prefs.auto_update) {
        return;
    }
    let Ok(Ok(Some(ready))) = shell::runtime().spawn_blocking(check).await else { return };
    cx.update(|cx| {
        let store = crate::store(cx);
        let unused = store.read(cx).peers.iter().all(|p| !p.online);
        let v = ready.version.clone();
        store.update(cx, |s, cx| {
            s.update = Some(ready);
            s.toast(Toast::info(format!("Bun Connect {v} is ready")).text("Restarts in a few seconds.").act(ToastAct::Restart), cx);
        });
        if unused && cx.global::<crate::Shell>().main.is_none() {
            install(cx);
        }
    });
}

/// Quit into the installer; it starts Bun Connect again when done (with the window if it was open).
pub fn install(cx: &mut App) {
    let Some(ready) = crate::store(cx).read(cx).update.clone() else { return };
    if cx.global::<crate::Shell>().main.is_some() {
        let _ = std::fs::write(crate::data_dir(cx).join(crate::SHOW_ONCE), "");
    }
    let args: Vec<String> = std::env::args().skip(1).filter(|a| a == "--hidden").collect();
    match std::process::Command::new(&ready.path).args(["/S", "/UPDATE", "/R", "/ARGS"]).args(args).spawn() {
        Ok(_) => {
            shell::shutdown();
            crate::tray::remove();
            std::process::exit(0)
        }
        Err(e) => crate::store(cx).update(cx, |s, cx| s.toast(Toast::err(format!("Couldn't start the update: {e}")), cx)),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() {
        assert!(super::newer("0.2.1", "0.2.0"));
        assert!(super::newer("1.0.0", "0.9.9"));
        assert!(!super::newer("0.1.6", "0.2.0"));
        assert!(!super::newer("0.2.0", "0.2.0"));
    }
}
