//! Bun Connect for the PC, drawn with GPUI on top of `bunc_shell` (the core and the same commands
//! the Tauri app's page calls). The main window opens on demand and is closed, not hidden, when the
//! user closes it, so a Bun Connect in the tray holds no UI at all; the core, the tray icon, the
//! notch and the background jobs live outside any window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dialogs;
mod jobs;
mod main_view;
mod notch;
mod screen;
mod store;
mod sys;
#[cfg(windows)]
mod tray;
mod ui;

use bunc_shell as shell;
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures::StreamExt;
use gpui_kit::*;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use store::Store;

/// What reaches the UI thread from elsewhere: the core, a second launch, the tray.
pub enum Msg {
    Event(Value),
    Toast(String, String),
    ShowMain,
    Args(Vec<String>),
    Quit,
    /// A thumbnail made off the UI thread.
    Thumb(String, Option<Arc<RenderImage>>),
    /// Pictures no longer shown: the windows let go of them.
    DropImages(Vec<Arc<RenderImage>>),
}

static TX: OnceLock<UnboundedSender<Msg>> = OnceLock::new();

/// To the UI thread, from any thread.
pub fn send(m: Msg) {
    if let Some(tx) = TX.get() {
        let _ = tx.unbounded_send(m);
    }
}

/// The main window has the focus (the core then keeps its alerts in it).
pub static FOCUSED: AtomicBool = AtomicBool::new(false);

struct Bridge(UnboundedSender<Msg>);

impl shell::Host for Bridge {
    fn emit(&self, v: Value) {
        let _ = self.0.unbounded_send(Msg::Event(v));
    }
    fn toast(&self, title: &str, text: &str) {
        let _ = self.0.unbounded_send(Msg::Toast(title.into(), text.into()));
    }
    fn focused(&self) -> bool {
        FOCUSED.load(Relaxed)
    }
    fn show_main(&self) {
        let _ = self.0.unbounded_send(Msg::ShowMain);
    }
}

/// App-wide handles: where messages go, the open windows, how this run started.
pub struct Shell {
    pub store: Entity<Store>,
    pub tx: UnboundedSender<Msg>,
    pub main: Option<AnyWindowHandle>,
    pub notch: Option<AnyWindowHandle>,
    pub data_dir: PathBuf,
    /// A test copy (BUNC_DATA_DIR): no system notifications, no Windows integration.
    pub test: bool,
}
impl Global for Shell {}

pub fn store(cx: &App) -> Entity<Store> {
    cx.global::<Shell>().store.clone()
}

/// `--hidden`: Windows starts the installed copy at sign-in with it, straight into the tray.
const HIDDEN: &str = "--hidden";
/// Marker: show the window on the next start even if started hidden (after an update the user started).
pub const SHOW_ONCE: &str = "show-once";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let test = std::env::var_os("BUNC_DATA_DIR").is_some();
    let data_dir = std::env::var_os("BUNC_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("com.buneco.bunconnect"));
    let _ = std::fs::create_dir_all(&data_dir);
    // Another copy runs on this data folder: it takes our arguments and shows itself.
    let Some(instance) = sys::claim_instance(&data_dir, &args) else { return };
    let (tx, rx) = unbounded();
    let _ = TX.set(tx.clone());
    if let Err(e) = shell::start(data_dir.clone(), shell::default_download_dir(), Arc::new(Bridge(tx.clone()))) {
        sys::fatal(&format!("Bun Connect couldn't start: {e}"));
        return;
    }
    sys::serve_instance(instance, tx.clone());
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| start(cx, data_dir, args, tx, rx, test));
}

/// The order matters: of two bindings as deep, the later wins, and one without a context counts as
/// the deepest.
fn bind_keys(cx: &mut App) {
    // Before the text boxes' own Ctrl+V (bound by init), or nothing could be pasted into them.
    cx.bind_keys([KeyBinding::new("ctrl-v", main_view::PasteFiles, None)]);
    gpui_kit::init(cx);
    cx.bind_keys([KeyBinding::new("ctrl-c", gpui_kit::base::input::Copy, Some("NotchChat"))]);
    // On another PC's screen (screen.rs) these keys are for that PC, not this app.
    cx.bind_keys(["tab", "shift-tab", "ctrl-c", "ctrl-v"].map(|k| KeyBinding::new(k, NoAction, Some("Screen"))));
}

