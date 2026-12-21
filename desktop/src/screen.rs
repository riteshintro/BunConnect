//! Another PC's screen, to use that PC from this one (the phone's Screen, for a PC). Pictures of
//! its screen come one after another; this window's mouse and keys go to it as the phone remote's
//! messages, in the order they happen (`shell::notify`). The other PC asks its user first
//! ("control"), as it does for a phone.

use crate::shell;
use crate::ui::{icon, muted, Shad, Weight};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme};
use gpui_kit::*;
use serde_json::{json, Value};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

pub struct ScreenView {
    peer: String,
    name: String,
    focus: FocusHandle,
    frame: Option<Arc<RenderImage>>,
    /// Frames no longer shown: the window lets go of them.
    old: Vec<Arc<RenderImage>>,
    err: Option<String>,
    /// Where the picture was drawn last: where the mouse is on the other screen.
    pic: Rc<Cell<Bounds<Pixels>>>,
    /// How wide a picture to ask for: the room it has, in device pixels.
    want_w: Rc<Cell<u32>>,
    /// Held down over there: the modifier keys held here, and mouse buttons.
    mods: Modifiers,
    buttons: Vec<&'static str>,
    /// Wheel turned, not yet a whole notch over there.
    wheel: (f32, f32),
    poll: Task<()>,
    _subs: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for ScreenView {}

impl ScreenView {
    pub fn new(peer: String, name: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // A key or button let go of where this window can't see it would stay down over there.
        let subs = [
            cx.on_blur(&focus, window, |v, _, _| v.let_go()),
            cx.observe_window_activation(window, |v, window, _| {
                if !window.is_window_active() {
                    v.let_go();
                }
            }),
        ];
        let mut v = Self {
            peer,
            name,
            focus,
            frame: None,
            old: vec![],
            err: None,
            pic: Rc::new(Cell::new(Bounds::default())),
            want_w: Rc::new(Cell::new(1920)),
            mods: Modifiers::default(),
            buttons: vec![],
            wheel: (0., 0.),
            poll: Task::ready(()),
            _subs: subs,
        };
        v.start(cx);
        v
    }

