//! Pieces the windows share: icons, text formats, the device status line, dialogs, QR codes and
//! pictures.

use crate::store::{is_phone, Peer, PhoneStatus};
use gpui_kit::base;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Icon, Theme, ThemeMode, ThemeSet};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

/// Font weights by name, like the Tauri page's classes.
pub trait Weight: Styled + Sized {
    fn font_semibold(self) -> Self {
        self.font_weight(FontWeight::SEMIBOLD)
    }
    fn font_medium(self) -> Self {
        self.font_weight(FontWeight::MEDIUM)
    }
}
impl<T: Styled> Weight for T {}

pub fn icon(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

pub fn device_icon(platform: &str) -> Icon {
    icon(if is_phone(platform) { "smartphone" } else { "monitor" })
}

/// The theme picked in Settings: "system", "light" or "dark". The colors are the Tauri page's
/// (shadcn's zinc, apps/app/src/index.css), in theme.json.
pub fn apply_theme(window: Option<&mut Window>, cx: &mut App) {
    let set: ThemeSet = serde_json::from_str(include_str!("theme.json")).expect("theme.json");
    let (mut light, mut dark) = (None, None);
    for t in set.themes {
        if t.mode.is_dark() {
            dark = Some(Rc::new(t));
        } else {
            light = Some(Rc::new(t));
        }
    }
    Theme::update(cx, |t| {
        t.light_theme = light.expect("light theme");
        t.dark_theme = dark.expect("dark theme");
    });
    let pref = crate::store(cx).read(cx).prefs.theme.clone();
    match pref.as_str() {
        "light" => Theme::change(ThemeMode::Light, window, cx),
        "dark" => Theme::change(ThemeMode::Dark, window, cx),
        _ => Theme::sync_system_appearance(window, cx),
    }
}

pub fn fmt_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut i) = (n as f64, 0);
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i > 0 && v < 10.0 {
        format!("{v:.1} {}", UNITS[i])
    } else {
        format!("{} {}", v.round(), UNITS[i])
    }
}

pub fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn zoned(at: i64) -> jiff::ZonedDateTime {
    jiff::Timestamp::from_millisecond(at).unwrap_or(jiff::Timestamp::UNIX_EPOCH).to_zoned_datetime(jiff::tz::TimeZone::system())
}

/// "5:40 PM"
pub fn clock(at: i64) -> String {
    zoned(at).strftime("%-I:%M %p").to_string()
}

/// "Today", "Yesterday" or a short date, for grouping.
pub fn day_label(at: i64) -> String {
    let d = zoned(at).date();
    let today = jiff::ZonedDateTime::now().date();
    if d == today {
        return "Today".into();
    }
    if today.yesterday().is_ok_and(|y| y == d) {
        return "Yesterday".into();
    }
    if d.year() == today.year() {
        d.strftime("%-d %b").to_string()
    } else {
        d.strftime("%-d %b %Y").to_string()
    }
}

pub fn kind(platform: &str) -> String {
    match platform {
        "windows" => "Windows PC",
        "macos" => "Mac",
        "linux" => "Linux PC",
        "android" => "Android phone",
        "ios" => "iPhone",
        p => p,
    }
    .to_string()
}

pub fn muted(cx: &App) -> Hsla {
    cx.theme().muted_foreground
}

/// The Tauri page's `bg-card` (shadcn's card and popover are the same color).
pub fn card_bg(cx: &App) -> Hsla {
    cx.theme().popover
}

/// Tailwind's red-600 and red-400, for "Remove device" and other red text.
pub fn red_text(cx: &App) -> Hsla {
    if cx.theme().is_dark() {
        rgb(0xff6467).into()
    } else {
        rgb(0xe7000b).into()
    }
}

/// A phone or a monitor in a gray rounded square (DeviceIcon in the Tauri page).
pub fn device_icon_box(platform: &str, online: bool, side: f32, cx: &App) -> Div {
    div()
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_xl()
        .bg(cx.theme().muted)
        .text_color(if online { cx.theme().foreground } else { muted(cx) })
        .child(device_icon(platform).size(px(if side >= 56. { 24. } else { 20. })))
}