fn start(cx: &mut App, data_dir: PathBuf, args: Vec<String>, tx: UnboundedSender<Msg>, rx: UnboundedReceiver<Msg>, test: bool) {
    bind_keys(cx);
    if !test {
        cx.set_app_identity("com.buneco.bunconnect", "Bun Connect");
    }
    cx.set_quit_mode(QuitMode::Explicit);
    let store = cx.new(|cx| Store::new(data_dir.clone(), cx));
    cx.set_global(Shell { store: store.clone(), tx: tx.clone(), main: None, notch: None, data_dir: data_dir.clone(), test });
    ui::apply_theme(None, cx);
    cx.on_action(|_: &main_view::PasteFiles, cx| main_view::paste(cx));
    // A system notification clicked: back to the app.
    cx.on_system_notification_response(|r, cx| {
        let peer = r.tag.strip_prefix("chat:").map(str::to_string);
        open_main(peer, r.action_id.is_some() || r.tag.starts_with("chat:"), cx);
    });
    cx.on_window_closed(|cx, id| {
        let sh = cx.global_mut::<Shell>();
        if sh.notch.is_some_and(|h| h.window_id() == id) {
            sh.notch = None;
        }
        if !sh.main.is_some_and(|h| h.window_id() == id) {
            return;
        }
        sh.main = None;
        FOCUSED.store(false, Relaxed);
        if sys::keep_running(&cx.global::<Shell>().data_dir) {
            tray_hint(cx);
            // Give back what the window used once it's gone (unless it's open again by then).
            cx.spawn(async |cx| {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                if cx.update(|cx| cx.global::<Shell>().main.is_none()) {
                    sys::trim();
                }
            })
            .detach();
        } else {
            quit(cx);
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        let mut rx = rx;
        while let Some(m) = rx.next().await {
            cx.update(|cx| handle(m, cx));
        }
    })
    .detach();
    #[cfg(windows)]
    tray::create(tx);
    if notch::load_cfg(&data_dir).on {
        notch::open(cx);
    }
    sys::integrate(&data_dir, test);
    let show_once = std::fs::remove_file(data_dir.join(SHOW_ONCE)).is_ok();
    if args.iter().any(|a| a == shell::SEND_ARG) {
        send_pick(&args, cx);
    } else if show_once || !(args.iter().any(|a| a == HIDDEN) || sys::at_signin()) {
        show_main(cx);
    }
    jobs::start(cx);
}

fn handle(m: Msg, cx: &mut App) {
    match m {
        Msg::Event(v) => {
            // A device wants to be a screen of this PC, or this PC one of another: someone is waiting.
            let wants = match v["type"].as_str() {
                Some("ask") => v["what"] == "display",
                Some("second_screen_setup" | "display_open") => true,
                _ => false,
            };
            store(cx).update(cx, |s, cx| s.on_event(v, cx));
            if wants {
                show_main(cx);
            }
        }
        Msg::Toast(title, text) => system_toast("bunc", &title, &text, cx),
        Msg::ShowMain => show_main(cx),
        Msg::Args(args) => send_pick(&args, cx),
        Msg::Quit => quit(cx),
        Msg::Thumb(path, img) => {
            ui::thumb_made(path, img);
            cx.refresh_windows();
        }
        Msg::DropImages(old) => {
            for w in cx.windows() {
                let _ = w.update(cx, |_, window, _| {
                    for i in &old {
                        let _ = window.drop_image(i.clone());
                    }
                });
            }
        }
    }
}

/// A Windows notification. A test copy (BUNC_DATA_DIR) only prints it: it has no app identity of
/// its own to show one under.
pub fn system_toast(tag: &str, title: &str, text: &str, cx: &mut App) {
    if cx.global::<Shell>().test {
        eprintln!("toast: {title} | {text}");
        return;
    }
    cx.show_system_notification(SystemNotification { tag: tag.to_string().into(), title: title.to_string().into(), body: text.to_string().into(), actions: vec![] });
}

/// Once per run: say where the app went when its window closed.
fn tray_hint(cx: &mut App) {
    static SHOWN: AtomicBool = AtomicBool::new(false);
    if !SHOWN.swap(true, Relaxed) {
        system_toast("tray", "Bun Connect is still running", "Your devices can still reach this PC. Open it from the tray icon; quit from its menu.", cx);
    }
}

/// Bring the main window up, opening it if it was closed.
pub fn show_main(cx: &mut App) {
    if let Some(h) = cx.global::<Shell>().main {
        if h.update(cx, |_, window, _| window.activate_window()).is_ok() {
            return;
        }
        cx.global_mut::<Shell>().main = None;
    }
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(960.), px(640.)), cx))),
        window_min_size: Some(size(px(760.), px(560.))),
        focus: true,
        show: true,
        ..gpui_kit::component::TitleBar::window_options()
    };
    gpui_kit::open_window(opts, cx, |window, cx| {
        window.set_window_title("Bun Connect");
        cx.global_mut::<Shell>().main = Some(window.window_handle());
        cx.new(|cx| main_view::MainView::new(window, cx))
    })
    .detach_and_log_err(cx);
}

