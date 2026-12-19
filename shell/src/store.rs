//! The Microsoft Store copy (an MSIX package, see desktop/msix/). The same build runs from an installer or
//! from the Store; inside the Store's package Windows keeps its registry writes private, so starting
//! with Windows uses the package's startup task, and the Store (not the app) installs updates.

/// The startup task's id in desktop/msix/AppxManifest.xml.
const TASK: &str = "BunConnectStartup";

/// Running from the Store's package (it has a package identity; the installer's copy has none).
pub fn packaged() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| windows::ApplicationModel::Package::Current().is_ok())
}

/// Windows started it at sign-in (the startup task): stay in the tray.
pub fn started_at_signin() -> bool {
    use windows::ApplicationModel::Activation::ActivationKind;
    windows::ApplicationModel::AppInstance::GetActivatedEventArgs()
        .and_then(|a| a.Kind())
        .is_ok_and(|k| k == ActivationKind::StartupTask)
}

/// Start with Windows: read, or turn on or off and read back. Off by the user in Windows' own
/// Startup settings can't be turned back on from here; Windows says so with DisabledByUser.
pub fn autostart(on: Option<bool>) -> Result<bool, String> {
    use windows::ApplicationModel::{StartupTask, StartupTaskState as S};
    let e = |e: windows::core::Error| e.message().to_string();
    let task = StartupTask::GetAsync(&TASK.into()).and_then(|o| o.join()).map_err(e)?;
    match on {
        Some(true) => {
            let s = task.RequestEnableAsync().and_then(|o| o.join()).map_err(e)?;
            if s == S::DisabledByUser {
                return Err("Turned off in Windows Settings → Apps → Startup. Turn it on there.".into());
            }
        }
        Some(false) => task.Disable().map_err(e)?,
        None => {}
    }
    let s = task.State().map_err(e)?;
    Ok(s == S::Enabled || s == S::EnabledByPolicy)
}
