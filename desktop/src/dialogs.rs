//! The dialogs opened from the main window, each with its own state. Closing one drops it, and
//! with it its timers. They copy the Tauri page's (apps/app/src/components): shadcn's controls,
//! Tailwind's sizes.

use crate::shell;
use crate::store::{Store, Toast, ToastAct};
use crate::ui::{self, icon, muted, Shad, Weight};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const APK_URL: &str = "https://github.com/riteshintro/BunConnect/releases/latest/download/Bun-Connect-Android.apk";

pub enum Dlg {
    Pair(Entity<PairDlg>),
    Settings(Entity<SettingsDlg>),
    Web(Entity<WebDlg>),
    Media(Entity<MediaDlg>),
    Photos(Entity<PhotosDlg>),
    Quick(Entity<QuickDlg>),
    MicOut,
    Confirm(Confirm),
}

/// "Are you sure?": a line, and buttons (label, red, what it does). Cancel comes with it.
pub struct Confirm {
    pub title: String,
    pub text: String,
    pub buttons: Vec<(String, bool, Rc<dyn Fn(&mut App)>)>,
}

fn closer<T: EventEmitter<DismissEvent>>(cx: &Context<T>) -> ui::Close {
    let me = cx.entity().downgrade();
    Rc::new(move |_, cx| {
        let _ = me.update(cx, |_, cx| cx.emit(DismissEvent));
    })
}

fn toast(t: Toast, cx: &mut App) {
    crate::store(cx).update(cx, |s, cx| s.toast(t, cx));
}

fn peer_name(id: &str, cx: &App) -> String {
    crate::store(cx).read(cx).peer(id).map_or_else(String::new, |p| p.name.clone())
}

/// Tailwind's text sizes come with a line height; GPUI's set only the size.
trait Tw: Styled + Sized {
    fn t_xs(self) -> Self {
        self.text_xs().line_height(rems(1.))
    }
    fn t_sm(self) -> Self {
        self.text_sm().line_height(rems(1.25))
    }
    fn t_base(self) -> Self {
        self.text_base().line_height(rems(1.5))
    }
}
impl<T: Styled> Tw for T {}

/// Text with **bold** parts (the Tauri page's `<b>`).
fn rich(text: &str) -> StyledText {
    let (mut plain, mut bold) = (String::new(), vec![]);
    for (i, part) in text.split("**").enumerate() {
        if i % 2 == 1 {
            bold.push((plain.len()..plain.len() + part.len(), HighlightStyle::from(FontWeight::BOLD)));
        }
        plain.push_str(part);
    }
    StyledText::new(plain).with_highlights(bold)
}

/// A code in big monospace digits, spread apart: Tailwind's `tracking` (GPUI has no letter
/// spacing, so each character gets its own box).
fn spaced(code: &str, size: f32, line: f32, tracking: f32) -> Div {
    h_flex()
        .font_family("Consolas")
        .text_size(px(size))
        .line_height(px(line))
        .font_semibold()
        .children(code.chars().map(|c| div().mr(px(size * tracking)).child(c.to_string())))
}

/// lucide's Loader2, turning, in gray.
fn spinner(cx: &App) -> Spinner {
    Spinner::new().icon(icon("loader-circle")).color(muted(cx))
}

/// An icon and a label 6 px apart, as in shadcn's small buttons.
fn icon_label(ic: impl IntoElement, label: &'static str) -> Div {
    h_flex().gap_1p5().child(ic).child(label)
}

#[derive(Clone, Copy)]
enum Look {
    /// Carries the color behind the button.
    Primary(Hsla),
    Outline,
    Ghost,
}

/// A button disabled shadcn's way, its own colors at half strength (gpui-kit grays it out).
fn dim(b: Button, look: Look, off: bool, cx: &App) -> Button {
    let t = cx.theme();
    b.disabled(off).when(off, |b| match look {
        // CSS fades the button as one layer; GPUI fades each layer alone, which would wash the
        // label into its own background. So mix the faded colors with what is behind instead.
        Look::Primary(back) => {
            let bg = back.blend(t.primary.opacity(0.5));
            b.bg(bg).border_color(bg).text_color(back.blend(t.primary_foreground.opacity(0.5)))
        }
        Look::Outline => b.bg(t.input_background()).text_color(t.foreground).border_color(t.input).opacity(0.5),
        Look::Ghost => b.bg(transparent_black()).text_color(t.foreground).border_color(transparent_black()).opacity(0.5),
    })
}

/// The Tauri page's `<input type="range" class="accent-primary">`: track and thumb in the
/// primary color.
fn range(s: &Entity<SliderState>, cx: &App) -> Slider {
    Slider::new(s).bg(cx.theme().primary).text_color(cx.theme().primary)
}

/// One of a row of choices (the Tauri page's tabs and radio buttons): the picked one stands out.
/// Callers give it its size and corners.
fn tab(id: impl Into<ElementId>, ic: Option<&str>, label: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    h_flex()
        .id(id)
        .justify_center()
        .gap_2()
        .t_sm()
        .font_medium()
        .whitespace_nowrap()
        .text_color(if on { cx.theme().foreground } else { muted(cx) })
        .when(on, |d| d.bg(cx.theme().background).shadow_sm())
        .when_some(ic, |d, ic| d.child(icon(ic).size_4()))
        .child(label)
}

/// The gray strip a row of choices sits in, in equal columns.
fn tabs(cols: u16, cx: &App) -> Div {
    div().grid().grid_cols(cols).gap_1().p_1().bg(cx.theme().muted)
}

/// A `<details>` line: a triangle, turned when open, and what it hides.
fn summary(id: &'static str, text: &'static str, open: bool) -> Stateful<Div> {
    // Chrome's marker: a 7 px triangle in the text color, 5 px before the text.
    let tri = canvas(|_, _, _| {}, move |b, _, window, _| {
        let pts = if open { [(0., 0.07), (1., 0.07), (0.5, 0.93)] } else { [(0., 0.), (0.87, 0.5), (0., 1.)] };
        let at = |(x, y): (f32, f32)| b.origin + point(b.size.width * x, b.size.height * y);
        let mut p = PathBuilder::fill();
        p.move_to(at(pts[0]));
        p.line_to(at(pts[1]));
        p.line_to(at(pts[2]));
        p.close();
        if let Ok(p) = p.build() {
            window.paint_path(p, window.text_style().color);
        }
    });
    h_flex().id(id).gap(px(5.)).cursor_pointer().child(tri.size(px(7.)).flex_none()).child(text)
}

/// Where the phone's mic plays: the default speakers or a picked output. Drawn like the Tauri
/// page's native select, as wide as its longest choice. `bar`: the streams bar's, a slimmer one
/// across the bar.
pub fn mic_out_select(id: &str, bar: bool, s: &Store, store: Entity<Store>) -> impl IntoElement {
    let (list, sel) = s.outputs.clone().unwrap_or_default();
    let mut items = vec![(String::new(), "Default speakers".to_string())];
    items.extend(list);
    MicOut { id: SharedString::from(format!("micout-{id}")), bar, items, sel, store }
}

#[derive(IntoElement)]
struct MicOut {
    id: SharedString,
    bar: bool,
    items: Vec<(String, String)>,
    sel: String,
    store: Entity<Store>,
}

impl RenderOnce for MicOut {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let MicOut { id, bar, items, sel, store } = self;
        let shown = items.iter().position(|o| o.0 == sel).unwrap_or(0);
        // Every choice in one grid cell, all but the picked one hidden: the width of the longest.
        let names = div().grid().children(items.iter().enumerate().map(|(i, o)| div().col_start(1).row_start(1).when(i != shown, |d| d.invisible()).child(o.1.clone())));
        Button::new(id)
            .outline()
            .map(|b| if bar { b.w_full().h(px(30.)) } else { b.h_10() })
            .px_2()
            .min_w_0()
            .flex_shrink(1.)
            .text_sm()
            .font_weight(FontWeight::NORMAL)
            .bg(cx.theme().background)
            .border_color(cx.theme().border)
            .child(names)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (oid, name) in items.iter().cloned() {
                    let (st, checked) = (store.clone(), oid == sel);
                    menu = menu.item(PopupMenuItem::new(name).checked(checked).on_click(move |_, _, cx| {
                        let id = if oid.is_empty() { Value::Null } else { json!(oid) };
                        st.update(cx, |s, cx| s.run("set_mic_out", json!({"id": id}), cx, |s, _, cx| s.load_outputs(cx)));
                    }));
                }
                menu
            })
    }
}