/// Green dot and "Connected", or why it isn't; with what it is and its battery.
pub fn status(p: &Peer, battery: Option<f64>, with_kind: bool, cx: &App) -> Div {
    let mut s = if p.online {
        "Connected".to_string()
    } else if p.unpaired {
        "Not paired there anymore. Pair again.".to_string()
    } else {
        "Offline, reconnecting…".to_string()
    };
    if with_kind && p.online {
        s += &format!(" · {}", kind(&p.platform));
    }
    if let Some(b) = battery.filter(|b| p.online && *b >= 0.0) {
        s += &format!(" · {}%", b.round());
    }
    let dot = if p.online { rgb(0x00c950).into() } else { muted(cx).opacity(0.4) };
    h_flex()
        .gap_1p5()
        .min_w_0()
        .text_xs()
        .line_height(rems(1.))
        .text_color(muted(cx))
        .child(div().size_2().flex_none().rounded_full().bg(dot))
        .child(div().min_w_0().truncate().child(s))
}

/// A phone's battery, storage and Wi-Fi.
pub fn phone_status_line(st: &PhoneStatus, cx: &App) -> Div {
    let b = st.battery.round() as i64;
    let bat = if st.charging {
        "battery-charging"
    } else if b <= 15 {
        "battery-low"
    } else if b >= 80 {
        "battery-full"
    } else {
        "battery-medium"
    };
    let low = b <= 15 && !st.charging;
    let note = if st.charging && b >= 100 {
        ", full"
    } else if st.charging {
        ", charging"
    } else {
        ""
    };
    const WIFI: [&str; 5] = ["very weak", "weak", "fair", "good", "strong"];
    const WIFI_ICON: [&str; 5] = ["wifi-zero", "wifi-low", "wifi-high", "wifi", "wifi"];
    h_flex()
        .mt_1p5()
        .gap_x_4()
        .gap_y_1()
        .flex_wrap()
        .text_xs()
        .line_height(rems(1.))
        .text_color(muted(cx))
        .when(st.battery >= 0.0, |d| {
            d.child(
                h_flex()
                    .gap_1()
                    .when(low, |d| d.font_medium().text_color(red_text(cx)))
                    .child(icon(bat).size_4())
                    .child(format!("{b}%{note}")),
            )
        })
        .when(st.storage_total > 0.0, |d| {
            d.child(
                h_flex()
                    .gap_1()
                    .child(icon("hard-drive").size_4())
                    .child(format!("{} free of {}", fmt_bytes(st.storage_free as u64), fmt_bytes(st.storage_total as u64))),
            )
        })
        .when(st.wifi >= 0.0, |d| {
            let i = (st.wifi as usize).min(4);
            d.child(h_flex().gap_1().child(icon(WIFI_ICON[i]).size_4()).child(format!("Wi-Fi {}", WIFI[i])))
        })
}

/// A red count, like unread messages.
pub fn badge(n: usize, _cx: &App) -> Option<Div> {
    (n > 0).then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h_5()
            .min_w_5()
            .px_1p5()
            .rounded_full()
            .bg(rgb(0xe7000b))
            .text_color(white())
            .text_size(px(11.))
            .line_height(px(20.))
            .font_semibold()
            .child(if n > 99 { "99+".to_string() } else { n.to_string() })
    })
}

/// A small gray heading in capitals (SectionLabel in the Tauri page).
pub fn label(text: impl Into<SharedString>, cx: &App) -> Div {
    let text: SharedString = text.into();
    h_flex()
        .min_h_8()
        .items_center()
        .justify_between()
        .child(div().text_xs().line_height(rems(1.)).font_semibold().text_color(muted(cx)).child(text.to_uppercase()))
}

pub fn card(cx: &App) -> Div {
    v_flex().gap_3().p_4().rounded_2xl().border_1().border_color(cx.theme().border).bg(card_bg(cx))
}

/// shadcn's button sizes (the Tauri page's `size` prop); gpui-kit's own are smaller.
pub trait Shad: Styled + Sized {
    /// size="sm": h-8, text-sm.
    fn shad_sm(self) -> Self {
        self.h_8().px_2p5().gap_1p5().text_sm().font_medium()
    }
    /// The default size: h-9.
    fn shad_md(self) -> Self {
        self.h_9().px_3().gap_2().text_sm().font_medium()
    }
    /// size="lg": h-10.
    fn shad_lg(self) -> Self {
        self.h_10().px_4().gap_2().text_sm().font_medium()
    }
    /// size="icon-sm": a square of 32.
    fn shad_icon_sm(self) -> Self {
        self.size_8()
    }
    /// size="icon": a square of 36.
    fn shad_icon(self) -> Self {
        self.size_9()
    }
}
impl Shad for Button {}