    /// Ask for control, then show the screen until something fails (shown, with Try again).
    // ponytail: a JPEG per picture, ~5-15 a second on Wi-Fi; the PC's `video` (H.264) needs a decoder here
    fn start(&mut self, cx: &mut Context<Self>) {
        self.err = None;
        let peer = self.peer.clone();
        self.poll = cx.spawn(async move |this, cx| {
            let mut r = shell::call("ext_request", json!({"peer": peer, "v": {"op": "control"}})).await;
            while r.is_ok() {
                // Pictures not drawn yet pile up while nothing draws (a minimized window): wait.
                let Ok(want) = this.update(cx, |v, _| (v.old.len() < 2).then(|| v.want_w.get())) else { return };
                let Some(w) = want else {
                    cx.background_executor().timer(Duration::from_millis(50)).await;
                    continue;
                };
                r = shell::call("ext_request", json!({"peer": peer, "v": {"op": "screen", "w": w}})).await;
                let Ok(jpg) = r.as_ref().map(|v| v["jpg"].as_str().unwrap_or_default().to_string()) else { break };
                let img = cx.background_spawn(async move { crate::ui::decode_image(&jpg, false) }).await;
                let shown = this.update(cx, |v, cx| {
                    if let Some(old) = img.and_then(|i| v.frame.replace(i)) {
                        v.old.push(old);
                    }
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
            if let Err(e) = r {
                let _ = this.update(cx, |v, cx| {
                    v.err = Some(e);
                    cx.notify();
                });
            }
        });
        cx.notify();
    }

    /// Showing the other screen, so input goes to it.
    fn live(&self) -> bool {
        self.frame.is_some() && self.err.is_none()
    }

    fn send(&self, v: Value) {
        let _ = shell::notify(&self.peer, v);
    }

    /// Hold the same modifier keys over there as here. Not Win: Windows keeps its shortcuts here.
    fn sync_mods(&mut self, m: Modifiers) {
        for (k, was, now) in [("ctrl", self.mods.control, m.control), ("alt", self.mods.alt, m.alt), ("shift", self.mods.shift, m.shift)] {
            if was != now {
                self.send(json!({"op": "key", "k": k, "d": if now { "down" } else { "up" }}));
            }
        }
        self.mods = m;
    }

    /// Let go of everything held over there.
    fn let_go(&mut self) {
        self.sync_mods(Modifiers::default());
        for b in std::mem::take(&mut self.buttons) {
            self.send(json!({"op": "btn", "b": b, "d": "up"}));
        }
    }

    /// Closing: the pictures, for the window to let go of.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        let mut v = std::mem::take(&mut self.old);
        v.extend(self.frame.take());
        v
    }

    fn move_to(&mut self, pos: Point<Pixels>) -> bool {
        let Some((x, y)) = spot(self.pic.get(), pos, !self.buttons.is_empty()).filter(|_| self.live()) else { return false };
        self.send(json!({"op": "to", "x": x, "y": y}));
        true
    }

    fn press(&mut self, b: &'static str, down: bool, pos: Point<Pixels>, m: Modifiers, window: &mut Window, cx: &mut Context<Self>) {
        if down {
            window.focus(&self.focus, cx);
            if self.buttons.contains(&b) || !self.move_to(pos) {
                return;
            }
            self.sync_mods(m);
            self.buttons.push(b);
        } else {
            if !self.buttons.contains(&b) {
                return;
            }
            self.move_to(pos); // still held: a drag off the picture ends at its edge
            self.buttons.retain(|x| *x != b);
        }
        self.send(json!({"op": "btn", "b": b, "d": if down { "down" } else { "up" }}));
    }

    fn scroll(&mut self, e: &ScrollEvent) {
        if spot(self.pic.get(), e.position, false).is_none() || !self.live() {
            return;
        }
        self.sync_mods(e.modifiers);
        let (x, y) = notches(e.delta, e.modifiers.shift);
        let (x, y) = (self.wheel.0 + x, self.wheel.1 + y);
        let (nx, ny) = (x.trunc(), y.trunc());
        self.wheel = (x - nx, y - ny);
        if nx != 0. || ny != 0. {
            self.send(json!({"op": "scroll", "x": nx, "y": ny}));
        }
    }

    fn key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation(); // Escape too: it's the other PC's
        if !self.live() {
            if e.keystroke.key == "escape" {
                cx.emit(DismissEvent);
            }
            return;
        }
        self.sync_mods(e.keystroke.modifiers);
        if let Some(v) = key_msg(&e.keystroke) {
            self.send(v);
        }
    }
}

impl Drop for ScreenView {
    fn drop(&mut self) {
        self.let_go();
    }
}

impl Render for ScreenView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for i in self.old.drain(..) {
            let _ = window.drop_image(i);
        }
        let theme = cx.theme();
        // Drawn by hand to know where: the picture as big as fits, centered.
        let (frame, pic, want_w) = (self.frame.clone(), self.pic.clone(), self.want_w.clone());
        let picture = canvas(
            |_, _, _| {},
            move |area, _, window, _| {
                want_w.set(((area.size.width.as_f32() * window.scale_factor()) as u32).max(320));
                let Some(f) = frame else { return };
                let s = f.size(0);
                let b = fit(area, size(s.width.0 as f32, s.height.0 as f32));
                pic.set(b);
                let _ = window.paint_image(b, b, Corners::default(), f, 0, false);
            },
        )
        .absolute()
        .size_full();
        let status = match (&self.err, &self.frame) {
            (Some(e), _) => Some(
                v_flex()
                    .occlude()
                    .max_w_96()
                    .items_center()
                    .gap_3()
                    .p_5()
                    .rounded_2xl()
                    .bg(theme.background)
                    .text_color(theme.foreground)
                    .child(div().text_sm().text_center().child(e.clone()))
                    .child(Button::new("screen-retry").primary().label("Try again").shad_sm().on_click(cx.listener(|v, _: &ClickEvent, _, cx| v.start(cx))))
                    .into_any_element(),
            ),
            (None, None) => Some(div().text_sm().text_color(white().opacity(0.7)).child(format!("Connecting to {}…", self.name)).into_any_element()),
            _ => None,
        };
        let mut area = div()
            .id("screen")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(black())
            .track_focus(&self.focus)
            .key_context("Screen")
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| v.key(e, cx)))
            .on_modifiers_changed(cx.listener(|v, e: &ModifiersChangedEvent, window, _| {
                if v.focus.is_focused(window) && v.live() {
                    v.sync_mods(e.modifiers);
                }
            }))
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, _| {
                v.move_to(e.position);
            }))
            .on_scroll(cx.listener(|v, e: &ScrollEvent, _, _| v.scroll(e)))
            .child(picture)
            .children(status.map(|s| div().absolute().inset_0().flex().items_center().justify_center().child(s)));
        for (b, name) in [(MouseButton::Left, "left"), (MouseButton::Right, "right"), (MouseButton::Middle, "middle")] {
            area = area
                .on_mouse_down(b, cx.listener(move |v, e: &MouseDownEvent, window, cx| v.press(name, true, e.position, e.modifiers, window, cx)))
                .on_mouse_up(b, cx.listener(move |v, e: &MouseUpEvent, window, cx| v.press(name, false, e.position, e.modifiers, window, cx)))
                .on_mouse_up_out(b, cx.listener(move |v, e: &MouseUpEvent, window, cx| v.press(name, false, e.position, e.modifiers, window, cx)));
        }
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .h_11()
                    .px_4()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(icon("screen-share").size_4().flex_none().text_color(muted(cx)))
                    .child(div().flex_none().text_sm().font_medium().child(self.name.clone()))
                    .child(div().min_w_0().truncate().text_xs().text_color(muted(cx)).child("Win, Alt+Tab and Ctrl+Alt+Del stay on this PC"))
                    .child(div().flex_1())
                    .child(
                        Button::new("screen-full")
                            .ghost()
                            .icon(icon(if window.is_fullscreen() { "minimize" } else { "maximize" }))
                            .shad_icon_sm()
                            .tooltip("Full screen")
                            .on_click(|_, window, _| window.toggle_fullscreen()),
                    )
                    .child(Button::new("screen-close").ghost().icon(icon("x")).shad_icon_sm().tooltip("Close").on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(DismissEvent)))),
            )
            .child(area)
    }
}

