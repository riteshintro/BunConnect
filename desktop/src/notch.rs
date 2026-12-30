//! The notch: a small window at the top of the screen with the phone's news and shortcuts. A thin
//! line until pointed at; it pops out for messages, notifications and transfers. It sizes itself
//! to what it shows. It looks as the Tauri page's does (apps/app/src/components/notch.tsx): black
//! whatever the theme, in Tailwind's sizes and colors.

use crate::shell;
use crate::store::{finished, ChatMsg, Notif, Peer, Store, StoreEvent, Transfer};
use crate::ui::{self, icon, Weight};
use crate::Shell;
use gpui_kit::base::{input::Copy, SelectableText, TextSelection, TextSelectionLayer};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Cfg {
    pub on: bool,
    /// The pill stays on screen (else only a thin line until pointed at).
    pub always: bool,
    /// Pops out for news.
    pub pop: bool,
    /// Left (0) to right (1) along the top of the screen.
    pub pos: f32,
}

impl Default for Cfg {
    fn default() -> Self {
        Self { on: false, always: false, pop: true, pos: 0.5 }
    }
}

const FILE: &str = "notch.json";
const POP: Duration = Duration::from_secs(6);

pub fn load_cfg(dir: &Path) -> Cfg {
    std::fs::read(dir.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Settings changed: save, open or close the window, move it.
pub fn set_cfg(cfg: Cfg, cx: &mut App) {
    let store = crate::store(cx);
    store.update(cx, |s, cx| {
        s.notch = cfg;
        if let Ok(b) = serde_json::to_vec(&cfg) {
            let _ = std::fs::write(s.data_dir().join(FILE), b);
        }
        cx.notify();
    });
    let open_now = cx.global::<Shell>().notch.is_some();
    if cfg.on && !open_now {
        open(cx);
    } else if !cfg.on && open_now {
        close(cx);
    }
}

pub fn open(cx: &mut App) {
    if cx.global::<Shell>().notch.is_some() {
        return;
    }
    let display = cx.primary_display();
    let pos = crate::store(cx).read(cx).notch.pos;
    let bounds = display.as_ref().map(|d| {
        let b = d.bounds();
        let w = px(96.);
        Bounds::new(point(b.origin.x + (b.size.width - w) * pos, b.origin.y), size(w, px(14.)))
    });
    let opts = WindowOptions {
        titlebar: None,
        kind: WindowKind::PopUp,
        focus: false,
        show: true,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: display.map(|d| d.id()),
        window_background: WindowBackgroundAppearance::Transparent,
        window_bounds: bounds.map(WindowBounds::Windowed),
        ..Default::default()
    };
    cx.open_window(opts, |window, cx| {
        window.set_window_title("Bun Connect notch");
        frameless(crate::sys::hwnd_of(window));
        cx.global_mut::<Shell>().notch = Some(window.window_handle());
        cx.new(|cx| Notch::new(window, cx))
    })
    .detach();
}

pub fn close(cx: &mut App) {
    if let Some(h) = cx.global_mut::<Shell>().notch.take() {
        let _ = h.update(cx, |_, window, _| window.remove_window());
    }
}

/// GPUI gives a pop-up window a frame (a caption, all of it but the top hidden): the notch sat
/// inset in it, cut off at the bottom, and Windows wouldn't let the window get as small as the
/// line. Off with it.
fn frameless(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION, WS_POPUP};
    if hwnd == 0 {
        return;
    }
    let h = HWND(hwnd as _);
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_STYLE) & !(WS_CAPTION.0 as isize) | WS_POPUP.0 as isize;
        SetWindowLongPtrW(h, GWL_STYLE, style);
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Windows' "Animation effects" (prefers-reduced-motion in the Tauri page), and GPUI's own switch.
fn motion(cx: &App) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut on = 1i32;
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut i32 as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    on != 0 && !cx.reduce_motion()
}