// ---------------------------------------------------------------------------------- pairing

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Near,
    Show,
    Enter,
    Net,
}

pub struct PairDlg {
    mode: Mode,
    near: Option<Vec<Value>>,
    /// Pairing with a nearby device: its name and the code both show.
    asking: Option<(String, String)>,
    /// This PC's one-time code and its link (for the QR).
    code: Option<(String, String)>,
    input: Entity<InputState>,
    busy: bool,
    err: Option<String>,
    known: Vec<String>,
    apk_open: bool,
    qr_open: bool,
    /// No shared Wi-Fi: the phone network joined, and those nearby.
    net: Option<(Option<String>, Vec<String>)>,
    net_busy: Option<String>,
    _tasks: Vec<Task<()>>,
    _subs: Vec<Subscription>,
}
impl EventEmitter<DismissEvent> for PairDlg {}

fn digits(v: &str) -> String {
    v.chars().filter(char::is_ascii_digit).take(6).collect()
}

async fn net_status() -> Result<(Option<String>, Vec<String>), String> {
    let joined: Option<String> = shell::get("pc_direct", json!({})).await?;
    let near: Vec<String> = shell::get("pc_direct", json!({"op": "list"})).await?;
    Ok((joined, near))
}

/// "DIRECT-bc-Pixel 7 1a2b" → "Pixel 7"
fn net_name(ssid: &str) -> String {
    let s: String = ssid.chars().skip(10).collect();
    let s = match s.rsplit_once(' ') {
        Some((a, b)) if b.len() == 4 && b.chars().all(|c| c.is_ascii_hexdigit()) => a.to_string(),
        _ => s,
    };
    if s.is_empty() { "Phone".into() } else { s }
}