/// The picture's box in `area`: as big as fits, centered.
fn fit(area: Bounds<Pixels>, pic: Size<f32>) -> Bounds<Pixels> {
    let k = (area.size.width.as_f32() / pic.width).min(area.size.height.as_f32() / pic.height);
    let s = size(px(pic.width * k), px(pic.height * k));
    Bounds::new(area.origin + point((area.size.width - s.width) / 2., (area.size.height - s.height) / 2.), s)
}

/// Where `pos` is on the picture, from 0 to 1 each way. Off it: none, or its nearest edge when
/// `clamp` (a drag that runs off it).
fn spot(pic: Bounds<Pixels>, pos: Point<Pixels>, clamp: bool) -> Option<(f32, f32)> {
    let (w, h) = (pic.size.width.as_f32(), pic.size.height.as_f32());
    if w < 1. || h < 1. {
        return None;
    }
    let (x, y) = ((pos.x - pic.origin.x).as_f32() / w, (pos.y - pic.origin.y).as_f32() / h);
    let on = (0. ..=1.).contains(&x) && (0. ..=1.).contains(&y);
    (on || clamp).then(|| (x.clamp(0., 1.), y.clamp(0., 1.)))
}

/// GPUI's scroll in wheel notches over there (enigo's: positive scrolls down or right). GPUI gives
/// lines, up and left positive, and turns Shift+wheel sideways; Shift is held over there too, so
/// that goes as the wheel it was.
// ponytail: 3 lines a notch, Windows' default; read SPI_GETWHEELSCROLLLINES if someone changed it
fn notches(d: ScrollDelta, shift: bool) -> (f32, f32) {
    let l = match d {
        ScrollDelta::Lines(l) => l,
        ScrollDelta::Pixels(p) => point(p.x.as_f32() / 20., p.y.as_f32() / 20.),
    };
    let (x, y) = if shift { (0., l.x) } else { (l.x, l.y) };
    (-x / 3., -y / 3.)
}