/// A setting: what it is, a line about it, and its switch (shadcn's). The whole row toggles it,
/// like the Tauri page's `<label>` rows.
pub fn switch_row(id: impl Into<ElementId>, title: impl Into<SharedString>, sub: Option<String>, on: bool, f: impl Fn(&bool, &mut Window, &mut App) + 'static, cx: &App) -> Div {
    let (id, title) = (id.into(), title.into());
    h_flex()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().line_height(rems(1.25)).font_medium().child(title.clone()))
                .children(sub.map(|s| div().text_xs().line_height(rems(1.)).text_color(muted(cx)).child(s))),
        )
        .child(SwitchLook { id: id.clone(), on })
        // Over the whole row, last so it gets the clicks; it draws nothing.
        .child(base::Switch::new(id).checked(on).accessibility_label(title).on_change(move |next, _, w, cx| f(&next, w, cx)).absolute().inset_0())
}

/// A switch with its words after it, all of it clickable (the Tauri page's inline `<label>`).
pub fn switch_label(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Div {
    let (id, label) = (id.into(), label.into());
    h_flex()
        .gap_2()
        .text_sm()
        .child(SwitchLook { id: id.clone(), on })
        .child(label.clone())
        .child(base::Switch::new(id).checked(on).accessibility_label(label).on_change(move |next, _, w, cx| f(&next, w, cx)).absolute().inset_0())
}

/// shadcn's Switch: a 32×18 pill whose thumb slides across in 150 ms.
#[derive(IntoElement)]
struct SwitchLook {
    id: ElementId,
    on: bool,
}

impl RenderOnce for SwitchLook {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (track, thumb) = {
            let t = cx.theme();
            match (self.on, t.is_dark()) {
                (true, true) => (t.primary, t.primary_foreground),
                (true, false) => (t.primary, t.background),
                (false, true) => (t.input.opacity(0.8), t.foreground),
                (false, false) => (t.input, t.background),
            }
        };
        let ease = || base::Transition::new(std::time::Duration::from_millis(150));
        let x = base::transition((self.id.clone(), "switch-x"), if self.on { 14f32 } else { 0. }, ease(), window, cx);
        let track = base::transition((self.id.clone(), "switch-track"), track, ease(), window, cx);
        let thumb = base::transition((self.id, "switch-thumb"), thumb, ease(), window, cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .w_8()
            .h(rems(1.15))
            .rounded_full()
            .border_1()
            .border_color(transparent_black())
            .bg(track)
            .shadow_xs()
            .child(div().ml(px(x)).size_4().rounded_full().bg(thumb))
    }
}

pub type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// A dialog over the window, as shadcn's Dialog: the rest dims, a click outside or the X closes
/// it, and one taller than the window scrolls, its title too.
pub fn modal(id: &str, title: impl Into<SharedString>, desc: Option<String>, width: f32, close: Close, body: impl IntoElement, cx: &App) -> Stateful<Div> {
    let (c1, c2) = (close.clone(), close);
    // Questions that want an answer have no X (the Tauri page's showCloseButton={false}).
    let x = !matches!(id, "pair-ask" | "offer" | "ask");
    let card = v_flex()
        .id(SharedString::from(format!("modal-card-{id}")))
        .w(px(width))
        .max_w_full()
        .max_h_full()
        .overflow_y_scroll()
        .gap_4()
        .p_6()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .text_color(cx.theme().foreground)
        .shadow_lg()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            v_flex()
                .gap_2()
                .child(div().text_lg().line_height(rems(1.125)).font_semibold().child(title.into()))
                .children(desc.map(|d| div().text_sm().line_height(rems(1.25)).text_color(muted(cx)).child(d))),
        )
        .child(body)
        .when(x, |d| {
            d.child(
                div()
                    .id("modal-close")
                    .absolute()
                    .top_4()
                    .right_4()
                    .rounded_xs()
                    .opacity(0.7)
                    .hover(|s| s.opacity(1.))
                    .child(icon("x").size_4())
                    .on_click(move |_, w, cx| c2(w, cx)),
            )
        });
    div()
        .id(SharedString::from(format!("modal-{id}")))
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(black().opacity(0.5))
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| c1(w, cx))
        .child(Scrolled { id: SharedString::from(format!("modal-scroll-{id}")), card })
}

/// The dialog card with a scrollbar, which shows while it scrolls.
#[derive(IntoElement)]
struct Scrolled {
    id: SharedString,
    card: Stateful<Div>,
}