/// CSS's cubic-bezier(x1, y1, x2, y2) timing function.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 {
    move |t| {
        let at = |a: f32, b: f32, s: f32| 3. * a * s * (1. - s) * (1. - s) + 3. * b * s * s * (1. - s) + s * s * s;
        let (mut lo, mut hi) = (0f32, 1f32);
        for _ in 0..20 {
            let mid = (lo + hi) / 2.;
            if at(x1, x2, mid) < t {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        at(y1, y2, (lo + hi) / 2.)
    }
}

#[derive(Clone)]
enum Pop {
    Chat { peer: String, text: String },
    Notif(Notif),
}

#[derive(PartialEq, Clone, Copy)]
enum View {
    Drop,
    Open,
    Err,
    ChatPop,
    NotifPop,
    Xfer,
    Pill,
    Line,
}

pub struct Notch {
    store: Entity<Store>,
    hwnd: isize,
    /// The size and place last given to the window.
    placed: Rc<Cell<(Size<Pixels>, f32)>>,
    /// Pointed at.
    hover: bool,
    open: bool,
    pinned: bool,
    chat: bool,
    files: bool,
    pop: Option<(Pop, u64)>,
    notif: Option<Notif>,
    xfer: Option<Transfer>,
    /// Sent from the notch: its transfer shows even with pop-outs off.
    mine: bool,
    /// The chat's file picker is open.
    picking: bool,
    err: Option<(String, u64)>,
    tick: u64,
    /// Shrinking back into the pill; what hides it takes effect after.
    closing: Option<View>,
    last_tap: Option<Instant>,
    input: Entity<TextareaState>,
    hover_task: Option<Task<()>>,
    press: Option<(Point<Pixels>, String)>,
    /// The chat's messages, kept scrolled to the newest.
    chat_scroll: ScrollHandle,
    chat_history_focus: FocusHandle,
    chat_len: usize,
    _subs: Vec<Subscription>,
}

// The notch is black whatever the theme: Tailwind 4's colors, as in notch.tsx.
fn zinc(n: u32) -> Hsla {
    rgb(match n {
        50 => 0xfafafa,
        100 => 0xf4f4f5,
        200 => 0xe4e4e7,
        300 => 0xd4d4d8,
        400 => 0x9f9fa9,
        500 => 0x71717b,
        600 => 0x52525c,
        700 => 0x3f3f46,
        800 => 0x27272a,
        950 => 0x09090b,
        _ => 0x18181b,
    })
    .into()
}

fn blue() -> Hsla {
    rgb(0x155dfc).into() // blue-600
}

fn red_text() -> Hsla {
    rgb(0xffa2a2).into() // red-300
}

/// Tailwind's sizes the notch uses: text-xs is 12 px on 16; other text keeps text-sm's ratio
/// (13 px text gets 18.6 px), as the page's does.
trait Tw: Styled + Sized {
    fn xs(self) -> Self {
        self.text_xs().line_height(rems(1.))
    }
    fn s13(self) -> Self {
        self.text_size(px(13.))
    }
    fn s11(self) -> Self {
        self.text_size(px(11.))
    }
}
impl<T: Styled> Tw for T {}

/// A phone, or a monitor for any other device (DevIcon in notch.tsx).
fn dev_icon(p: Option<&Peer>) -> Icon {
    icon(if p.is_some_and(|p| !p.phone()) { "monitor" } else { "smartphone" })
}

/// A button was pressed: the press isn't a tap on the notch (`Notch::tap`). Its listeners run before
/// the window's. ponytail: one flag for the process, as there's one notch window.
static BUTTON: AtomicBool = AtomicBool::new(false);

trait Button: InteractiveElement + Sized {
    fn button(self) -> Self {
        self.on_mouse_down(MouseButton::Left, |_, _, _| BUTTON.store(true, Relaxed))
    }
}
impl<T: InteractiveElement> Button for T {}

/// A round dark button with an icon: Back, the paperclip.
fn round(id: &'static str, ic: &str, side: f32) -> Stateful<Div> {
    div().id(id).button().size(px(side)).flex_none().flex().items_center().justify_center().rounded_full().bg(zinc(900)).hover(|s| s.bg(zinc(800))).child(icon(ic).size_4())
}

/// A white pill button: Reply, Send, Copy.
fn light(id: &'static str) -> Stateful<Div> {
    h_flex().id(id).button().h_8().flex_none().gap_1p5().px_3().rounded_full().bg(zinc(50)).xs().font_semibold().text_color(zinc(950))
}

/// One line of text, cut short with "…" (line breaks run on, as in the page).
fn line(text: &str) -> Div {
    div().min_w_0().truncate().child(text.replace('\n', " "))
}

/// lucide's pin, filled (the pinned button's).
const PIN_FILLED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>"#;

/// The black shape `p` of the way from the pill (0) to the whole `w`×`h` panel (1); clip-path in
/// the page's notch-grow and notch-shrink.
fn grown(d: Div, w: f32, h: f32, p: f32) -> Div {
    if p >= 1. {
        return d.inset_0().rounded_b(px(28.));
    }
    let sw = 220. + (w - 220.) * p;
    d.top_0().left(px((w - sw) / 2.)).w(px(sw)).h(px(34. + (h - 34.).max(0.) * p)).rounded_b(px(18. + 10. * p))
}

impl Notch {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = crate::store(cx);
        let input = cx.new(|cx| TextareaState::new(window, cx).submit_on_enter(true).auto_grow(1, 5));
        let subs = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe(&store, |this, store, e: &StoreEvent, cx| {
                let (cfg, quiet) = {
                    let s = store.read(cx);
                    (s.notch, matches!(e, StoreEvent::Notif(n) if s.modes.contains_key(&n.pkg)))
                };
                match e {
                    StoreEvent::Chat { peer, text } if cfg.pop => this.pop(Pop::Chat { peer: peer.clone(), text: text.clone() }, cx),
                    StoreEvent::Notif(n) => {
                        this.notif = Some(n.clone());
                        if cfg.pop && !quiet {
                            this.pop(Pop::Notif(n.clone()), cx);
                        }
                    }
                    StoreEvent::Transfer(t) if cfg.pop || this.mine => {
                        // How one ended shows only if it was showing.
                        if !finished(&t.state) || this.xfer.as_ref().is_some_and(|x| x.job == t.job) {
                            this.xfer = Some(t.clone());
                        }
                        if finished(&t.state) {
                            let job = t.job;
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(Duration::from_millis(1800)).await;
                                let _ = this.update(cx, |n, cx| {
                                    n.shrink(
                                        View::Xfer,
                                        move |n| {
                                            if n.xfer.as_ref().is_some_and(|x| x.job == job && finished(&x.state)) {
                                                n.xfer = None;
                                                n.mine = false;
                                            }
                                        },
                                        cx,
                                    )
                                });
                            })
                            .detach();
                        }
                        cx.notify();
                    }
                    _ => {}
                }
            }),
            cx.subscribe_in(&input, window, |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { shift: false, .. } => this.send_chat(window, cx),
                _ => cx.notify(), // the send button and the focus ring follow
            }),
            // Clicked away with nothing typed: the chat closes (not for the file picker it opened).
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.chat && !this.picking && this.input.read(cx).value().trim().is_empty() {
                    this.chat = false;
                    this.close(true, cx);
                    cx.notify();
                }
            }),
        ];
        Self {
            store,
            hwnd: crate::sys::hwnd_of(window),
            placed: Rc::new(Cell::new((Size::default(), -1.))),
            hover: false,
            open: false,
            pinned: false,
            chat: false,
            files: false,
            pop: None,
            notif: None,
            xfer: None,
            mine: false,
            picking: false,
            err: None,
            tick: 0,
            closing: None,
            last_tap: None,
            input,
            hover_task: None,
            press: None,
            chat_scroll: ScrollHandle::new(),
            chat_history_focus: cx.focus_handle(),
            chat_len: 0,
            _subs: subs,
        }
    }

    fn pop(&mut self, p: Pop, cx: &mut Context<Self>) {
        self.tick += 1;
        let t = self.tick;
        let v = if matches!(p, Pop::Chat { .. }) { View::ChatPop } else { View::NotifPop };
        self.pop = Some((p, t));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(POP).await;
            let _ = this.update(cx, |n, cx| {
                let mine = move |n: &Self| n.pop.as_ref().is_some_and(|p| p.1 == t);
                if mine(n) {
                    n.shrink(v, move |n| if mine(n) { n.pop = None }, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn fail(&mut self, e: String, cx: &mut Context<Self>) {
        self.tick += 1;
        let t = self.tick;
        self.err = Some((e, t));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(3500)).await;
            let _ = this.update(cx, |n, cx| {
                let mine = move |n: &Self| n.err.as_ref().is_some_and(|e| e.1 == t);
                if mine(n) {
                    n.shrink(View::Err, move |n| if mine(n) { n.err = None }, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Shrinks `v` back into the pill, then does `then` (what hides it). At once if `v` isn't
    /// showing (the open notch stays over news that ends) or without animations.
    fn shrink(&mut self, v: View, then: impl FnOnce(&mut Self) + 'static, cx: &mut Context<Self>) {
        if self.view(cx) != v || !motion(cx) {
            then(self);
            return cx.notify();
        }
        self.closing = Some(v);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let _ = this.update(cx, |n, cx| {
                if n.closing == Some(v) {
                    n.closing = None;
                }
                then(n);
                cx.notify();
            });
        })
        .detach();
    }

    /// The device it's about: the first phone connected, else the first device connected.
    fn dev(&self, cx: &App) -> Option<Peer> {
        let s = self.store.read(cx);
        s.peers.iter().find(|p| p.online && p.phone()).or_else(|| s.peers.iter().find(|p| p.online)).cloned()
    }

    /// The device's battery, when known.
    fn level(&self, dev: &Option<Peer>, cx: &App) -> Option<f64> {
        let st = self.store.read(cx).status.get(&dev.as_ref()?.id)?;
        (st.battery > 0.0).then(|| st.battery.round())
    }

    fn open_now(&mut self, cx: &mut Context<Self>) {
        if self.closing == Some(View::Open) {
            self.closing = None;
        }
        if !self.open {
            self.open = true;
            if let Some(d) = self.dev(cx).filter(|d| d.phone()) {
                crate::jobs::phone_status(d.id, cx);
            }
        }
        cx.notify();
    }

    /// The open notch shrinks away; `force`: even while pointed at. Pinned or chatting, it stays.
    fn close(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.pinned || self.chat || (self.hover && !force) {
            return;
        }
        self.shrink(
            View::Open,
            move |n| {
                if !n.pinned && !n.chat && (force || !n.hover) {
                    n.open = false;
                    n.files = false;
                }
            },
            cx,
        );
    }

    fn close_soon(&mut self, cx: &mut Context<Self>) {
        self.hover_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update(cx, |n, cx| n.close(false, cx));
        }));
    }

    fn on_hover(&mut self, h: bool, cx: &mut Context<Self>) {
        self.hover = h;
        if !h {
            return self.close_soon(cx);
        }
        // A short wait, so a pointer passing by on its way to a tab or menu doesn't pop it open.
        self.hover_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let _ = this.update(cx, |n, cx| {
                if n.hover {
                    n.open_now(cx);
                }
            });
        }));
    }

    /// A click on the notch, not on one of its buttons nor in the chat, opens it; two in a row pin
    /// it open (or let it go).
    fn tap(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.last_tap.is_some_and(|t| now - t < Duration::from_millis(450)) {
            self.last_tap = None;
            self.toggle_pin(cx);
        } else {
            self.last_tap = Some(now);
            self.open_now(cx);
        }
    }

    fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        self.pinned = !self.pinned;
        if self.pinned {
            self.open_now(cx);
        } else {
            self.close(true, cx);
        }
        cx.notify();
    }

    fn send_files(&mut self, peer: String, paths: Vec<String>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        self.mine = true;
        let f = shell::call("send", json!({"peer": peer, "paths": paths}));
        cx.spawn(async move |this, cx| {
            if let Err(e) = f.await {
                let _ = this.update(cx, |n, cx| n.fail(e, cx));
            }
        })
        .detach();
    }

    fn pick_and_send(&mut self, peer: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let paths = ui::pick(cx, false, true).await;
            let _ = this.update(cx, |n, cx| n.send_files(peer, paths, cx));
        })
        .detach();
    }

    /// Files dropped: the device under them, else the only one connected.
    fn drop_files(&mut self, target: Option<String>, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let paths: Vec<String> = paths.paths().iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let online: Vec<String> = self.store.read(cx).peers.iter().filter(|p| p.online).map(|p| p.id.clone()).collect();
        match target.or_else(|| (online.len() == 1).then(|| online[0].clone())) {
            Some(id) => self.send_files(id, paths, cx),
            None => self.fail(if online.is_empty() { "No device is connected".into() } else { "Drop the files onto one of your devices".into() }, cx),
        }
    }

    fn send_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        let Some(peer) = self.dev(cx).map(|p| p.id) else { return };
        if text.is_empty() {
            return;
        }
        self.input.update(cx, |s, cx| s.set_value("", window, cx));
        cx.spawn(async move |this, cx| {
            let r: Result<(), String> = async {
                shell::call("ext_request", json!({"peer": peer, "v": {"op": "chat", "text": text}})).await?;
                let msg = ChatMsg { id: None, me: true, text, at: crate::store::now_ms(), files: None, path: None };
                shell::call("chat_add", json!({"peer": peer, "msg": msg})).await?;
                Ok(())
            }
            .await;
            if let Err(e) = r {
                let _ = this.update(cx, |n, cx| n.fail(e, cx));
            }
        })
        .detach();
    }

    fn start_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.dev(cx).map_or(String::new(), |d| d.name);
        self.chat = true;
        self.open = true;
        self.pop = None;
        self.chat_len = usize::MAX; // opens on the newest message
        window.activate_window();
        self.input.update(cx, |s, cx| {
            s.set_placeholder(format!("Message {name}"), window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn view(&self, cx: &App) -> View {
        let cfg = self.store.read(cx).notch;
        if cx.has_active_drag() {
            View::Drop
        } else if self.open || self.pinned || self.chat {
            View::Open
        } else if self.err.is_some() {
            View::Err
        } else if matches!(self.pop, Some((Pop::Chat { .. }, _))) {
            View::ChatPop
        } else if matches!(self.pop, Some((Pop::Notif(_), _))) {
            View::NotifPop
        } else if self.xfer.is_some() {
            View::Xfer
        } else if cfg.always {
            View::Pill
        } else {
            View::Line
        }
    }

    /// The window has been given width `w`. Until then what's drawn would show up shifted once it has.
    fn fits(&self, w: f32) -> bool {
        (f32::from(self.placed.get().0.width) - w).abs() < 0.5
    }

    /// A pop-out or the open notch: `w` wide, black, growing out of the pill with its contents
    /// fading in after (or shrinking back into it, contents first, while `closing`).
    fn shell(&self, v: View, w: f32, body: Div, cx: &App) -> AnyElement {
        let body = body.relative().px_4().pt_2p5().pb(px(if v == View::Open { 16. } else { 14. }));
        let shape = div().absolute().bg(black());
        let h = f32::from(self.placed.get().0.height); // this view's once it has been laid out
        // Unseen (`fits`), it doesn't start growing yet.
        let (shape, body): (AnyElement, AnyElement) = if !motion(cx) || !self.fits(w) {
            (grown(shape, w, h, 1.).into_any_element(), body.into_any_element())
        } else if self.closing == Some(v) {
            (
                shape.with_animation(("shrink", v as usize), Animation::new(Duration::from_millis(200)).with_easing(bezier(0.5, 0., 0.75, 0.)), move |d, e| grown(d, w, h, 1. - e)).into_any_element(),
                body.with_animation(("hide", v as usize), Animation::new(Duration::from_millis(100)).with_easing(bezier(0.42, 0., 1., 1.)), |d, e| d.opacity(1. - e)).into_any_element(),
            )
        } else {
            let ease = bezier(0., 0., 0.58, 1.);
            (
                shape.with_animation(("grow", v as usize), Animation::new(Duration::from_millis(320)).with_easing(bezier(0.2, 0.9, 0.25, 1.)), move |d, e| grown(d, w, h, e)).into_any_element(),
                // 200 ms after a wait of 110.
                body.with_animation(("show", v as usize), Animation::new(Duration::from_millis(310)).with_easing(move |t| ease(((t * 310. - 110.) / 200.).max(0.))), |d, e| d.opacity(e).top(px(4. * e - 4.)))
                    .into_any_element(),
            )
        };
        div().flex_none().relative().w(px(w)).child(shape).child(body).into_any_element()
    }

    fn notif_card(&self, n: &Notif, bare: bool, cx: &App) -> Div {
        let letter = n.app.chars().next().unwrap_or('?').to_uppercase().to_string();
        let from = self.store.read(cx).peer(&n.peer).map_or(String::new(), |p| format!(" · {}", p.name));
        let head = if n.title.is_empty() { n.app.clone() } else { n.title.replace('\n', " ") };
        let all = format!("{head} · {}{from}", n.app);
        let rest = HighlightStyle { color: Some(zinc(400)), font_weight: Some(FontWeight::NORMAL), ..Default::default() };
        let peer = n.peer.clone();
        h_flex()
            .gap_3()
            .when(!bare, |d| d.rounded_2xl().bg(zinc(900)).px_3().py_2p5())
            .child(
                h_flex()
                    .id("notif")
                    .button()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .on_click(move |_, _, cx| crate::open_main(Some(peer.clone()), false, cx))
                    .child(div().size_10().flex_none().flex().items_center().justify_center().rounded(px(16.)).bg(rgb(0x1c398e)).text_base().line_height(rems(1.5)).font_semibold().text_color(rgb(0xdbeafe)).child(letter))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .s13()
                            .child(div().truncate().font_semibold().child(StyledText::new(all.clone()).with_highlights([(head.len()..all.len(), rest)])))
                            .child(line(&n.text).text_color(zinc(400))),
                    ),
            )
            .when_some(n.code.clone(), |d, code| {
                d.child(light("copy-code").child(icon("copy").size_3p5()).child(format!("Copy {code}")).on_click(move |_, _, _| {
                    let _ = shell::call("clip_set", json!({"v": code}));
                }))
            })
    }

    fn xfer_row(&self, t: &Transfer, bare: bool) -> Div {
        let over = finished(&t.state);
        // Before it starts the other side must accept (unless it always accepts from here).
        let note = match t.state.as_str() {
            "done" => Some(if t.incoming { "Received" } else { "Sent" }.to_string()),
            s if over => Some(t.error.clone().unwrap_or_else(|| {
                let mut c = s.chars();
                c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
            })),
            "active" => None,
            _ if t.incoming => Some("Accept it in Bun Connect".into()),
            _ => Some(format!("Waiting for {} to accept", t.peer_name)),
        };
        let pct = if t.state == "done" { 1. } else if t.total > 0 { (t.done as f32 / t.total as f32).min(1.) } else { 0. };
        let bar = match t.state.as_str() {
            "done" => rgb(0x00c950),
            _ if over => rgb(0xfb2c36),
            _ => rgb(0x51a2ff),
        };
        let speed = (t.speed > 0.0 && t.state == "active").then(|| format!("{}/s · {} s left", ui::fmt_bytes(t.speed as u64), (t.total.saturating_sub(t.done) as f64 / t.speed).round()));
        let (peer, job) = (t.peer.clone(), t.job);
        v_flex()
            .gap_2()
            .when(!bare, |d| d.rounded_2xl().bg(zinc(900)).px_3().py_2p5())
            .child(
                h_flex()
                    .gap_2()
                    .child(icon("file").size_4())
                    .child(line(&t.label).flex_1().s13().font_semibold())
                    .child(div().flex_none().xs().text_color(zinc(400)).child(format!("{} {}", if t.incoming { "from" } else { "to" }, t.peer_name)))
                    .when(!over, |d| {
                        d.child(div().id("xfer-x").button().size_6().flex_none().flex().items_center().justify_center().rounded_full().bg(zinc(800)).hover(|s| s.bg(zinc(700))).child(icon("x").size_3()).on_click(move |_, _, _| {
                            let _ = shell::call("cancel", json!({"peer": peer, "job": job}));
                        }))
                    }),
            )
            .child(div().h_1().rounded_full().bg(zinc(800)).child(div().h_full().w(relative(pct)).bg(bar).rounded_l(px(2.)).when(pct >= 1., |d| d.rounded_full())))
            .child(
                h_flex()
                    .gap_2()
                    .s11()
                    .text_color(zinc(400))
                    .child(line(&note.unwrap_or_else(|| format!("{} of {}", ui::fmt_bytes(t.done), ui::fmt_bytes(t.total)))))
                    .child(div().flex_1())
                    .children(speed),
            )
    }

    fn files_pane(&self, dev: &Option<Peer>, cx: &mut Context<Self>) -> Div {
        let items: Vec<_> = self.store.read(cx).history.iter().filter(|h| h.incoming && h.state == "done" && h.path.is_some()).take(12).cloned().collect();
        let head = h_flex()
            .gap_2()
            .child(round("files-back", "chevron-left", 32.).on_click(cx.listener(|n, _: &ClickEvent, _, cx| {
                n.files = false;
                cx.notify();
            })))
            .child(div().flex_none().s13().font_semibold().child("Received"))
            .child(line("Drag a file into any app, or click to open it").xs().text_color(zinc(500)))
            .child(div().flex_1())
            .child(h_flex().id("files-folder").button().h_8().flex_none().px_3().rounded_full().bg(zinc(900)).xs().text_color(zinc(300)).hover(|s| s.bg(zinc(800)).text_color(white())).child("Folder").on_click(|_, _, _| {
                let _ = shell::call("open_downloads", json!({}));
            }))
            .when_some(dev.as_ref().map(|d| d.id.clone()), |d, id| {
                d.child(light("files-send").child(icon("upload").size_3p5()).child("Send").on_click(cx.listener(move |n, _: &ClickEvent, _, cx| n.pick_and_send(id.clone(), cx))))
            });
        if items.is_empty() {
            return v_flex().gap_2p5().child(head).child(div().py_6().text_center().xs().text_color(zinc(500)).child("Nothing received yet. Files sent to this PC show up here."));
        }
        let mut grid = div().id("recv").grid().grid_cols(2).gap_1p5().max_h_64().overflow_y_scroll().pr_1();
        for (i, h) in items.iter().enumerate() {
            let path = h.path.clone().unwrap_or_default();
            let thumb = if h.count == 1 { ui::thumb(&path) } else { None };
            let (p1, p2) = (path.clone(), path);
            grid = grid.child(
                h_flex()
                    .id(("recv", i))
                    .button()
                    .h(px(56.))
                    .min_w_0()
                    .gap_2p5()
                    .px_2()
                    .rounded(px(16.))
                    .bg(zinc(900))
                    .hover(|s| s.bg(zinc(800)))
                    .cursor_grab()
                    .active(|s| s.cursor_grabbing())
                    .on_mouse_down(MouseButton::Left, cx.listener(move |n, e: &MouseDownEvent, _, _| n.press = Some((e.position, p1.clone()))))
                    .on_mouse_up(MouseButton::Left, cx.listener(|n, _: &MouseUpEvent, _, _| n.press = None))
                    .on_mouse_move(cx.listener(|n, e: &MouseMoveEvent, _, cx| {
                        let Some((at, path)) = n.press.clone() else { return };
                        if e.pressed_button != Some(MouseButton::Left) {
                            n.press = None;
                            return;
                        }
                        if (e.position.x - at.x).abs() + (e.position.y - at.y).abs() > px(5.) {
                            n.press = None;
                            crate::main_view::drag_out(path, cx);
                        }
                    }))
                    .on_click(move |_, _, _| {
                        let _ = shell::call("open_file", json!({"path": p2}));
                    })
                    .child(match thumb {
                        Some(t) => img(t).size_10().flex_none().rounded(px(12.)).object_fit(ObjectFit::Cover).into_any_element(),
                        None => div()
                            .size_10()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(12.))
                            .bg(zinc(800))
                            .child(icon(if h.count > 1 { "folder-open" } else { "file" }).size_4().text_color(zinc(300)))
                            .into_any_element(),
                    })
                    .child(div().flex_1().min_w_0().child(line(&h.label).s13().font_medium()).child(line(&format!("{} · {}", h.peer_name, ui::clock(h.at))).s11().text_color(zinc(400)))),
            );
        }
        v_flex().gap_2p5().child(head).child(grid)
    }

    fn chat_pane(&self, dev: &Peer, window: &Window, cx: &mut Context<Self>) -> Div {
        let msgs: Vec<ChatMsg> = self.store.read(cx).chats.get(&dev.id).map(|l| l.iter().rev().take(40).rev().cloned().collect()).unwrap_or_default();
        let mut list = div()
            .id("notch-chat")
            .key_context("NotchChat")
            .track_focus(&self.chat_history_focus)
            .on_action(|_: &Copy, window, cx| {
                let text = TextSelection::selected_text(window, cx);
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            })
            .track_scroll(&self.chat_scroll)
            .flex()
            .flex_col()
            .gap_1p5()
            .max_h_56()
            .min_h_16()
            .overflow_y_scroll()
            .pr_1();
        if msgs.is_empty() {
            list = list.child(div().m_auto().xs().text_color(zinc(500)).child(format!("No messages yet. Say hi to {}.", dev.name)));
        }
        for (i, m) in msgs.iter().enumerate() {
            let id = match m.id {
                Some(id) => format!("{}-message-{id}", dev.id),
                None => format!("{}-unsaved-{}-{i}", dev.id, m.at),
            };
            let b = div().max_w(relative(0.8)).px_3().py_1p5().rounded_2xl().s13().map(|d| if m.me { d.rounded_br(px(10.)).bg(blue()).text_color(white()) } else { d.rounded_bl(px(10.)).bg(zinc(800)).text_color(zinc(100)) });
            let b = match (&m.files, m.text.is_empty()) {
                (Some(f), true) if !f.is_empty() => b.child(h_flex().gap_1p5().child(icon("file").size_3p5()).child(line(&f.join(", ")))),
                (_, false) => b.cursor_text().child(
                    SelectableText::new("text", m.text.clone())
                        .document_order(i as u64)
                        .selection_color(rgb(0x62a7ff).opacity(0.5).into()),
                ),
                _ => b,
            };
            let row = h_flex()
                .id(SharedString::from(id))
                .items_end()
                .gap_1()
                .when(m.me, |d| d.flex_row_reverse())
                .child(b)
                .when(!m.text.is_empty(), |d| {
                    let text = m.text.clone();
                    d.child(
                        h_flex()
                            .id("copy")
                            .button()
                            .flex_none()
                            .h_7()
                            .gap_1()
                            .px_2()
                            .rounded_full()
                            .cursor_pointer()
                            .xs()
                            .text_color(zinc(400))
                            .hover(|s| s.bg(zinc(900)).text_color(zinc(50)))
                            .active(|s| s.bg(zinc(800)))
                            .child(icon("copy").size_3p5())
                            .child("Copy")
                            .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))),
                    )
                });
            list = list.child(row);
        }
        let input = self.input.read(cx);
        let (empty, focused) = (input.value().trim().is_empty(), input.focus_handle(cx).is_focused(window));
        let (id, online) = (dev.id.clone(), dev.online);
        let (st, id2, this) = (self.store.clone(), id.clone(), cx.weak_entity());
        v_flex()
            .button()
            .relative()
            .gap_2p5()
            .child(div().absolute().child(TextSelectionLayer))
            .child(list)
            .when_some(self.err.as_ref(), |d, (e, _)| d.child(div().xs().text_color(red_text()).child(e.clone())))
            .child(
                h_flex()
                    .items_end()
                    .gap_2()
                    .child(round("chat-back", "chevron-left", 36.).on_click(cx.listener(|n, _: &ClickEvent, _, cx| {
                        n.chat = false;
                        cx.notify();
                    })))
                    .child(round("chat-attach", "paperclip", 36.).when(!online, |d| d.opacity(0.4)).on_click(cx.listener(move |n, _: &ClickEvent, _, cx| {
                        if !online {
                            return;
                        }
                        n.picking = true;
                        let id = id.clone();
                        cx.spawn(async move |this, cx| {
                            let paths = ui::pick(cx, false, true).await;
                            cx.update(|cx| crate::store(cx).update(cx, |s, cx| s.attach(&id, paths, cx)));
                            let _ = this.update(cx, |n, _| {
                                n.mine = true;
                                n.picking = false;
                            });
                        })
                        .detach();
                    })))
                    // Its own padding is 10 across: 6 more makes the page's 16.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(6.))
                            .rounded_2xl()
                            .bg(zinc(900))
                            .when(focused, |d| d.shadow(vec![BoxShadow::new(px(0.), px(0.), zinc(600)).spread_radius(px(1.))]))
                            .child(Textarea::new(&self.input).appearance(false).s13().text_color(zinc(50)).on_paste(move |item, _, cx| {
                                let took = online && st.update(cx, |s, cx| s.attach_pasted(&id2, item, cx));
                                if took {
                                    let _ = this.update(cx, |n, _| n.mine = true);
                                }
                                took
                            })),
                    )
                    .child(
                        div()
                            .id("chat-send")
                            .button()
                            .size_9()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(blue())
                            .text_color(white())
                            .when(empty, |d| d.opacity(0.4))
                            .child(icon("send").size_4())
                            .on_click(cx.listener(|n, _: &ClickEvent, window, cx| n.send_chat(window, cx))),
                    ),
            )
    }

    fn open_view(&self, dev: &Option<Peer>, window: &Window, cx: &mut Context<Self>) -> Div {
        let name = dev.as_ref().map_or("No device connected".to_string(), |d| d.name.clone());
        let sub = if dev.is_some() { "Connected" } else { "Open Bun Connect to pair or reconnect" };
        let pin = div()
            .id("pin")
            .button()
            .size_7()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .map(|d| if self.pinned { d.bg(zinc(50)).text_color(zinc(950)).hover(|s| s.bg(zinc(200))) } else { d.bg(zinc(900)).text_color(zinc(400)).hover(|s| s.bg(zinc(800)).text_color(white())) })
            .child(if self.pinned { Icon::empty().data(PIN_FILLED) } else { icon("pin") }.size_3p5())
            .on_click(cx.listener(|n, _: &ClickEvent, _, cx| n.toggle_pin(cx)));
        let header = h_flex()
            .h_7()
            .gap_2p5()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap_2p5()
                    .child(dev_icon(dev.as_ref()).size_4())
                    .child(line(&name).font_semibold())
                    .child(div().flex_none().xs().text_color(zinc(400)).child(sub))
                    .child(div().flex_1())
                    .when_some(self.level(dev, cx), |d, l| d.child(h_flex().gap_1().xs().text_color(zinc(400)).child(format!("{l}%")).child(icon("battery-medium").size_4()))),
            )
            .child(pin);
        let chat = self.chat.then_some(dev.as_ref()).flatten();
        let mut v = v_flex().gap_3().child(header);
        // The chat shows its own.
        if let (Some((e, _)), None) = (&self.err, chat) {
            v = v.child(div().xs().text_center().text_color(red_text()).child(e.clone()));
        }
        if let Some(d) = chat {
            return v.when_some(self.xfer.as_ref().filter(|t| !finished(&t.state)), |v, t| v.child(self.xfer_row(t, false))).child(self.chat_pane(d, window, cx));
        }
        if self.files {
            return v.child(self.files_pane(dev, cx));
        }
        if let Some(n) = &self.notif {
            v = v.child(self.notif_card(n, false, cx));
        }
        if let Some(t) = &self.xfer {
            v = v.child(self.xfer_row(t, false));
        }
        let tile = |id: &'static str, ic: &'static str, label: &'static str| {
            v_flex().id(id).button().h(px(56.)).items_center().justify_center().gap_1().rounded_2xl().bg(zinc(900)).s11().text_color(zinc(300)).hover(|s| s.bg(zinc(800)).text_color(white())).child(icon(ic).size(px(18.)).text_color(white())).child(label)
        };
        let id = dev.as_ref().map(|d| d.id.clone());
        let (send, open) = (id.clone(), id.clone());
        v.child(
            div()
                .grid()
                .grid_cols(4)
                .gap_2()
                .when_some(send, |d, id| d.child(tile("t-send", "upload", "Send files").on_click(cx.listener(move |n, _: &ClickEvent, _, cx| n.pick_and_send(id.clone(), cx)))))
                .child(tile("t-recv", "folder-open", "Received").on_click(cx.listener(|n, _: &ClickEvent, _, cx| {
                    n.files = true;
                    cx.notify();
                })))
                .when(id.is_some(), |d| d.child(tile("t-chat", "message-circle", "Chat").on_click(cx.listener(|n, _: &ClickEvent, window, cx| n.start_chat(window, cx)))))
                .child(tile("t-app", "app-window", "Open app").on_click(move |_, _, cx| crate::open_main(open.clone(), false, cx))),
        )
    }
}