/// What a key pressed here sends: the character it types, whatever the other PC's keyboard
/// layout, or else the key itself (the names are the ones features.rs `key()` knows), with Ctrl,
/// Alt and Shift already held there (`sync_mods`).
fn key_msg(k: &Keystroke) -> Option<Value> {
    if matches!(k.key.as_str(), "control" | "alt" | "shift" | "platform" | "function") {
        return None;
    }
    match &k.key_char {
        Some(c) if !k.modifiers.control && !k.modifiers.alt && !c.chars().any(char::is_control) => Some(json!({"op": "text", "s": c})),
        _ => Some(json!({"op": "key", "k": k.key, "d": "click"})),
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's `test` attribute would take the place of Rust's.
    use super::{fit, key_msg, notches, spot};
    use gpui_kit::{point, px, size, Bounds, Keystroke, ScrollDelta};
    use serde_json::json;

    #[test]
    fn mouse_lands_on_the_right_spot() {
        // A 1600x900 picture in a 1000x1000 box at (100, 50): 1000x562.5, centered top to bottom.
        let area = Bounds::new(point(px(100.), px(50.)), size(px(1000.), px(1000.)));
        let pic = fit(area, size(1600., 900.));
        assert_eq!(pic.size, size(px(1000.), px(562.5)));
        assert_eq!(pic.origin, point(px(100.), px(268.75)));
        assert_eq!(spot(pic, point(px(600.), px(550.)), false), Some((0.5, 0.5)));
        assert_eq!(spot(pic, point(px(100.), px(268.75)), false), Some((0., 0.)));
        assert_eq!(spot(pic, point(px(600.), px(100.)), false), None); // the black band above it
        assert_eq!(spot(pic, point(px(1200.), px(100.)), true), Some((1., 0.))); // a drag off the corner
        assert_eq!(spot(Bounds::default(), point(px(1.), px(1.)), true), None); // nothing shown yet
    }

    #[test]
    fn wheel_turns_the_same_way() {
        assert_eq!(notches(ScrollDelta::Lines(point(0., 3.)), false), (-0., -1.)); // up a notch
        assert_eq!(notches(ScrollDelta::Lines(point(0., -6.)), false), (-0., 2.)); // down two
        assert_eq!(notches(ScrollDelta::Lines(point(-3., 0.)), false), (1., -0.)); // tilted right
        assert_eq!(notches(ScrollDelta::Lines(point(3., 0.)), true), (-0., -1.)); // Shift: up, as turned
    }

    #[test]
    fn keys_type_or_press() {
        let k = |s: &'static str, ch: Option<&str>| Keystroke { key_char: ch.map(String::from), ..Keystroke::parse(s).unwrap() };
        assert_eq!(key_msg(&k("a", Some("a"))), Some(json!({"op": "text", "s": "a"})));
        assert_eq!(key_msg(&k("shift-a", Some("A"))), Some(json!({"op": "text", "s": "A"})));
        assert_eq!(key_msg(&k("ctrl-c", None)), Some(json!({"op": "key", "k": "c", "d": "click"})));
        assert_eq!(key_msg(&k("enter", Some("\r"))), Some(json!({"op": "key", "k": "enter", "d": "click"})));
        assert_eq!(key_msg(&k("pageup", None)), Some(json!({"op": "key", "k": "pageup", "d": "click"})));
        assert_eq!(key_msg(&k("shift", None)), None);
    }
}