impl RenderOnce for Scrolled {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let h = window.use_keyed_state(ElementId::from(self.id), cx, |_, _| ScrollHandle::default()).read(cx).clone();
        self.card.track_scroll(&h).vertical_scrollbar(&h)
    }
}

/// A QR code, drawn here from its text.
pub fn qr(text: &str, side: f32) -> Div {
    let code = qrcode::QrCode::new(text.as_bytes()).ok();
    let (w, cells) = code.map_or((0, vec![]), |c| (c.width(), c.to_colors()));
    div().size(px(side)).flex_none().p_2().bg(white()).rounded_lg().child(
        canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                if w == 0 {
                    return;
                }
                let cell = (b.size.width / w as f32).floor().max(px(1.));
                let pad = (b.size.width - cell * w as f32) / 2.;
                for (i, c) in cells.iter().enumerate() {
                    if *c == qrcode::Color::Dark {
                        let o = point(b.origin.x + pad + cell * (i % w) as f32, b.origin.y + pad + cell * (i / w) as f32);
                        window.paint_quad(fill(Bounds::new(o, size(cell, cell)), black()));
                    }
                }
            },
        )
        .size_full(),
    )
}

/// RGBA pixels as a picture GPUI draws (it wants BGRA).
pub fn to_render(mut img: image::RgbaImage) -> Arc<RenderImage> {
    for p in img.pixels_mut() {
        p.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}

/// A base64 JPEG or PNG (camera frames, phone thumbnails); `small` makes a thumbnail of it.
pub fn decode_image(b64: &str, small: bool) -> Option<Arc<RenderImage>> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let img = if small { img.thumbnail(200, 200) } else { img };
    Some(to_render(img.into_rgba8()))
}

/// A pasted picture as PNG bytes, to save as a file.
pub fn to_png(img: &Image) -> Result<Vec<u8>, String> {
    if img.format == ImageFormat::Png {
        return Ok(img.bytes.clone());
    }
    let d = image::load_from_memory(&img.bytes).map_err(|e| e.to_string())?;
    let mut out = std::io::Cursor::new(vec![]);
    d.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// The app's logo, black, or white for dark backgrounds.
pub fn logo(white: bool) -> Arc<RenderImage> {
    static L: OnceLock<[Arc<RenderImage>; 2]> = OnceLock::new();
    let l = L.get_or_init(|| {
        let img = image::load_from_memory(include_bytes!("../assets/logo.png")).expect("logo.png").into_rgba8();
        let mut w = img.clone();
        for p in w.pixels_mut() {
            p.0[0] = 255;
            p.0[1] = 255;
            p.0[2] = 255;
        }
        [to_render(img), to_render(w)]
    });
    l[white as usize].clone()
}

pub fn is_picture(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp")
}

thread_local! {
    /// Small pictures of files on this PC (none while one is made).
    static THUMBS: std::cell::RefCell<HashMap<String, Option<Arc<RenderImage>>>> = Default::default();
}

/// A file's thumbnail, if it's a picture: none yet while it's made off the UI thread (the
/// windows redraw when it's done).
pub fn thumb(path: &str) -> Option<Arc<RenderImage>> {
    if !is_picture(path) {
        return None;
    }
    THUMBS.with_borrow_mut(|t| {
        if let Some(i) = t.get(path) {
            return i.clone();
        }
        // ponytail: at 60 the whole cache goes (each window lets go of them); an LRU if that shows.
        if t.len() >= 60 {
            crate::send(crate::Msg::DropImages(std::mem::take(t).into_values().flatten().collect()));
        }
        t.insert(path.to_string(), None);
        let p = path.to_string();
        std::thread::spawn(move || {
            let img = image::open(&p).ok().map(|i| to_render(i.thumbnail(200, 200).into_rgba8()));
            crate::send(crate::Msg::Thumb(p, img));
        });
        None
    })
}

pub fn thumb_made(path: String, img: Option<Arc<RenderImage>>) {
    THUMBS.with_borrow_mut(|t| {
        if let Some(slot) = t.get_mut(&path) {
            *slot = img;
        }
    });
}

/// The files picked in Windows' own dialog (none if cancelled).
pub async fn pick(cx: &mut AsyncApp, folders: bool, multiple: bool) -> Vec<String> {
    let rx = cx.update(|cx| cx.prompt_for_paths(PathPromptOptions { files: !folders, directories: folders, multiple, prompt: None }));
    match rx.await {
        Ok(Ok(Some(p))) => p.into_iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        _ => vec![],
    }
}