impl Render for Notch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Pointed at: the window is the notch's size. (GPUI's own hover stays on after the pointer
        // leaves the window, since it hears of no move outside it.)
        if window.is_window_hovered() != self.hover {
            self.on_hover(!self.hover, cx);
        }
        let view = self.view(cx);
        let dev = self.dev(cx);
        // The chat keeps to its newest message.
        let n = dev.as_ref().and_then(|d| self.store.read(cx).chats.get(&d.id)).map_or(0, Vec::len);
        if self.chat && n != self.chat_len {
            self.chat_len = n;
            self.chat_scroll.scroll_to_bottom();
        }
        let w = match view {
            View::Line => 96.,
            View::Pill => 220.,
            View::Open => 560.,
            View::Err => 360.,
            View::ChatPop | View::NotifPop => 440.,
            View::Xfer => 400.,
            View::Drop => 480.,
        };
        let content: AnyElement = match view {
            // Same size as the window starts at; only a little wider than the bar, so passing
            // beside it doesn't open it. The bar has a faint ring outside it.
            View::Line => div()
                .flex_none()
                .w(px(w))
                .h(px(14.))
                .flex()
                .justify_center()
                .child(div().w(px(58.)).h(px(6.)).rounded_b(px(6.)).border_1().border_t_0().border_color(white().opacity(0.25)).child(div().size_full().rounded_b(px(5.)).bg(zinc(900).opacity(0.8))))
                .into_any_element(),
            View::Pill => h_flex()
                .flex_none()
                .w(px(w))
                .h(px(34.))
                .px_3p5()
                .gap_2()
                .rounded_b(px(18.))
                .bg(black())
                .xs()
                .child(dev_icon(dev.as_ref()).size_3p5())
                .child(div().size_1p5().rounded_full().bg(if dev.is_some() { rgb(0x00c950) } else { rgb(0x52525c) }))
                .child(div().flex_1())
                .when_some(self.level(&dev, cx), |d, l| d.child(div().text_color(zinc(400)).child(format!("{l}%"))).child(icon("battery-medium").size_4().text_color(zinc(400))))
                .into_any_element(),
            View::Open => {
                let body = self.open_view(&dev, window, cx);
                self.shell(view, w, body, cx)
            }
            View::Err => {
                let body = div().text_center().s13().text_color(red_text()).child(self.err.as_ref().map(|e| e.0.clone()).unwrap_or_default());
                self.shell(view, w, body, cx)
            }
            View::ChatPop => {
                let Some((Pop::Chat { peer, text }, _)) = self.pop.clone() else { unreachable!() };
                let name = self.store.read(cx).peer(&peer).map_or("Message".to_string(), |p| p.name.clone());
                let body = h_flex()
                    .gap_3()
                    .child(div().size_10().flex_none().flex().items_center().justify_center().rounded_full().bg(blue()).child(icon("message-circle").size(px(18.))))
                    .child(div().flex_1().min_w_0().s13().child(line(&name).font_semibold()).child(line(&text).text_color(zinc(400))))
                    .child(light("reply").px_3p5().child("Reply").on_click(cx.listener(|n, _: &ClickEvent, window, cx| n.start_chat(window, cx))));
                self.shell(view, w, body, cx)
            }
            View::NotifPop => {
                let Some((Pop::Notif(n), _)) = self.pop.clone() else { unreachable!() };
                let body = self.notif_card(&n, true, cx);
                self.shell(view, w, body, cx)
            }
            View::Xfer => {
                let body = div().children(self.xfer.as_ref().map(|t| self.xfer_row(t, true)));
                self.shell(view, w, body, cx)
            }
            View::Drop => {
                let online: Vec<Peer> = self.store.read(cx).peers.iter().filter(|p| p.online).take(4).cloned().collect();
                let targets = online.iter().map(|p| {
                    let id = p.id.clone();
                    v_flex()
                        .id(SharedString::from(format!("drop-{}", p.id)))
                        .h(px(76.))
                        .items_center()
                        .justify_center()
                        .gap_1p5()
                        .rounded_2xl()
                        .border(px(1.5))
                        .border_dashed()
                        .border_color(zinc(600))
                        .font_medium()
                        .text_color(zinc(200))
                        .drag_over::<ExternalPaths>(|s, _, _, _| s.border_color(white()).bg(zinc(900)))
                        .on_drop(cx.listener(move |n, paths: &ExternalPaths, _, cx| {
                            n.drop_files(Some(id.clone()), paths, cx);
                            cx.stop_propagation();
                        }))
                        .child(dev_icon(Some(p)).size_5().text_color(zinc(400)))
                        .child(p.name.clone())
                });
                let body = v_flex()
                    .gap_2p5()
                    .child(div().text_center().xs().text_color(zinc(400)).child(if online.is_empty() { "No device is connected" } else { "Drop to send" }))
                    .when(!online.is_empty(), |d| d.child(div().grid().grid_cols(if online.len() > 1 { 2 } else { 1 }).gap_2p5().children(targets)));
                self.shell(view, w, body, cx)
            }
        };
        let (hwnd, placed, pos) = (self.hwnd, self.placed.clone(), self.store.read(cx).notch.pos);
        // Centered: while the window still has the old size, the notch is in its place.
        div()
            .size_full()
            .flex()
            .items_start()
            .justify_center()
            .text_sm()
            .line_height(relative(1.25 / 0.875))
            .text_color(zinc(50))
            .on_children_prepainted(move |b, _, cx| {
                let Some(b) = b.first() else { return };
                if placed.get() == (b.size, pos) {
                    return;
                }
                placed.set((b.size, pos));
                let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
                cx.spawn(async move |_| crate::sys::place_top(hwnd, w, h, pos)).detach();
            })
            .id("notch")
            .on_mouse_down(MouseButton::Left, cx.listener(|n, _: &MouseDownEvent, _, cx| {
                if !BUTTON.swap(false, Relaxed) {
                    n.tap(cx);
                }
            }))
            .on_key_down(cx.listener(|n, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" && n.chat {
                    n.chat = false;
                    n.close(true, cx);
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|n, paths: &ExternalPaths, _, cx| n.drop_files(None, paths, cx)))
            .child(div().flex_none().when(!self.fits(w), |d| d.opacity(0.)).child(content))
    }
}