impl PairDlg {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = crate::store(cx);
        let known: Vec<String> = store.read(cx).peers.iter().map(|p| p.id.clone()).collect();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("000 000"));
        let subs = vec![
            cx.subscribe_in(&input, window, |this, input, e: &InputEvent, window, cx| {
                let v = digits(&input.read(cx).value());
                match e {
                    InputEvent::Change => {
                        let shown = if v.len() > 3 { format!("{} {}", &v[..3], &v[3..]) } else { v.clone() };
                        if shown != input.read(cx).value().as_ref() {
                            input.update(cx, |s, cx| s.set_value(shown, window, cx));
                        }
                        if v.len() == 6 && !this.busy {
                            this.pair(v, cx);
                        }
                    }
                    InputEvent::PressEnter { .. } if v.len() == 6 && !this.busy => this.pair(v, cx),
                    _ => {}
                }
            }),
            // The other device used our code: done.
            cx.observe(&store, |this, store, cx| {
                let fresh = store.read(cx).peers.iter().find(|p| !this.known.contains(&p.id)).map(|p| (p.id.clone(), p.name.clone()));
                if let Some((id, name)) = fresh {
                    this.known.push(id);
                    store.update(cx, |s, cx| s.toast(Toast::ok(format!("Paired with {name}")), cx));
                    cx.emit(DismissEvent);
                }
            }),
        ];
        // A fresh code now, renewed before it expires (3 minutes).
        let code = cx.spawn(async move |this, cx| loop {
            let r = shell::get::<Value>("pair_code", json!({})).await;
            let ok = this.update(cx, |d, cx| {
                match r {
                    Ok(v) => d.code = Some((v["code"].as_str().unwrap_or_default().into(), v["uri"].as_str().unwrap_or_default().into())),
                    Err(e) => d.err = Some(e),
                }
                cx.notify();
            });
            if ok.is_err() {
                break;
            }
            cx.background_executor().timer(Duration::from_secs(150)).await;
        });
        // Look for devices (or phone networks) every few seconds while that tab is open.
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let Ok(()) = this.update(cx, |d, cx| d.look(cx)) else { break };
        });
        let mut d = Self {
            mode: Mode::Near,
            near: None,
            asking: None,
            code: None,
            input,
            busy: false,
            err: None,
            apk_open: known.is_empty(),
            known,
            qr_open: false,
            net: None,
            net_busy: None,
            _tasks: vec![code, poll],
            _subs: subs,
        };
        d.look(cx);
        d
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Near if self.asking.is_none() => {
                let f = shell::get::<Vec<Value>>("nearby", json!({}));
                cx.spawn(async move |this, cx| {
                    let r = f.await;
                    let _ = this.update(cx, |d, cx| {
                        match r {
                            Ok(l) => d.near = Some(l),
                            Err(e) => d.err = Some(e),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Mode::Net if self.net_busy.is_none() => {
                cx.spawn(async move |this, cx| {
                    let r = net_status().await;
                    let _ = this.update(cx, |d, cx| {
                        match r {
                            Ok(n) => d.net = Some(n),
                            Err(e) => d.err = Some(e),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            _ => {}
        }
    }

    fn paired(&mut self, p: &Value, cx: &mut Context<Self>) {
        self.known.push(p["id"].as_str().unwrap_or_default().to_string());
        toast(Toast::ok(format!("Paired with {}", p["name"].as_str().unwrap_or_default())), cx);
        cx.emit(DismissEvent);
    }

    fn pair(&mut self, code: String, cx: &mut Context<Self>) {
        self.busy = true;
        self.err = None;
        cx.notify();
        let f = shell::get::<Value>("pair_with_code", json!({"code": code}));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |d, cx| {
                d.busy = false;
                match r {
                    Ok(p) => d.paired(&p, cx),
                    Err(e) => {
                        d.err = Some(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn pair_near(&mut self, n: Value, cx: &mut Context<Self>) {
        self.err = None;
        let id = n["id"].as_str().unwrap_or_default().to_string();
        let name = n["name"].as_str().unwrap_or_default().to_string();
        cx.spawn(async move |this, cx| {
            match shell::get::<String>("confirm_code", json!({"id": id})).await {
                Ok(code) => {
                    let _ = this.update(cx, |d, cx| {
                        d.asking = Some((name, code));
                        cx.notify();
                    });
                }
                Err(e) => {
                    let _ = this.update(cx, |d, cx| {
                        d.err = Some(e);
                        cx.notify();
                    });
                    return;
                }
            }
            let r = shell::get::<Value>("pair_nearby", json!({"device": n})).await;
            let _ = this.update(cx, |d, cx| {
                d.asking = None;
                match r {
                    Ok(p) => d.paired(&p, cx),
                    Err(e) => {
                        d.err = Some(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn net_run(&mut self, label: String, op: &'static str, ssid: Option<String>, cx: &mut Context<Self>) {
        self.net_busy = Some(label);
        self.err = None;
        cx.notify();
        let f = shell::call("pc_direct", json!({"op": op, "ssid": ssid}));
        cx.spawn(async move |this, cx| {
            let r = match f.await {
                Ok(_) => net_status().await,
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |d, cx| {
                d.net_busy = None;
                match r {
                    Ok(n) => {
                        d.net = Some(n);
                        if op == "join" {
                            d.mode = Mode::Near; // connected: pair under Nearby as usual
                            d.look(cx);
                        }
                    }
                    Err(e) => d.err = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A device or phone network found: a bordered row.
    fn found(cx: &App) -> Div {
        h_flex().gap_3().p_3().rounded_xl().border_1().border_color(cx.theme().border)
    }

    fn near_body(&self, cx: &Context<Self>) -> Div {
        if let Some((name, code)) = &self.asking {
            return v_flex()
                .items_center()
                .gap_3()
                .py_2()
                .child(div().t_sm().text_center().text_color(muted(cx)).child(format!("Check that {name} shows this code, then tap Allow there.")))
                .child(spaced(code, 36., 40., 0.1))
                .child(spinner(cx).large());
        }
        let mut v = v_flex().gap_2();
        match &self.near {
            None => v = v.child(h_flex().justify_center().gap_2().py_6().t_sm().text_color(muted(cx)).child(spinner(cx)).child("Looking for devices…")),
            Some(l) if l.is_empty() => {
                v = v.child(div().py_4().t_sm().text_center().text_color(muted(cx)).child(rich(
                    "No devices found yet. Open Bun Connect on the other device. If it never shows up, the Wi-Fi may block this: use **My code** instead.",
                )))
            }
            Some(l) => {
                for (i, n) in l.iter().enumerate() {
                    let paired = n["paired"].as_bool().unwrap_or(false);
                    let n2 = n.clone();
                    v = v.child(
                        Self::found(cx)
                            .child(ui::device_icon(n["platform"].as_str().unwrap_or_default()).size_5().flex_none().text_color(muted(cx)))
                            .child(div().flex_1().min_w_0().truncate().t_base().font_medium().child(n["name"].as_str().unwrap_or_default().to_string()))
                            .child(
                                dim(Button::new(("near", i)).primary().shad_sm().px_3().label(if paired { "Paired" } else { "Pair" }), Look::Primary(cx.theme().background), paired, cx)
                                    .on_click(cx.listener(move |d, _: &ClickEvent, _, cx| d.pair_near(n2.clone(), cx))),
                            ),
                    );
                }
            }
        }
        v.child(
            h_flex().justify_center().child(
                div()
                    .id("no-wifi")
                    .h_8()
                    .px_3()
                    .flex()
                    .items_center()
                    .t_sm()
                    .font_medium()
                    .text_color(muted(cx))
                    .hover(|s| s.underline())
                    .child("No shared Wi-Fi?")
                    .on_click(cx.listener(|d, _: &ClickEvent, _, cx| {
                        d.mode = Mode::Net;
                        d.err = None;
                        d.look(cx);
                        cx.notify();
                    })),
            ),
        )
        .child(
            v_flex()
                .items_center()
                .t_xs()
                .text_color(muted(cx))
                .child(summary("apk", "Phone doesn't have Bun Connect yet?", self.apk_open).on_click(cx.listener(|d, _: &ClickEvent, _, cx| {
                    d.apk_open = !d.apk_open;
                    cx.notify();
                })))
                .when(self.apk_open, |d| {
                    d.child(ui::qr(APK_URL, 144.).rounded_xl().mt_2())
                        .child(div().mt_1().text_center().child("Scan with the phone camera to download the Android app (needs internet once)."))
                }),
        )
    }

    /// "No shared Wi-Fi?": phone networks to join (NoWifi in the Tauri page).
    fn net_body(&self, cx: &Context<Self>) -> Div {
        let red = ui::red_text(cx);
        let Some((joined, near)) = &self.net else {
            return match &self.err {
                Some(e) => v_flex().gap_3().t_sm().child(div().text_color(red).child(e.clone())).child(
                    Button::new("net-retry").outline().shad_md().px_4().label("Try again").on_click(cx.listener(|d, _: &ClickEvent, _, cx| {
                        d.err = None;
                        d.look(cx);
                        cx.notify();
                    })),
                ),
                None => v_flex().items_center().py_6().child(spinner(cx).large()),
            };
        };
        let busy = self.net_busy.is_some();
        let mut v = v_flex().gap_3().t_sm();
        if let Some(j) = joined {
            let name = net_name(j);
            let text = format!("Connected to {name}. No internet on this PC until you leave.");
            let (b, m) = ("Connected to ".len(), "Connected to ".len() + name.len() + 2);
            let leaving = self.net_busy.as_deref() == Some("leave");
            v = v.child(
                Self::found(cx)
                    .child(div().flex_1().min_w_0().child(StyledText::new(text.clone()).with_highlights([(b..b + name.len(), HighlightStyle::from(FontWeight::BOLD)), (m..text.len(), muted(cx).into())])))
                    .child(
                        dim(Button::new("leave").outline().shad_sm().when(!leaving, |b| b.px_3()).loading(leaving).loading_icon(icon("loader-circle")).label("Leave"), Look::Outline, busy, cx)
                            .on_click(cx.listener(|d, _: &ClickEvent, _, cx| d.net_run("leave".into(), "leave", None, cx))),
                    ),
            );
        }
        let near: Vec<&String> = near.iter().filter(|s| Some(*s) != joined.as_ref()).collect();
        if near.is_empty() {
            v = v.child(
                h_flex()
                    .justify_center()
                    .gap_2()
                    .py_4()
                    .text_color(muted(cx))
                    .child(spinner(cx))
                    // The Tauri line is a flex row, so each run of text is its own box, 8 px apart;
                    // only the runs of several words shrink and wrap.
                    .child(div().min_w_0().text_center().child("Looking… On the other phone open"))
                    .child(div().flex_none().font_weight(FontWeight::BOLD).child("Pair"))
                    .child(div().flex_none().child("→"))
                    .child(div().min_w_0().text_center().font_weight(FontWeight::BOLD).child("No shared Wi-Fi?"))
                    .child(div().flex_none().child("too.")),
            );
        }
        for (i, ssid) in near.into_iter().enumerate() {
            let s2 = ssid.clone();
            let joining = self.net_busy.as_deref() == Some(ssid.as_str());
            v = v.child(
                Self::found(cx)
                    .child(icon("smartphone").size_5().flex_none().text_color(muted(cx)))
                    .child(div().flex_1().min_w_0().truncate().font_medium().child(net_name(ssid)))
                    .child(
                        dim(
                            Button::new(("join", i)).primary().shad_sm().map(|b| if joining { b.w_auto().icon(Spinner::new().icon(icon("loader-circle"))) } else { b.px_3().label("Connect") }),
                            Look::Primary(cx.theme().background),
                            busy,
                            cx,
                        )
                        .on_click(cx.listener(move |d, _: &ClickEvent, _, cx| d.net_run(s2.clone(), "join", Some(s2.clone()), cx))),
                    ),
            );
        }
        v.child(div().text_center().t_xs().text_color(muted(cx)).child(rich(
            "For devices with no Wi-Fi in common. Connecting moves this PC off its Wi-Fi, and the internet, until you leave. Once connected, pair under **Nearby**.",
        )))
        .when_some(self.err.clone(), |d, e| d.child(div().text_color(red).child(e)))
    }
}

impl Render for PairDlg {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mode = self.mode;
        let radius = cx.theme().radius;
        let tab_row = tabs(3, cx).rounded_xl().children([("t-near", "Nearby", Mode::Near), ("t-show", "My code", Mode::Show), ("t-enter", "Enter code", Mode::Enter)].map(|(id, label, m)| {
            tab(id, None, label, mode == m, cx).px_1p5().py_1p5().rounded(radius).on_click(cx.listener(move |d, _: &ClickEvent, _, cx| {
                d.mode = m;
                d.err = None;
                d.look(cx);
                cx.notify();
            }))
        }));
        let body = match mode {
            Mode::Near => self.near_body(cx),
            Mode::Net => self.net_body(cx),
            Mode::Show => v_flex()
                .items_center()
                .gap_3()
                .child(div().t_sm().text_center().text_color(muted(cx)).child(rich("On the other device open **Pair** → **Enter code** and type:")))
                .child(match &self.code {
                    Some((code, _)) => spaced(code, 48., 48., 0.15),
                    None => div().h_12().w(px(224.)).rounded_xl().bg(cx.theme().muted),
                })
                .child(div().t_xs().text_color(muted(cx)).child("Works once, for 3 minutes."))
                .child(
                    v_flex()
                        .w_full()
                        .items_center()
                        .t_xs()
                        .text_color(muted(cx))
                        .child(summary("qr-toggle", "Or scan a QR code", self.qr_open).on_click(cx.listener(|d, _: &ClickEvent, _, cx| {
                            d.qr_open = !d.qr_open;
                            cx.notify();
                        })))
                        .when_some(self.code.as_ref().filter(|_| self.qr_open), |d, (_, uri)| d.child(ui::qr(uri, 176.).rounded_xl().mt_2())),
                )
                .child(Button::new("new-code").ghost().shad_sm().px_3().label("New code").on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                    cx.spawn(async move |this, cx| {
                        let r = shell::get::<Value>("pair_code", json!({})).await;
                        let _ = this.update(cx, |d, cx| {
                            match r {
                                Ok(v) => d.code = Some((v["code"].as_str().unwrap_or_default().into(), v["uri"].as_str().unwrap_or_default().into())),
                                Err(e) => d.err = Some(e),
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }))),
            Mode::Enter => {
                let ready = digits(&self.input.read(cx).value()).len() == 6;
                let busy = self.busy;
                v_flex()
                    .gap_3()
                    .child(div().t_sm().text_center().text_color(muted(cx)).child(rich("Type the 6-digit code shown on the other device under **Pair** → **My code**.")))
                    .child(Input::new(&self.input).min_h(px(56.)).px_3().text_center().font_family("Consolas"))
                    .child(
                        dim(
                            Button::new("pair-go").primary().shad_lg().px_6().w_full().map(|b| if busy { b.icon(Spinner::new().icon(icon("loader-circle"))) } else { b.label("Pair") }),
                            Look::Primary(cx.theme().background),
                            busy || !ready,
                            cx,
                        )
                        .on_click(cx.listener(|d, _: &ClickEvent, _, cx| {
                            let v = digits(&d.input.read(cx).value());
                            d.pair(v, cx);
                        })),
                    )
            }
        };
        // "No shared Wi-Fi?" shows its own error, as the Tauri page's NoWifi does.
        let err = self.err.clone().filter(|_| mode != Mode::Net);
        let body = v_flex().gap_4().child(tab_row).child(body).when_some(err, |d, e| d.child(div().t_sm().text_color(ui::red_text(cx)).child(e)));
        ui::modal("pair", "Pair a device", Some("Both devices must be on the same Wi-Fi or hotspot.".into()), 448., closer(cx), body, cx)
    }
}

// ---------------------------------------------------------------------------------- settings

pub struct SettingsDlg {
    name: Entity<InputState>,
    checking: bool,
    keep: bool,
    autostart: Option<bool>,
    explorer: Option<bool>,
    slider: Entity<SliderState>,
    _subs: Vec<Subscription>,
}
impl EventEmitter<DismissEvent> for SettingsDlg {}

/// A titled card of settings with lines between them (Group in the Tauri page).
fn group(title: &'static str, rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let line = cx.theme().border;
    v_flex().gap_2().child(ui::label(title, cx)).child(
        v_flex()
            .rounded_2xl()
            .border_1()
            .border_color(line)
            .bg(ui::card_bg(cx))
            .children(rows.into_iter().enumerate().map(|(i, r)| div().when(i > 0, |d| d.border_t_1().border_color(line)).child(r))),
    )
}

/// A setting: maybe an icon, what it is and a line about it; its controls go after, and wrap
/// under it when the column is narrow (Row in the Tauri page).
fn row(ic: Option<&str>, title: &'static str, sub: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .flex_wrap()
        .gap_3()
        .min_h(px(56.))
        .px_4()
        .py_2p5()
        .when_some(ic, |d, ic| d.child(icon(ic).size_5().flex_none().text_color(muted(cx))))
        .child(v_flex().flex_1().min_w(px(144.)).child(div().t_sm().font_medium().child(title)).child(div().t_xs().text_color(muted(cx)).child(sub)))
}

/// A switch row as the groups show them.
fn in_group(r: Div) -> AnyElement {
    r.min_h(px(56.)).px_4().py_2p5().into_any_element()
}

impl SettingsDlg {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = crate::store(cx);
        let (name, pos) = {
            let s = store.read(cx);
            (s.info.as_ref().map(|i| i.name.clone()).unwrap_or_default(), s.notch.pos)
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let slider = cx.new(|_| SliderState::new().min(0.).max(100.).step(5.).default_value(pos * 100.));
        let subs = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.observe(&input, |_, _, cx| cx.notify()),
            // Enter saves, as the Tauri page's form does.
            cx.subscribe(&input, |d, _, e: &InputEvent, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    d.save_name(cx);
                }
            }),
            // Moves the notch while dragging; saved on release.
            cx.subscribe(&slider, |_, _, e: &SliderEvent, cx| {
                let v = match e {
                    SliderEvent::Change(v) | SliderEvent::Release(v) => v.start() / 100.,
                };
                let mut c = crate::store(cx).read(cx).notch;
                c.pos = v;
                crate::notch::set_cfg(c, cx);
            }),
        ];
        let packaged = crate::sys::packaged();
        // A test copy leaves Windows alone, as sys::integrate does: no rows for these.
        if !cx.global::<crate::Shell>().test {
            cx.spawn(async move |this, cx| {
                let r = shell::runtime().spawn_blocking(move || (crate::sys::autostart(None).ok(), crate::sys::explorer_menu_on())).await;
                if let Ok((a, e)) = r {
                    let _ = this.update(cx, |d, cx| {
                        d.autostart = a;
                        d.explorer = (!packaged).then_some(e);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        Self { name: input, checking: false, keep: crate::sys::keep_running(crate::data_dir(cx)), autostart: None, explorer: None, slider, _subs: subs }
    }

    /// Saves the typed name, if it's a new one.
    fn save_name(&mut self, cx: &mut Context<Self>) {
        let typed = self.name.read(cx).value().trim().to_string();
        let store = crate::store(cx);
        let cur = store.read(cx).info.as_ref().map(|i| i.name.clone()).unwrap_or_default();
        if typed.is_empty() || typed == cur {
            return;
        }
        let name: String = typed.chars().take(40).collect();
        store.update(cx, |s, cx| {
            s.run("set_name", json!({"name": name}), cx, |s, _, cx| {
                s.refresh_info(cx);
                s.toast(Toast::ok("Name saved. Paired devices see it the next time they connect."), cx);
            })
        });
    }

    fn left(&self, s: &Store, cx: &Context<Self>) -> Div {
        let theme = s.prefs.theme.clone();
        let info = s.info.clone().unwrap_or_default();
        let typed = self.name.read(cx).value().trim().to_string();
        let packaged = crate::sys::packaged();
        let appearance = div().p_2().child(tabs(3, cx).rounded_2xl().children([("system", "System", "monitor"), ("light", "Light", "sun"), ("dark", "Dark", "moon")].map(|(k, l, ic)| {
            tab(k, Some(ic), l, theme == k, cx).h_10().rounded_xl().on_click(move |_, window, cx| {
                crate::store(cx).update(cx, |s, cx| {
                    s.prefs.theme = k.into();
                    s.save_prefs();
                    cx.notify();
                });
                ui::apply_theme(Some(window), cx);
            })
        })));
        let name_ok = !typed.is_empty() && typed != info.name;
        let device = v_flex()
            .gap_2()
            .px_4()
            .py_3()
            .child(div().t_sm().font_medium().child("Name"))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.name).h_9().px_3()))
                    .child(dim(Button::new("save-name").primary().shad_md().px_4().label("Save"), Look::Primary(ui::card_bg(cx)), !name_ok, cx).on_click(cx.listener(|d, _: &ClickEvent, _, cx| d.save_name(cx)))),
            )
            .child(div().t_xs().text_color(muted(cx)).child("Shown on your other devices when they pair or connect."));
        let files = row(Some("folder-open"), "Saved to", v_flex().child(info.download_dir.clone()).child("Each device gets its own folder inside."), cx).child(
            h_flex()
                .gap_2()
                .child(Button::new("dir-change").outline().shad_sm().px_3().label("Change").on_click(|_, _, cx| {
                    cx.spawn(async move |cx| {
                        let Some(dir) = ui::pick(cx, true, false).await.into_iter().next() else { return };
                        cx.update(|cx| crate::store(cx).update(cx, |s, cx| s.run("set_download_dir", json!({"dir": dir}), cx, |s, _, cx| s.refresh_info(cx))));
                    })
                    .detach();
                }))
                .child(Button::new("dir-open").outline().shad_sm().px_3().label("Open").on_click(|_, _, _| {
                    let _ = shell::call("open_downloads", json!({}));
                })),
        );
        let id_grouped = info.id.chars().take(16).collect::<Vec<_>>().chunks(4).map(String::from_iter).collect::<Vec<_>>().join(" ");
        let version = format!("Version {}{}", env!("CARGO_PKG_VERSION"), if packaged { " · Microsoft Store" } else { "" });
        let auto = s.prefs.auto_update;
        let checking = self.checking;
        let mut about = vec![row(None, "Bun Connect", version, cx)
            .when(!packaged, |d| {
                let turning = if checking { Spinner::new().icon(icon("refresh-cw")).into_any_element() } else { icon("refresh-cw").size_4().into_any_element() };
                d.child(dim(Button::new("check-update").outline().shad_sm().child(icon_label(turning, "Check for updates")), Look::Outline, checking, cx).on_click(cx.listener(|d, _: &ClickEvent, _, cx| {
                    d.checking = true;
                    cx.notify();
                    let me = cx.entity().downgrade();
                    crate::jobs::check_now(cx, move |r, cx| {
                        let _ = me.update(cx, |d, cx| {
                            d.checking = false;
                            cx.notify();
                        });
                        match r {
                            Ok(Some(v)) => toast(Toast::info(format!("Bun Connect {v} is ready")).text("Restarts in a few seconds.").act(ToastAct::Restart), cx),
                            Ok(None) => toast(Toast::info(format!("Bun Connect {} is the latest version", env!("CARGO_PKG_VERSION"))), cx),
                            Err(e) => toast(Toast::err(format!("Couldn't check for updates: {e}")), cx),
                        }
                    });
                })))
            })
            .into_any_element()];
        if !packaged {
            about.push(in_group(ui::switch_row(
                "auto-update",
                "Update automatically",
                Some(if auto { "Checks GitHub for new versions and installs them while the PC isn't in use." } else { "Off: never checks. Use Check for updates." }.into()),
                auto,
                |on, _, cx| {
                    crate::store(cx).update(cx, |s, cx| {
                        s.prefs.auto_update = *on;
                        s.save_prefs();
                        cx.notify();
                    })
                },
                cx,
            )));
        }
        about.push(
            row(None, "Website and guide", "How to install, pair and use each feature", cx)
                .child(
                    h_flex()
                        .gap_2()
                        .child(Button::new("guide").outline().shad_sm().px_3().label("Guide").on_click(|_, _, _| {
                            let _ = shell::call("open_site", json!({"section": "install"}));
                        }))
                        .child(Button::new("site").outline().shad_sm().px_3().label("Website").on_click(|_, _, _| {
                            let _ = shell::call("open_site", json!({}));
                        })),
                )
                .into_any_element(),
        );
        about.push(row(None, "Device ID", div().font_family("Consolas").child(id_grouped), cx).into_any_element());
        about.push(
            div()
                .px_4()
                .py_2p5()
                .t_xs()
                .text_color(muted(cx))
                .child(format!(
                    "Works on your Wi-Fi only. No account, no cloud, nothing leaves your network.{}",
                    if packaged { " Updates come from the Microsoft Store." } else { " The only internet use is the update check." }
                ))
                .into_any_element(),
        );
        v_flex()
            .min_w_0()
            .gap_5()
            .child(group("Appearance", [appearance.into_any_element()], cx))
            .child(group("This device", [device.into_any_element()], cx))
            .child(group("Received files", [files.into_any_element()], cx))
            .child(group("About", about, cx))
    }

    fn right(&self, s: &Store, cx: &Context<Self>) -> Div {
        let cfg = s.notch;
        let store = crate::store(cx);
        let set = move |f: fn(&mut crate::notch::Cfg, bool)| {
            move |on: &bool, _: &mut Window, cx: &mut App| {
                let mut c = crate::store(cx).read(cx).notch;
                f(&mut c, *on);
                crate::notch::set_cfg(c, cx);
            }
        };
        let me = cx.entity().downgrade();
        let mut pc = vec![in_group(ui::switch_row(
            "keep-running",
            "Keep running when closed",
            Some(if self.keep { "Stays in the tray so your devices can reach this PC." } else { "Off: closing the window quits Bun Connect." }.into()),
            self.keep,
            {
                let me = me.clone();
                move |on, _, cx| {
                    let on = *on;
                    crate::sys::set_keep_running(crate::data_dir(cx), on);
                    let _ = me.update(cx, |d, cx| {
                        d.keep = on;
                        cx.notify();
                    });
                }
            },
            cx,
        ))];
        if let Some(on) = self.autostart {
            let me = me.clone();
            pc.push(in_group(ui::switch_row(
                "autostart",
                "Start with Windows",
                Some("Opens quietly in the tray when you sign in.".into()),
                on,
                move |on, _, cx| {
                    let on = *on;
                    let me = me.clone();
                    cx.spawn(async move |cx| {
                        let r = shell::runtime().spawn_blocking(move || crate::sys::autostart(Some(on))).await.map_err(|e| e.to_string()).and_then(|r| r);
                        let dir = cx.update(|cx| crate::data_dir(cx).to_path_buf());
                        let _ = std::fs::write(dir.join("autostart-chosen"), "");
                        cx.update(|cx| match r {
                            Ok(v) => {
                                let _ = me.update(cx, |d, cx| {
                                    d.autostart = Some(v);
                                    cx.notify();
                                });
                            }
                            Err(e) => toast(Toast::err(e), cx),
                        });
                    })
                    .detach();
                },
                cx,
            )));
        }
        if let Some(on) = self.explorer {
            pc.push(in_group(ui::switch_row(
                "explorer",
                "Send from File Explorer",
                Some("“Send with Bun Connect” when you right-click files (Windows 11: under Show more options).".into()),
                on,
                move |on, _, cx| {
                    let on = *on;
                    let me = me.clone();
                    cx.spawn(async move |cx| {
                        let r = shell::runtime().spawn_blocking(move || shell::explorer_menu_set(on)).await.map_err(|e| e.to_string()).and_then(|r| r);
                        let dir = cx.update(|cx| crate::data_dir(cx).to_path_buf());
                        let _ = std::fs::write(dir.join("explorer-menu-chosen"), "");
                        cx.update(|cx| match r {
                            Ok(()) => {
                                let _ = me.update(cx, |d, cx| {
                                    d.explorer = Some(on);
                                    cx.notify();
                                });
                            }
                            Err(e) => toast(Toast::err(e), cx),
                        });
                    })
                    .detach();
                },
                cx,
            )));
        }
        let mut notch = vec![in_group(ui::switch_row(
            "notch-on",
            "Show the notch",
            Some("A small tab at the top of the screen with your phone's news and shortcuts. Drop files on it to send them.".into()),
            cfg.on,
            set(|c, on| c.on = on),
            cx,
        ))];
        if cfg.on {
            notch.push(
                row(None, "Visibility", if cfg.always { "The small pill stays on screen." } else { "Only a thin line shows until you point at it." }, cx)
                    .child(tabs(2, cx).rounded_2xl().children([(false, "On hover"), (true, "Always")].map(|(a, l)| {
                        tab(if a { "vis-always" } else { "vis-hover" }, None, l, cfg.always == a, cx).h_8().px_3().rounded_xl().on_click(move |_, _, cx| {
                            let mut c = crate::store(cx).read(cx).notch;
                            c.always = a;
                            crate::notch::set_cfg(c, cx);
                        })
                    })))
                    .into_any_element(),
            );
            notch.push(
                row(None, "Position", "Slide it clear of other apps' notches.", cx)
                    .child(h_flex().gap_2().t_xs().text_color(muted(cx)).child("Left")
                            .child(
                                // The 50% tick Chrome draws for the page's datalist, under the thumb.
                                div()
                                    .relative()
                                    .w(px(176.))
                                    .child(div().absolute().left(relative(0.5)).top(px(20.)).w(px(1.)).h(px(3.)).bg(if cx.theme().is_dark() { rgb(0x858585) } else { rgb(0x767676) }))
                                    .child(range(&self.slider, cx)),
                            )
                            .child("Right"))
                    .into_any_element(),
            );
            notch.push(in_group(ui::switch_row(
                "notch-pop",
                "Pop out for news",
                Some("Notifications and transfers show for a few seconds, even when hidden.".into()),
                cfg.pop,
                set(|c, on| c.pop = on),
                cx,
            )));
        }
        let quiet = if s.modes.is_empty() {
            "None. Quiet or hide an app from one of its notifications.".into_any_element()
        } else {
            let back = cx.theme().background;
            h_flex()
                .mt_1p5()
                .flex_wrap()
                .gap_1p5()
                .children(s.modes.iter().map(|(pkg, mode)| {
                    let (st, pkg2) = (store.clone(), pkg.clone());
                    h_flex()
                        .gap_1()
                        .py_0p5()
                        .pr_1()
                        .pl_2p5()
                        .rounded_full()
                        .bg(cx.theme().muted)
                        .text_color(cx.theme().foreground)
                        .child(format!("{}: {}", pkg.rsplit('.').next().unwrap_or(pkg), if mode == "silent" { "no pop-ups" } else { "hidden" }))
                        .child(
                            div()
                                .id(SharedString::from(format!("mode-{pkg}")))
                                .p_0p5()
                                .rounded_full()
                                .hover(move |s| s.bg(back))
                                .child(icon("x").size_3p5())
                                .on_click(move |_, _, cx| st.update(cx, |s, cx| s.set_notif_mode(&pkg2, "show", cx))),
                        )
                }))
                .into_any_element()
        };
        let phone = [
            row(None, "Phone mic plays on", "For calls, install VB-Cable and pick \"CABLE Input\".", cx).child(mic_out_select("settings", false, s, store.clone())).into_any_element(),
            row(None, "Quiet or hidden apps", quiet, cx).into_any_element(),
        ];
        v_flex().min_w_0().gap_5().child(group("On this PC", pc, cx)).child(group("Top notch", notch, cx)).child(group("Phone on this PC", phone, cx))
    }
}

impl Render for SettingsDlg {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = crate::store(cx);
        let s = store.read(cx);
        // Two columns, 20 px under the title (the modal puts 16).
        let body = div().mt_1().grid().grid_cols(2).items_start().gap_6().child(self.left(s, cx)).child(self.right(s, cx));
        // At most 85% of the window's height, as the Tauri page's.
        ui::modal("settings", "Settings", None, 896., closer(cx), body, cx).py(window.viewport_size().height * 0.075)
    }
}

// ---------------------------------------------------------------------------------- browser share

pub struct WebDlg {
    urls: Option<Vec<String>>,
    files: Vec<String>,
    err: Option<String>,
}
impl EventEmitter<DismissEvent> for WebDlg {}

impl WebDlg {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut d = Self { urls: None, files: vec![], err: None };
        d.start(cx);
        d
    }

    /// Start, or share other files on the same link.
    fn start(&mut self, cx: &mut Context<Self>) {
        let f = shell::call("web_start", json!({"paths": self.files}));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |d, cx| {
                match r {
                    Ok(v) => {
                        d.urls = Some(serde_json::from_value(v["urls"].clone()).unwrap_or_default());
                        d.err = None;
                    }
                    Err(e) => d.err = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Drop for WebDlg {
    fn drop(&mut self) {
        let _ = shell::call("web_stop", json!({}));
    }
}

impl Render for WebDlg {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let n = self.files.len();
        let body = v_flex()
            .gap_4()
            .child(match (&self.err, &self.urls) {
                (Some(e), _) => div().t_sm().text_color(ui::red_text(cx)).child(e.clone()),
                (None, Some(urls)) => v_flex()
                    .items_center()
                    .gap_3()
                    .children(urls.first().map(|u| ui::qr(u, 224.).rounded_xl()))
                    .children(urls.iter().map(|u| div().max_w_full().px_2().py_1().rounded_sm().bg(cx.theme().muted).t_xs().font_family("Consolas").child(u.clone())))
                    .child(div().text_center().t_xs().text_color(muted(cx)).child("Files they send are saved to your Bun Connect folder. The link stops working when you close this.")),
                (None, None) => div().t_sm().text_color(muted(cx)).child("Starting…"),
            })
            .child(
                Button::new("web-files")
                    .outline()
                    .shad_md()
                    .px_4()
                    .w_full()
                    .label(if n > 0 { format!("Sharing {} · change", ui::plural(n, "file")) } else { "Share files with them too".into() })
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                        cx.spawn(async move |this, cx| {
                            let p = ui::pick(cx, false, true).await;
                            if p.is_empty() {
                                return;
                            }
                            let n = p.len();
                            cx.update(|cx| toast(Toast::info(format!("Sharing {}. The page shows them after a refresh.", ui::plural(n, "file"))), cx));
                            let _ = this.update(cx, |d, cx| {
                                d.files = p;
                                d.start(cx);
                            });
                        })
                        .detach();
                    })),
            );
        ui::modal("web", "Share with a browser", Some("For phones without Bun Connect. On the same Wi-Fi, scan this with the camera and open the link.".into()), 512., closer(cx), body, cx)
    }
}

// ---------------------------------------------------------------------------------- media

pub struct MediaDlg {
    peer: String,
    /// None: loading; Some(None): nothing playing.
    m: Option<Option<Value>>,
    err: Option<String>,
    _poll: Task<()>,
}
impl EventEmitter<DismissEvent> for MediaDlg {}

impl MediaDlg {
    pub fn new(peer: String, cx: &mut Context<Self>) -> Self {
        let p = peer.clone();
        let poll = cx.spawn(async move |this, cx| loop {
            let r = shell::call("ext_request", json!({"peer": p, "v": {"op": "media_get"}})).await;
            if this.update(cx, |d, cx| d.got(r, cx)).is_err() {
                break;
            }
            cx.background_executor().timer(Duration::from_secs(2)).await;
        });
        Self { peer, m: None, err: None, _poll: poll }
    }

    fn got(&mut self, r: Result<Value, String>, cx: &mut Context<Self>) {
        match r {
            Ok(v) => {
                self.m = Some((!v.is_null()).then_some(v));
                self.err = None;
            }
            Err(e) => self.err = Some(e),
        }
        cx.notify();
    }
}

impl Render for MediaDlg {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity().downgrade();
        let act = |id: &'static str, ic: &'static str, action: &'static str| {
            let (peer, me) = (self.peer.clone(), me.clone());
            Button::new(id).icon(icon(ic)).on_click(move |_, _, cx| {
                let f = shell::call("ext_request", json!({"peer": peer, "v": {"op": "media", "action": action}}));
                let (peer, me) = (peer.clone(), me.clone());
                cx.spawn(async move |cx| {
                    if let Err(e) = f.await {
                        cx.update(|cx| toast(Toast::err(e), cx));
                        return;
                    }
                    // What changed shows soon, not at the next poll.
                    cx.background_executor().timer(Duration::from_millis(400)).await;
                    let r = shell::call("ext_request", json!({"peer": peer, "v": {"op": "media_get"}})).await;
                    let _ = me.update(cx, |d, cx| d.got(r, cx));
                })
                .detach();
            })
        };
        let playing = self.m.as_ref().and_then(|m| m.as_ref()).is_some_and(|m| m["playing"].as_bool().unwrap_or(false));
        let line = |text: String| div().t_sm().text_color(muted(cx)).child(text);
        let now = match (&self.m, &self.err) {
            (Some(Some(m)), _) => {
                let title = m["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Unknown title").to_string();
                let sub = [m["artist"].as_str().unwrap_or_default(), m["app"].as_str().unwrap_or_default()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                v_flex().child(div().truncate().t_base().font_medium().child(title)).child(line(sub).truncate())
            }
            (_, Some(e)) => v_flex().child(line(e.clone())),
            (Some(None), _) => v_flex().child(line("Nothing playing".into())),
            (None, _) => v_flex().child(line("Loading…".into())),
        };
        let body = v_flex()
            .items_center()
            .gap_4()
            .text_center()
            .child(div().size_16().flex().items_center().justify_center().rounded_2xl().bg(cx.theme().muted).child(icon("music").size_8().text_color(muted(cx))))
            .child(now.min_h_12().w_full())
            .child(
                h_flex()
                    .gap_3()
                    .child(act("prev", "skip-back", "prev").outline().size_10())
                    .child(act("toggle", if playing { "pause" } else { "play" }, "toggle").primary().size(px(56.)).rounded_full())
                    .child(act("next", "skip-forward", "next").outline().size_10()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(act("vol-down", "volume-1", "vol_down").ghost().h_9().w_10())
                    .child(act("mute", "volume-x", "mute").ghost().h_9().w_10())
                    .child(act("vol-up", "volume-2", "vol_up").ghost().h_9().w_10()),
            );
        ui::modal("media", format!("Playing on {}", peer_name(&self.peer, cx)), None, 512., closer(cx), body, cx)
    }
}

// ---------------------------------------------------------------------------------- photos

const PAGE: usize = 60;

#[derive(serde::Deserialize, Clone)]
struct Item {
    uri: String,
    #[serde(default)]
    video: bool,
}

pub struct PhotosDlg {
    peer: String,
    albums: Vec<(String, u64)>,
    album: String,
    items: Vec<Item>,
    more: bool,
    busy: bool,
    err: Option<String>,
    picked: Vec<String>,
    thumbs: HashMap<String, Arc<RenderImage>>,
    /// Pictures from an album no longer shown: the window lets go of them.
    old: Vec<Arc<RenderImage>>,
    generation: u64,
    scroll: ScrollHandle,
}
impl EventEmitter<DismissEvent> for PhotosDlg {}

impl PhotosDlg {
    pub fn new(peer: String, cx: &mut Context<Self>) -> Self {
        let mut d = Self { peer, albums: vec![], album: String::new(), items: vec![], more: false, busy: false, err: None, picked: vec![], thumbs: HashMap::new(), old: vec![], generation: 0, scroll: ScrollHandle::new() };
        d.load(0, cx);
        d
    }

    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.generation += 1;
        let mut v: Vec<_> = self.thumbs.drain().map(|(_, i)| i).collect();
        v.append(&mut self.old);
        v
    }

    fn set_album(&mut self, album: String, cx: &mut Context<Self>) {
        self.album = album;
        let imgs = self.take_images();
        self.old = imgs;
        self.items.clear();
        self.picked.clear();
        self.load(0, cx);
    }

    fn load(&mut self, offset: usize, cx: &mut Context<Self>) {
        let g = self.generation;
        self.busy = true;
        cx.notify();
        let f = shell::call("ext_request", json!({"peer": self.peer, "v": {"op": "photos", "album": self.album, "offset": offset, "limit": PAGE}}));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |d, cx| {
                if d.generation != g {
                    return;
                }
                d.busy = false;
                match r {
                    Ok(v) => {
                        if let Some(a) = v["albums"].as_array() {
                            d.albums = a.iter().map(|a| (a["name"].as_str().unwrap_or_default().to_string(), a["count"].as_u64().unwrap_or(0))).collect();
                        }
                        let items: Vec<Item> = serde_json::from_value(v["items"].clone()).unwrap_or_default();
                        d.more = items.len() == PAGE;
                        d.err = None;
                        d.thumbs_for(items.iter().map(|i| i.uri.clone()).collect(), cx);
                        if offset == 0 {
                            d.items = items;
                        } else {
                            d.items.extend(items);
                        }
                    }
                    Err(e) => d.err = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Thumbnails, four at a time so the phone stays responsive.
    fn thumbs_for(&mut self, uris: Vec<String>, cx: &mut Context<Self>) {
        let (g, peer) = (self.generation, self.peer.clone());
        let queue = Rc::new(RefCell::new(VecDeque::from(uris)));
        for _ in 0..4 {
            let (queue, peer) = (queue.clone(), peer.clone());
            cx.spawn(async move |this, cx| loop {
                let Some(uri) = queue.borrow_mut().pop_front() else { break };
                let Ok(true) = this.update(cx, |d, _| d.generation == g) else { break };
                let Ok(b64) = shell::get::<String>("ext_request", json!({"peer": peer, "v": {"op": "thumb", "uri": uri}})).await else { continue };
                let img = cx.background_spawn(async move { ui::decode_image(&b64, false) }).await;
                let Some(img) = img else { continue };
                let _ = this.update(cx, |d, cx| {
                    if d.generation == g {
                        d.thumbs.insert(uri, img);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }
}

impl Render for PhotosDlg {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for i in self.old.drain(..) {
            let _ = window.drop_image(i);
        }
        let name = peer_name(&self.peer, cx);
        let albums = self.albums.clone();
        let album_label = if self.album.is_empty() {
            "All photos and videos".to_string()
        } else {
            self.albums.iter().find(|a| a.0 == self.album).map_or(self.album.clone(), |(a, n)| format!("{a} ({n})"))
        };
        let (me, cur) = (cx.entity().downgrade(), self.album.clone());
        // Drawn like the Tauri page's native select.
        let select = Button::new("album")
            .outline()
            .w_full()
            .h_9()
            .px_2()
            .text_sm()
            .font_weight(FontWeight::NORMAL)
            .bg(transparent_black())
            .border_color(cx.theme().border)
            .label(album_label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                let mut all = vec![(String::new(), "All photos and videos".to_string())];
                all.extend(albums.iter().map(|(a, n)| (a.clone(), format!("{a} ({n})"))));
                for (a, label) in all {
                    let (me, checked) = (me.clone(), a == cur);
                    menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(move |_, _, cx| {
                        let a = a.clone();
                        let _ = me.update(cx, |d, cx| d.set_album(a, cx));
                    }));
                }
                menu
            });
        let (primary, on_primary, radius) = (cx.theme().primary, cx.theme().primary_foreground, cx.theme().radius);
        let grid = div().grid().grid_cols(6).gap_1p5().children(self.items.iter().enumerate().map(|(i, it)| {
            let picked = self.picked.contains(&it.uri);
            let uri = it.uri.clone();
            div()
                .id(("photo", i))
                .relative()
                .aspect_square()
                .on_click(cx.listener(move |d, _: &ClickEvent, _, cx| {
                    if let Some(at) = d.picked.iter().position(|u| *u == uri) {
                        d.picked.remove(at);
                    } else {
                        d.picked.push(uri.clone());
                    }
                    cx.notify();
                }))
                .child(div().size_full().rounded(radius).overflow_hidden().bg(cx.theme().muted).children(self.thumbs.get(&it.uri).map(|t| img(t.clone()).size_full().object_fit(ObjectFit::Cover))))
                .when(it.video, |d| d.child(div().absolute().bottom_1().left_1().child(icon("video").size_4().text_color(white()))))
                .when(picked, |d| {
                    // CSS's `outline-2 outline-offset-2`: a ring 2 px out.
                    d.child(div().absolute().top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.)).rounded(radius + px(4.)).border_2().border_color(primary))
                        .child(div().absolute().top_1().right_1().size_5().p_0p5().rounded_full().bg(primary).child(icon("check").size_4().text_color(on_primary)))
                })
        }));
        let n = self.picked.len();
        let one = (n == 1).then(|| self.items.iter().find(|it| it.uri == self.picked[0] && !it.video).map(|it| it.uri.clone())).flatten();
        let mut list = v_flex().id("photo-list").min_h(px(160.)).overflow_y_scroll().track_scroll(&self.scroll);
        if let Some(e) = &self.err {
            list = list.child(
                v_flex()
                    .items_center()
                    .gap_2()
                    .py_10()
                    .text_center()
                    .t_sm()
                    .text_color(muted(cx))
                    .child(e.clone())
                    .child(Button::new("retry").outline().shad_sm().px_3().label("Try again").on_click(cx.listener(|d, _: &ClickEvent, _, cx| d.load(0, cx)))),
            );
        } else {
            list = list.child(grid);
            if !self.busy && self.items.is_empty() {
                list = list.child(div().py_10().text_center().t_sm().text_color(muted(cx)).child("No photos here."));
            }
            if self.more {
                let at = self.items.len();
                list = list.child(
                    dim(Button::new("more").ghost().shad_md().px_4().w_full().mt_2().label(if self.busy { "Loading…" } else { "Load more" }), Look::Ghost, self.busy, cx)
                        .on_click(cx.listener(move |d, _: &ClickEvent, _, cx| d.load(at, cx))),
                );
            }
        }
        let (peer1, peer2, name2) = (self.peer.clone(), self.peer.clone(), name.clone());
        let picked = self.picked.clone();
        let footer = h_flex()
            .justify_end()
            .gap_2()
            .when(n > 0, |d| {
                d.child(Button::new("clear").ghost().shad_md().px_4().label("Clear").on_click(cx.listener(|d, _: &ClickEvent, _, cx| {
                    d.picked.clear();
                    cx.notify();
                })))
            })
            .when_some(one, |d, uri| {
                d.child(Button::new("copy").outline().shad_md().px_4().label("Copy").on_click(move |_, _, cx| {
                    let f = shell::call("ext_request", json!({"peer": peer1, "v": {"op": "photo_png", "uri": uri}}));
                    cx.spawn(async move |cx| {
                        let r = match f.await {
                            Ok(v) => shell::call("clip_set", json!({"v": v})).await,
                            Err(e) => Err(e),
                        };
                        cx.update(|cx| match r {
                            Ok(_) => toast(Toast::ok("Photo copied. Paste it anywhere on this PC."), cx),
                            Err(e) => toast(Toast::err(e), cx),
                        });
                    })
                    .detach();
                }))
            })
            .child(
                dim(Button::new("save").primary().shad_md().px_4().label(if n > 0 { format!("Save {n} to this PC") } else { "Save to this PC".into() }), Look::Primary(cx.theme().background), n == 0, cx).on_click(cx.listener(
                    move |_, _: &ClickEvent, _, cx| {
                        let (uris, n) = (picked.clone(), picked.len());
                        let f = shell::call("fetch_photos", json!({"peer": peer2, "uris": uris}));
                        let name = name2.clone();
                        cx.spawn(async move |this, cx| {
                            let r = f.await;
                            cx.update(|cx| match r {
                                Ok(_) => toast(Toast::info(format!("Saving {} from {name}…", ui::plural(n, "item"))), cx),
                                Err(e) => toast(Toast::err(e), cx),
                            });
                            let _ = this.update(cx, |d, cx| {
                                d.picked.clear();
                                cx.notify();
                            });
                        })
                        .detach();
                    },
                )),
            );
        // The list gives way when the window is short: it scrolls, the rest stays.
        let body = v_flex().gap_4().min_h_0().child(select).child(list.vertical_scrollbar(&self.scroll)).child(footer);
        ui::modal(
            "photos",
            format!("Photos on {name}"),
            Some("Pick photos and videos to save to this PC. Only some showing? On the phone, let Bun Connect see all photos (Settings, App permissions).".into()),
            768.,
            closer(cx),
            body,
            cx,
        )
        // At most 90% of the window's height, as the Tauri page's.
        .py(window.viewport_size().height * 0.05)
    }
}

// ---------------------------------------------------------------------------------- quick actions

const SOUNDS: [(&str, &str); 3] = [("media", "Media"), ("ring", "Ringtone"), ("alarm", "Alarm")];

pub struct QuickDlg {
    peer: String,
    q: Option<Value>,
    err: Option<String>,
    sliders: HashMap<&'static str, Entity<SliderState>>,
    /// The phone's volumes as last put on the sliders.
    shown: HashMap<&'static str, f32>,
    _subs: Vec<Subscription>,
}
impl EventEmitter<DismissEvent> for QuickDlg {}

impl QuickDlg {
    pub fn new(peer: String, cx: &mut Context<Self>) -> Self {
        let mut d = Self { peer, q: None, err: None, sliders: HashMap::new(), shown: HashMap::new(), _subs: vec![] };
        d.load(cx);
        d
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let f = shell::call("ext_request", json!({"peer": self.peer, "v": {"op": "quick_get"}}));
        cx.spawn(async move |this, cx| {
            let r = f.await;
            let _ = this.update(cx, |d, cx| {
                match r {
                    Ok(v) => {
                        for (key, _) in SOUNDS {
                            if d.sliders.contains_key(key) {
                                continue;
                            }
                            let cur = v["vol"][key][0].as_f64().unwrap_or(0.) as f32;
                            let max = v["vol"][key][1].as_f64().unwrap_or(1.).max(1.) as f32;
                            let s = cx.new(|_| SliderState::new().min(0.).max(max).step(1.).default_value(cur));
                            d._subs.push(cx.subscribe(&s, move |d, _, e: &SliderEvent, cx| {
                                if let SliderEvent::Release(v) = e {
                                    d.run(json!({"op": "volume", "stream": key, "level": v.start().round() as i64}), cx);
                                }
                                cx.notify();
                            }));
                            d.sliders.insert(key, s);
                            d.shown.insert(key, cur);
                        }
                        d.q = Some(v);
                        d.err = None;
                    }
                    Err(e) => d.err = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run(&mut self, v: Value, cx: &mut Context<Self>) {
        let f = shell::call("ext_request", json!({"peer": self.peer, "v": v}));
        cx.spawn(async move |this, cx| {
            if let Err(e) = f.await {
                cx.update(|cx| toast(Toast::err(e), cx));
            }
            let _ = this.update(cx, |d, cx| d.load(cx));
        })
        .detach();
    }
}

impl Render for QuickDlg {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().gap_4();
        if let Some(e) = &self.err {
            body = body.child(div().t_sm().text_color(ui::red_text(cx)).child(e.clone()));
        }
        if let Some(q) = &self.q {
            // The phone's volumes after a change (vibrate mutes the ringtone, say).
            for (key, _) in SOUNDS {
                let (Some(s), Some(cur)) = (self.sliders.get(key), q["vol"][key][0].as_f64()) else { continue };
                let cur = cur as f32;
                if self.shown.get(key) != Some(&cur) {
                    self.shown.insert(key, cur);
                    s.update(cx, |s, cx| s.set_value(cur, window, cx));
                }
            }
            let mut v = v_flex().gap_4();
            if q["has_torch"].as_bool().unwrap_or(false) {
                let on = q["torch"].as_bool().unwrap_or(false);
                v = v.child(
                    h_flex()
                        .gap_3()
                        .child(icon("flashlight").size_5().flex_none().text_color(muted(cx)))
                        .child(ui::switch_row("torch", "Flashlight", None, on, cx.listener(|d, on: &bool, _, cx| d.run(json!({"op": "torch", "on": *on}), cx)), cx).flex_1()),
                );
            }
            let ringer = q["ringer"].as_str().unwrap_or_default().to_string();
            v = v.child(
                h_flex().gap_3().child(div().flex_1().t_sm().font_medium().child("When calls and messages come in")).child(h_flex().gap_1().p_1().rounded_xl().bg(cx.theme().muted).children(
                    [("normal", "Ring", "bell"), ("vibrate", "Vibrate", "vibrate")].map(|(mode, label, ic)| {
                        Button::new(mode)
                            .map(|b| if ringer == mode { b.primary() } else { b.ghost() })
                            .shad_sm()
                            .child(icon_label(icon(ic).size_4(), label))
                            .on_click(cx.listener(move |d, _: &ClickEvent, _, cx| d.run(json!({"op": "ringer", "mode": mode}), cx)))
                    }),
                )),
            );
            if ringer == "silent" {
                v = v.child(div().t_xs().text_color(muted(cx)).child("The phone is on silent (Do not disturb)."));
            }
            for (key, label) in SOUNDS {
                let Some(s) = self.sliders.get(key) else { continue };
                let max = q["vol"][key][1].as_i64().unwrap_or(1);
                let cur = s.read(cx).value().start().round() as i64;
                v = v.child(
                    h_flex()
                        .gap_3()
                        .child(div().w_20().t_sm().font_medium().child(label))
                        .child(div().flex_1().child(range(s, cx)))
                        .child(div().w_10().text_right().t_xs().text_color(muted(cx)).child(format!("{cur}/{max}"))),
                );
            }
            body = body.child(v);
        }
        ui::modal("quick", format!("Quick actions: {}", peer_name(&self.peer, cx)), Some("Changes happen on the phone right away.".into()), 512., closer(cx), body, cx)
    }
}