/// The notch or a notification asked for one device's panel (or its chat).
pub fn open_main(peer: Option<String>, chat: bool, cx: &mut App) {
    show_main(cx);
    if let Some(p) = peer {
        store(cx).update(cx, |s, cx| s.open_peer(&p, chat, cx));
    }
}

pub fn quit(cx: &mut App) {
    shell::shutdown();
    #[cfg(windows)]
    tray::remove();
    cx.quit();
}

/// Explorer's "Send with Bun Connect" starts us once per picked file: gather them, then ask once
/// which device gets them. A launch without it just shows the window.
fn send_pick(args: &[String], cx: &mut App) {
    static GEN: AtomicU64 = AtomicU64::new(0);
    let Some(i) = args.iter().position(|a| a == shell::SEND_ARG) else { return show_main(cx) };
    shell::add_send_pick(args[i + 1..].iter().cloned());
    let me = GEN.fetch_add(1, Relaxed) + 1;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(400)).await;
        if GEN.load(Relaxed) != me {
            return;
        }
        let list: Vec<String> = shell::get("take_send_pick", serde_json::json!({})).await.unwrap_or_default();
        cx.update(|cx| {
            show_main(cx);
            store(cx).update(cx, |s, cx| {
                s.send_pick.extend(list);
                cx.notify();
            });
        });
    })
    .detach();
}

pub fn data_dir(cx: &App) -> &Path {
    &cx.global::<Shell>().data_dir
}

#[cfg(test)]
mod tests {
    use gpui_kit::{KeyContext, Keystroke};

    /// Ctrl+V in a text box is the box's own, not the app-wide "send the copied files".
    #[test]
    fn ctrl_v_pastes_into_text_boxes() {
        gpui_kit::platform::headless().run(|cx| {
            super::bind_keys(cx);
            let keys = cx.key_bindings();
            let first = |contexts: &[&str]| {
                let stack: Vec<_> = contexts.iter().map(|c| KeyContext::parse(c).unwrap()).collect();
                let (found, _) = keys.borrow().bindings_for_input(&[Keystroke::parse("ctrl-v").unwrap()], &stack);
                found.first().map(|b| b.action().name().to_string())
            };
            assert_eq!(first(&["Input"]).as_deref(), Some("input::Paste"));
            assert_eq!(first(&[]).as_deref(), Some("bunc::PasteFiles"));
            assert_eq!(first(&["Screen"]), None);
            cx.quit();
        });
    }
}
