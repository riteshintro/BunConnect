//! The main window: title bar, devices on the left, the picked device on the right (its tiles and
//! settings, its files, or the chat), and the dialogs over it.

use crate::dialogs::{self, Confirm, Dlg};
use crate::screen::ScreenView;
use crate::store::{finished, ChatMsg, HistoryItem, Panel, Peer, Store, Toast, ToastAct, ToastKind, Transfer};
use crate::ui::{self, icon, muted, Shad, Weight};
use crate::shell;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Theme, TitleBar, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

gpui_kit::actions!(bunc, [PasteFiles]);

/// Where the second screen's driver is, and how to install it.
const SECOND_SCREEN_PAGE: &str = "https://riteshintro.github.io/BunConnect/#second-screen";

type Act = Rc<dyn Fn(&mut MainView, &mut Window, &mut Context<MainView>)>;

/// Tailwind's text sizes come with their line heights; GPUI's keep the window's 1.4.
trait Tw: Styled + Sized {
    fn tw_xs(self) -> Self {
        self.text_xs().line_height(rems(1.))
    }
    fn tw_sm(self) -> Self {
        self.text_sm().line_height(rems(1.25))
    }
    fn tw_base(self) -> Self {
        self.text_base().line_height(rems(1.5))
    }
}
impl<T: Styled> Tw for T {}

/// A button's variant, for [`Off::off`].
#[derive(Clone, Copy)]
enum Look {
    Primary,
    Outline,
    Ghost,
}

/// shadcn's disabled button keeps its colors at half opacity; gpui-kit's own turns gray.
trait Off: Styled + Disableable + Sized {
    fn off(self, off: bool, look: Look, cx: &App) -> Self {
        if !off {
            return self;
        }
        let t = cx.theme();
        if let Look::Primary = look {
            // CSS fades the button as one layer; GPUI fades each layer alone, which washes the
            // label into its own background. So mix the faded colors with the card behind instead.
            let back = ui::card_bg(cx);
            let bg = back.blend(t.primary.opacity(0.5));
            return self.disabled(true).bg(bg).border_color(bg).text_color(back.blend(t.primary_foreground.opacity(0.5)));
        }
        let b = self.disabled(true).opacity(0.5);
        match look {
            Look::Outline => b.bg(t.input_background()).text_color(t.button_foreground).border_color(t.input),
            _ => b.text_color(t.secondary_foreground),
        }
    }
}
impl Off for Button {}

/// The ring toast, removed when the phone stops ringing.
struct RingToast;

struct Tile {
    label: &'static str,
    sub: String,
    icon: &'static str,
    badge: usize,
    offline: bool,
    act: Act,
}

pub struct MainView {
    store: Entity<Store>,
    focus: FocusHandle,
    chat: Entity<TextareaState>,
    chat_ph: String,
    chat_seen: (String, usize),
    chat_scroll: ScrollHandle,
    panel_scroll: ScrollHandle,
    replies: HashMap<String, Entity<InputState>>,
    /// Reply boxes with text in them: their Send buttons are on.
    reply_full: HashSet<String>,
    /// The message box has text: its Send button is on.
    chat_full: bool,
    /// History filter: 0 all, 1 received, 2 sent.
    filter: u8,
    dialog: Option<Dlg>,
    dlg_sub: Option<Subscription>,
    offer_always: bool,
    /// A history row pressed: where, and its file (a drag from it drags the file out).
    press: Option<(Point<Pixels>, String)>,
    /// Another PC's screen, in place of the devices.
    screen: Option<(Entity<ScreenView>, Subscription)>,
    _subs: Vec<Subscription>,
}

impl MainView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = crate::store(cx);
        let chat = cx.new(|cx| TextareaState::new(window, cx).submit_on_enter(true).auto_grow(1, 6));
        let subs = vec![
            cx.subscribe_in(&chat, window, |this, chat, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { shift: false, .. } => this.send_chat(window, cx),
                InputEvent::Change => {
                    let full = !chat.read(cx).value().trim().is_empty();
                    if full != this.chat_full {
                        this.chat_full = full;
                        cx.notify();
                    }
                }
                _ => {}
            }),
            cx.observe_in(&store, window, |this, store, window, cx| {
                let toasts = store.update(cx, |s, _| std::mem::take(&mut s.toasts));
                for t in toasts {
                    this.toast(t, window, cx);
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                crate::FOCUSED.store(active, Relaxed);
                if active {
                    this.store.update(cx, |s, cx| {
                        if let (Panel::Chat, Some(id)) = (s.panel, s.sel().map(|p| p.id.clone())) {
                            s.unread.insert(id, 0);
                            cx.notify();
                        }
                    });
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| ui::apply_theme(Some(window), cx)),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        crate::FOCUSED.store(true, Relaxed);
        // Toasts where the Tauri page's sonner puts them: bottom right, 24 from the edges, 356 wide.
        let n = &mut Theme::global_mut(cx).notification;
        n.placement = Anchor::BottomRight;
        n.margins.right = px(24.);
        n.margins.bottom = px(24.);
        n.width = px(356.);
        ui::apply_theme(Some(window), cx);
        store.update(cx, |s, cx| {
            s.load_outputs(cx);
            if let Some(v) = s.update.as_ref().map(|r| r.version.clone()) {
                s.toast(Toast::info(format!("Bun Connect {v} is ready")).text("Restarts in a few seconds.").act(ToastAct::Restart), cx);
            }
        });
        Self {
            store,
            focus,
            chat,
            chat_ph: String::new(),
            chat_seen: (String::new(), 0),
            chat_scroll: ScrollHandle::new(),
            panel_scroll: ScrollHandle::new(),
            replies: HashMap::new(),
            reply_full: HashSet::new(),
            chat_full: false,
            filter: 0,
            dialog: None,
            dlg_sub: None,
            offer_always: false,
            press: None,
            screen: None,
            _subs: subs,
        }
    }

    /// A toast the way the Tauri page's sonner draws it: no icon on a plain one, a gray icon on
    /// success and error, 13px text, and the action as a small inverted button.
    fn toast(&mut self, t: Toast, window: &mut Window, cx: &mut Context<Self>) {
        let theme = cx.theme();
        let desc_color: Hsla = if theme.is_dark() { hsla(0., 0., 0.91, 1.) } else { rgb(0x3f3f3f).into() };
        let (btn_bg, btn_fg) = (theme.popover_foreground, theme.popover);
        let (title, text) = (SharedString::from(t.title), t.text.map(SharedString::from));
        let ic = match t.kind {
            ToastKind::Info => None,
            ToastKind::Success => Some("circle-check"),
            ToastKind::Error => Some("octagon-x"),
        };
        let mut n = Notification::new()
            .placement(Anchor::BottomRight)
            .p_4()
            .gap_1p5()
            .content(move |_, _, _| {
                v_flex()
                    .gap_0p5()
                    .text_size(px(13.))
                    .child(div().font_medium().line_height(px(19.5)).child(title.clone()))
                    .when_some(text.clone(), |d, s| d.child(div().line_height(px(18.2)).text_color(desc_color).child(s)))
                    .into_any_element()
            });
        if let Some(ic) = ic {
            n = n.icon(icon(ic).size_4().ml(px(-3.)).mr_1());
        }
        let action = move |id: &'static str, label: &'static str| {
            Button::new(id).primary().child(div().text_xs().child(label)).accessibility_label(label).rounded_sm().font_medium().bg(btn_bg).text_color(btn_fg)
        };
        n = match t.act {
            Some(ToastAct::Reply(peer)) => n
                .action(move |_, _, cx| {
                    let (me, peer) = (cx.entity(), peer.clone());
                    action("reply", "Reply").on_click(move |_, window, cx| {
                        me.update(cx, |n, cx| n.dismiss(window, cx));
                        crate::open_main(Some(peer.clone()), true, cx);
                    })
                })
                .autohide(true),
            Some(ToastAct::StopRing(peer)) => {
                // Up for the 30 seconds it rings, as in the Tauri page; gpui-kit's own autohide is 5.
                let key = SharedString::from(format!("{peer}-{}", crate::store::now_ms()));
                let k2 = key.clone();
                cx.spawn_in(window, async move |_, cx| {
                    cx.background_executor().timer(Duration::from_secs(30)).await;
                    let _ = cx.update(|window, cx| window.remove_notification1::<RingToast>(k2, cx));
                })
                .detach();
                n.id1::<RingToast>(key).action(move |_, _, cx| {
                    let (me, peer) = (cx.entity(), peer.clone());
                    action("stop", "Stop").on_click(move |_, window, cx| {
                        me.update(cx, |n, cx| n.dismiss(window, cx));
                        let _ = shell::call("ext_request", json!({"peer": peer, "v": {"op": "ring", "on": false}}));
                    })
                })
            }
            Some(ToastAct::Restart) => n.action(move |_, _, _| action("restart", "Restart").on_click(|_, _, cx| crate::jobs::install(cx))),
            None => n,
        };
        window.push_notification(n, cx);
    }

    fn open(&mut self, d: Dlg, window: &mut Window, cx: &mut Context<Self>) {
        self.dlg_sub = match &d {
            Dlg::Pair(e) => Some(cx.subscribe_in(e, window, Self::dismissed)),
            Dlg::Settings(e) => Some(cx.subscribe_in(e, window, Self::dismissed)),
            Dlg::Web(e) => Some(cx.subscribe_in(e, window, Self::dismissed)),
            Dlg::Media(e) => Some(cx.subscribe_in(e, window, Self::dismissed)),
            Dlg::Photos(e) => Some(cx.subscribe_in(e, window, Self::dismissed)),
            Dlg::Quick(e) => Some(cx.subscribe_in(e, window, Self::dismissed)),
            Dlg::MicOut | Dlg::Confirm(_) => None,
        };
        self.dialog = Some(d);
        cx.notify();
    }

    fn dismissed<T>(&mut self, _: &Entity<T>, _: &DismissEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Dlg::Photos(p)) = &self.dialog {
            for i in p.update(cx, |p, _| p.take_images()) {
                let _ = window.drop_image(i);
            }
        }
        self.dialog = None;
        self.dlg_sub = None;
        cx.notify();
    }

    fn closer(cx: &Context<Self>) -> ui::Close {
        let me = cx.entity().downgrade();
        Rc::new(move |window, cx| {
            let _ = me.update(cx, |this, cx| this.close(window, cx));
        })
    }

    fn confirm(&mut self, title: &str, text: String, buttons: Vec<(String, bool, Rc<dyn Fn(&mut App)>)>, window: &mut Window, cx: &mut Context<Self>) {
        self.open(Dlg::Confirm(Confirm { title: title.into(), text, buttons }), window, cx);
    }

    /// Ask before deleting a chat message or a history entry; a received file still on this PC
    /// can go to the Recycle Bin with it.
    fn ask_delete(&mut self, what: &str, place: &str, files: Vec<String>, on_list: Rc<dyn Fn(&mut App)>, window: &mut Window, cx: &mut Context<Self>) {
        let files: Vec<String> = files.into_iter().filter(|f| std::path::Path::new(f).exists()).collect();
        if files.is_empty() {
            return self.confirm("Delete", format!("Delete this {what} from the {place}?"), vec![("Delete".into(), true, on_list)], window, cx);
        }
        let name = if files.len() == 1 {
            format!("\"{}\"", file_name(&files[0]))
        } else {
            format!("its {} files", files.len())
        };
        let l2 = on_list.clone();
        let too: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            let (f, l) = (shell::call("trash_files", json!({"paths": files})), l2.clone());
            let st = crate::store(cx);
            cx.spawn(async move |cx| match f.await {
                Ok(_) => cx.update(|cx| l(cx)),
                Err(e) => cx.update(|cx| st.update(cx, |s, cx| s.toast(Toast::err(e), cx))),
            })
            .detach();
        });
        let text = format!("Remove this {what} from the {place} only, or also move {name} to the Recycle Bin?");
        self.confirm("Delete", text, vec![(format!("Only from the {place}"), false, on_list), ("Delete the file too".into(), true, too)], window, cx);
    }

    fn send_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.chat.read(cx).value().trim().to_string();
        let Some(peer) = self.store.read(cx).sel().filter(|p| p.online).map(|p| p.id.clone()) else { return };
        if text.is_empty() {
            return;
        }
        self.chat.update(cx, |s, cx| s.set_value("", window, cx));
        self.chat_full = false;
        cx.notify();
        let st = self.store.clone();
        cx.spawn(async move |_, cx| {
            let r: Result<(), String> = async {
                shell::call("ext_request", json!({"peer": peer, "v": {"op": "chat", "text": text}})).await?;
                let msg = ChatMsg { id: None, me: true, text, at: crate::store::now_ms(), files: None, path: None };
                shell::call("chat_add", json!({"peer": peer, "msg": msg})).await?;
                Ok(())
            }
            .await;
            if let Err(e) = r {
                cx.update(|cx| st.update(cx, |s, cx| s.toast(Toast::err(e), cx)));
            }
        })
        .detach();
    }

    /// Files dropped on the window: the device under them, else the only one connected.
    fn drop_files(&mut self, target: Option<String>, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let paths: Vec<String> = paths.paths().iter().map(|p| p.to_string_lossy().into_owned()).collect();
        self.store.update(cx, |s, cx| {
            let online: Vec<String> = s.peers.iter().filter(|p| p.online).map(|p| p.id.clone()).collect();
            let to = target.filter(|t| online.contains(t)).or_else(|| (online.len() == 1).then(|| online[0].clone()));
            match to {
                Some(id) => {
                    s.send_to(&id, paths, cx);
                    s.selected = Some(id);
                    s.panel = Panel::Files;
                    cx.notify();
                }
                None => s.toast(Toast::info(if online.is_empty() { "No device is connected." } else { "Drop the files onto a connected device." }), cx),
            }
        });
    }

    fn pick_send(&self, peer: &str, folders: bool, cx: &mut App) {
        let (st, peer) = (self.store.clone(), peer.to_string());
        st.update(cx, |s, cx| {
            s.panel = Panel::Files;
            cx.notify();
        });
        cx.spawn(async move |cx| {
            let paths = ui::pick(cx, folders, true).await;
            cx.update(|cx| st.update(cx, |s, cx| s.send_to(&peer, paths, cx)));
        })
        .detach();
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.read(cx).cam.is_some() {
            self.store.update(cx, |s, cx| s.close_cam(cx));
        } else if self.dialog.is_some() {
            self.close(window, cx);
        }
    }

    fn open_screen(&mut self, peer: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let v = cx.new(|cx| ScreenView::new(peer, name, window, cx));
        let sub = cx.subscribe_in(&v, window, |this, _, _: &DismissEvent, window, cx| this.close_screen(window, cx));
        self.screen = Some((v, sub));
        cx.notify();
    }

    fn close_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((v, _)) = self.screen.take() {
            for i in v.update(cx, |v, _| v.take_images()) {
                let _ = window.drop_image(i);
            }
        }
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    // ------------------------------------------------------------------ title bar and sidebar

    /// The Tauri page's TitleBar: logo, name, share / pair / settings, and the window's buttons.
    fn title_bar(&self, s: &Store, maximized: bool, cx: &Context<Self>) -> impl IntoElement {
        let name = s.info.as_ref().map(|i| i.name.clone()).unwrap_or_default();
        let theme = cx.theme();
        let (fg, hover) = (theme.foreground, theme.muted);
        let ctl = |id: &'static str, area: WindowControlArea, ic: &'static str, side: f32| {
            let close = area == WindowControlArea::Close;
            div()
                .id(id)
                .w_11()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted(cx))
                .window_control_area(area)
                .hover(move |st| if close { st.bg(rgb(0xe7000b)).text_color(white()) } else { st.bg(hover).text_color(fg) })
                .child(icon(ic).size(px(side)))
        };
        TitleBar::new().window_controls(false).h_12().pl_4().bg(theme.background.opacity(0.9)).child(
            h_flex()
                .w_full()
                .h_full()
                .gap_2()
                .child(img(ui::logo(theme.is_dark())).h_6().w(px(30.)).flex_none())
                .child(div().text_sm().font_semibold().flex_none().child("Bun Connect"))
                .when(!name.is_empty(), |d| d.child(div().text_xs().text_color(muted(cx)).min_w_0().truncate().child(format!("This PC · {name}"))))
                .child(div().flex_1())
                .child(
                    // The title bar takes presses to move the window; these must reach the buttons.
                    h_flex()
                        .h_full()
                        .gap_2()
                        .occlude()
                        .child(
                            Button::new("web")
                                .ghost()
                                .icon(icon("globe"))
                                .shad_icon_sm()
                                .tooltip("Share with a browser")
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    let d = cx.new(|cx| dialogs::WebDlg::new(cx));
                                    this.open(Dlg::Web(d), window, cx);
                                })),
                        )
                        .child(
                            Button::new("pair")
                                .primary()
                                .icon(icon("plus"))
                                .label("Pair a device")
                                .shad_sm()
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_pair(window, cx))),
                        )
                        .child(
                            Button::new("settings")
                                .ghost()
                                .icon(icon("settings"))
                                .shad_icon_sm()
                                .tooltip("Settings")
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    let d = cx.new(|cx| dialogs::SettingsDlg::new(window, cx));
                                    this.open(Dlg::Settings(d), window, cx);
                                })),
                        )
                        .child(
                            h_flex()
                                .ml_2()
                                .h_full()
                                .border_l_1()
                                .border_color(theme.border)
                                .child(ctl("win-min", WindowControlArea::Min, "minus", 16.))
                                .child(ctl("win-max", WindowControlArea::Max, if maximized { "copy" } else { "square" }, 14.))
                                .child(ctl("win-close", WindowControlArea::Close, "x", 16.)),
                        ),
                ),
        )
    }

    fn open_pair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let d = cx.new(|cx| dialogs::PairDlg::new(window, cx));
        self.open(Dlg::Pair(d), window, cx);
    }

    /// The device list (the Tauri page's aside): a card per device, then Pair.
    fn sidebar(&self, s: &Store, wide: bool, cx: &Context<Self>) -> impl IntoElement {
        let sel = s.sel().map(|p| p.id.clone());
        let theme = cx.theme();
        let (hover, card, fg40, primary, accent) = (theme.muted.opacity(0.5), ui::card_bg(cx), theme.foreground.opacity(0.4), theme.primary, theme.accent);
        let rows = s.peers.iter().map(|p| {
            let n = s.unread.get(&p.id).copied().unwrap_or(0) as usize + s.waiting_from(&p.id);
            let (id, id2) = (p.id.clone(), p.id.clone());
            let online = p.online;
            h_flex()
                .id(SharedString::from(format!("dev-{}", p.id)))
                .flex_none()
                .min_h_16()
                .gap_3()
                .p_3()
                .rounded_2xl()
                .border_1()
                .border_color(theme.border)
                .cursor_pointer()
                .hover(move |st| st.bg(hover))
                .when(sel.as_deref() == Some(p.id.as_str()), |d| d.border_color(fg40).bg(card))
                .drag_over::<ExternalPaths>(move |st, _, _, _| if online { st.border_dashed().border_color(primary).bg(accent) } else { st })
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                    this.drop_files(Some(id.clone()), paths, cx);
                    cx.stop_propagation();
                }))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.store.update(cx, |s, cx| {
                        s.selected = Some(id2.clone());
                        s.panel = Panel::Device;
                        cx.notify();
                    })
                }))
                .child(ui::device_icon_box(&p.platform, p.online, 40., cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_semibold().truncate().line_height(rems(1.5)).when(!p.online, |d| d.text_color(muted(cx))).child(p.name.clone()))
                        .child(ui::status(p, s.status.get(&p.id).map(|st| st.battery), false, cx)),
                )
                .children(ui::badge(n, cx))
        });
        v_flex()
            .id("devices")
            .w(px(if wide { 288. } else { 240. }))
            .flex_none()
            .h_full()
            .gap_2()
            .pr_1()
            .overflow_y_scroll()
            .child(ui::label("Devices", cx))
            .children(rows)
            .child(
                Button::new("pair-side")
                    .outline()
                    .icon(icon("plus"))
                    .label("Pair a device")
                    .shad_md()
                    .flex_none()
                    .h_12()
                    .rounded_2xl()
                    .border_dashed()
                    .text_color(muted(cx))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_pair(window, cx))),
            )
            .when(s.peers.iter().any(|p| p.online), |d| d.child(div().px_1().text_xs().text_color(muted(cx)).child("Drop files on a device to send them.")))
            .children(self.streams_bar(s, cx))
            .children(self.second_bar(s, cx))
    }

    /// A device is this PC's second screen.
    fn second_bar(&self, s: &Store, cx: &Context<Self>) -> Option<Div> {
        let name = s.peer(s.second.as_ref()?).map_or("A device".to_string(), |p| p.name.clone());
        let theme = cx.theme();
        Some(
            v_flex()
                .gap_2()
                .p_3()
                .rounded_xl()
                .border_1()
                .border_color(theme.primary.opacity(0.4))
                .bg(theme.accent.opacity(0.4))
                .tw_sm()
                .child(h_flex().gap_2().child(icon("monitor-smartphone").size_4().flex_none()).child(div().min_w_0().flex_1().child(format!("{name} is this PC's second screen."))))
                .child(Button::new("stop-second").outline().label("Stop").shad_sm().px_3().self_end().on_click(|_, _, _| {
                    let _ = shell::call("second_screen_stop", json!({}));
                })),
        )
    }

    /// A phone playing this PC's sound, or its mic playing here.
    fn streams_bar(&self, s: &Store, cx: &Context<Self>) -> Option<Div> {
        if s.listen.is_none() && s.mic.is_none() {
            return None;
        }
        let name = |id: &str| s.peer(id).map_or("A phone".to_string(), |p| p.name.clone());
        let theme = cx.theme();
        Some(
            v_flex()
                .gap_2()
                .p_3()
                .rounded_xl()
                .border_1()
                .border_color(theme.primary.opacity(0.4))
                .bg(theme.accent.opacity(0.4))
                .tw_sm()
                .when_some(s.listen.clone(), |d, id| {
                    d.child(h_flex().gap_2().child(icon("volume-2").size_4().flex_none()).child(div().min_w_0().flex_1().child(format!("{} is playing this PC's sound.", name(&id)))))
                })
                .when_some(s.mic.clone(), |d, id| {
                    d.child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(icon("mic").size_4().flex_none())
                            .child(div().child(format!("{}'s mic plays on", name(&id))))
                            // The sidebar is too narrow for both: the Tauri page shows the list on a line of its own.
                            .child(div().w_full().child(dialogs::mic_out_select("bar", true, s, self.store.clone()))),
                    )
                })
                .child(Button::new("stop-streams").outline().label("Stop").shad_sm().px_3().self_end().on_click(|_, _, _| {
                    let _ = shell::call("stop_streams", json!({}));
                })),
        )
    }

    // ------------------------------------------------------------------ the device panel

    fn tiles(&self, p: &Peer, s: &Store) -> Vec<Tile> {
        let n = s.unread.get(&p.id).copied().unwrap_or(0) as usize;
        let w = s.waiting_from(&p.id);
        let (id, id2) = (p.id.clone(), p.id.clone());
        let mut tiles = vec![
            Tile {
                label: "Files",
                sub: if w > 0 { format!("{w} waiting") } else { "Send and history".into() },
                icon: "files",
                badge: w,
                offline: true,
                act: Rc::new(move |this, _, cx| {
                    this.store.update(cx, |s, cx| {
                        s.selected = Some(id.clone());
                        s.panel = Panel::Files;
                        cx.notify();
                    })
                }),
            },
            Tile {
                label: "Chat",
                sub: if n > 0 { format!("{n} new") } else { "Messages".into() },
                icon: "message-square",
                badge: n,
                offline: true,
                act: Rc::new(move |this, _, cx| this.store.update(cx, |s, cx| s.open_peer(&id2, true, cx))),
            },
        ];
        // Not in the Store copy: it needs a driver, which the Store doesn't allow (shell's second.rs).
        let second = (!crate::sys::packaged()).then(|| {
            let id = p.id.clone();
            let on = s.second.as_deref() == Some(p.id.as_str());
            Tile {
                label: "Second screen",
                sub: if on { "On now. Click to stop".into() } else { "More room for this PC's windows".into() },
                icon: "monitor-smartphone",
                badge: 0,
                offline: false,
                act: Rc::new(move |this, _, cx| this.store.update(cx, |s, cx| s.second_screen(&id, cx))),
            }
        });
        if !p.phone() {
            if p.platform == "windows" {
                let (id, name) = (p.id.clone(), p.name.clone());
                tiles.push(Tile {
                    label: "Control",
                    sub: "Use its screen from here".into(),
                    icon: "screen-share",
                    badge: 0,
                    offline: false,
                    act: Rc::new(move |this, window, cx| this.open_screen(id.clone(), name.clone(), window, cx)),
                });
                tiles.extend(second);
                let (id, name) = (p.id.clone(), p.name.clone());
                tiles.push(Tile {
                    label: "Be its screen",
                    sub: "This PC as its second screen".into(),
                    icon: "monitor-down",
                    badge: 0,
                    offline: false,
                    act: Rc::new(move |this, _, cx| this.store.update(cx, |s, cx| s.fire("second_screen_view", json!({"peer": id, "name": name}), cx))),
                });
            }
            return tiles; // PC and PC
        }
        let count = s.notifs.iter().filter(|x| x.peer == p.id).count();
        let (a, b, c, d) = (p.id.clone(), p.id.clone(), p.id.clone(), p.clone());
        let tile = |label, sub: &str, icon, act: Act| Tile { label, sub: sub.into(), icon, badge: 0, offline: false, act };
        tiles.extend([
            tile("Photos", "Browse by album", "image", Rc::new(move |this, window, cx| {
                let dl = cx.new(|cx| dialogs::PhotosDlg::new(a.clone(), cx));
                this.open(Dlg::Photos(dl), window, cx);
            })),
            tile("Media", "Play, skip, volume", "music", Rc::new(move |this, window, cx| {
                let dl = cx.new(|cx| dialogs::MediaDlg::new(b.clone(), cx));
                this.open(Dlg::Media(dl), window, cx);
            })),
            Tile {
                label: "Notifications",
                sub: if count > 0 { format!("{count} below") } else { "Codes copied for you".into() },
                icon: "bell",
                badge: 0,
                offline: false,
                act: Rc::new(move |this, _, cx| {
                    if count > 0 {
                        this.panel_scroll.scroll_to_item(2);
                        cx.notify();
                    } else {
                        this.store.update(cx, |s, cx| s.toast(Toast::info("On the phone, open this PC in Bun Connect and turn on “Show this phone's notifications on it”."), cx));
                    }
                }),
            },
            tile("Camera", "Start it on the phone", "camera", Rc::new(|this, _, cx| {
                this.store.update(cx, |s, cx| s.toast(Toast::info("On the phone, open this PC and tap Camera. It shows here full-window."), cx));
            })),
        ]);
        tiles.extend(second);
        tiles.extend([
            tile("Phone mic", "Choose where it plays", "mic", Rc::new(|this, window, cx| {
                this.store.update(cx, |s, cx| s.load_outputs(cx));
                this.open(Dlg::MicOut, window, cx);
            })),
            tile("Ring", "Find the phone", "bell-ring", Rc::new(move |this, _, cx| this.store.update(cx, |s, cx| s.ring(&d, cx)))),
            tile("Quick actions", "Flashlight, volume", "sliders-horizontal", Rc::new(move |this, window, cx| {
                let dl = cx.new(|cx| dialogs::QuickDlg::new(c.clone(), cx));
                this.open(Dlg::Quick(dl), window, cx);
            })),
        ]);
        tiles
    }

    /// One device (DeviceView in the Tauri page): its name and Send, its features as tiles, and
    /// its settings, as the panel's rows (the Notifications tile scrolls to the third).
    /// `cols`: tiles across, as the Tauri page's grid fits them.
    fn device_view(&self, p: &Peer, s: &Store, cols: u16, cx: &Context<Self>) -> Vec<AnyElement> {
        let st = s.status.get(&p.id);
        let theme = cx.theme();
        let (bg, hover) = (theme.background, theme.muted.opacity(0.5));
        let tiles = self.tiles(p, s).into_iter().map(|t| {
            let enabled = p.online || t.offline;
            let act = t.act.clone();
            v_flex()
                .id(SharedString::from(format!("tile-{}", t.label)))
                .relative()
                .min_h_24()
                .items_start()
                .gap_2()
                .p_3()
                .rounded_2xl()
                .border_1()
                .border_color(theme.border)
                .bg(bg)
                .when(enabled, |d| d.cursor_pointer().hover(move |st| st.bg(hover)).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| act(this, window, cx))))
                .when(!enabled, |d| d.opacity(0.45))
                .child(div().size_9().flex().items_center().justify_center().rounded(px(10.)).bg(theme.muted).child(icon(t.icon).size(px(18.))))
                .child(
                    v_flex()
                        .min_w_0()
                        .child(div().text_sm().line_height(rems(1.25)).font_semibold().child(t.label))
                        .child(div().text_xs().line_height(px(15.)).text_color(muted(cx)).child(t.sub)),
                )
                .children(ui::badge(t.badge, cx).map(|b| b.absolute().top_2p5().right_2p5()))
        });
        let (id1, id2) = (p.id.clone(), p.id.clone());
        vec![
                h_flex()
                    .flex_wrap()
                    .gap_3p5()
                    .child(ui::device_icon_box(&p.platform, p.online, 56., cx).rounded_2xl())
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_40()
                            .child(div().text_2xl().line_height(rems(2.)).font_semibold().truncate().child(p.name.clone()))
                            .child(ui::status(p, None, true, cx))
                            .children(st.filter(|_| p.online && p.phone()).map(|st| ui::phone_status_line(st, cx))),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(Button::new("send-files").primary().icon(icon("arrow-up-from-line")).label("Send files").shad_lg().off(!p.online, Look::Primary, cx).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_send(&id1, false, cx))))
                            .child(Button::new("send-folder").outline().icon(icon("folder-up")).label("Send folder").shad_lg().off(!p.online, Look::Outline, cx).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_send(&id2, true, cx)))),
                    )
                    .into_any_element(),
            v_flex().gap_2().child(ui::label(if p.phone() { "Use the phone" } else { "Features" }, cx)).child(div().grid().grid_cols(cols).gap_3().children(tiles)).into_any_element(),
            if p.phone() { self.notifs(p, s, cx).into_any_element() } else { div().into_any_element() },
            self.device_settings(p, s, cx).into_any_element(),
        ]
    }

    /// The device's settings: a list of switches, then Remove device.
    fn device_settings(&self, p: &Peer, s: &Store, cx: &Context<Self>) -> Div {
        const PERMS: [(&str, &str); 5] = [
            ("control", "Control this PC (mouse, keyboard, media, links, sound, mic, camera, screen)"),
            ("display", "Be this PC's second screen"),
            ("files", "Browse and download files on this PC"),
            ("print", "Print on this PC's printers"),
            ("clipboard", "Share clipboard (what you copy here goes there)"),
        ];
        let st = self.store.clone();
        let id = p.id.clone();
        let (s1, i1) = (st.clone(), id.clone());
        let mut rows = vec![ui::switch_row("auto-accept", "Accept files without asking", None, p.auto_accept, move |on, _, cx| s1.update(cx, |s, cx| s.fire("set_auto_accept", json!({"id": i1, "on": *on}), cx)), cx)];
        rows.extend(PERMS.iter().filter(|(what, _)| *what != "display" || !crate::sys::packaged()).map(|(what, label)| {
            let (st, id, what) = (st.clone(), id.clone(), what.to_string());
            let on = p.allow.contains(&what);
            ui::switch_row(SharedString::from(format!("perm-{what}")), *label, None, on, move |on, _, cx| st.update(cx, |s, cx| s.set_perm(&id, &what, *on, cx)), cx)
        }));
        if p.phone() {
            let (s2, i2, s3, i3) = (st.clone(), id.clone(), st.clone(), id.clone());
            rows.push(ui::switch_row(
                "backup",
                "Back up new photos to this PC",
                Some("Photos and videos taken from now on, every 10 minutes while connected. Saved to its folder.".into()),
                s.prefs.backup.contains_key(&p.id),
                move |on, _, cx| s2.update(cx, |s, cx| s.set_backup(&i2, *on, cx)),
                cx,
            ));
            rows.push(ui::switch_row(
                "lock-leave",
                "Lock this PC when the phone leaves",
                Some("After it's been disconnected for 30 seconds.".into()),
                s.lock_leave.get(&p.id).copied().unwrap_or(false),
                move |on, _, cx| s3.update(cx, |s, cx| s.set_lock_leave(&i3, *on, cx)),
                cx,
            ));
        }
        let border = cx.theme().border;
        let (name, id) = (p.name.clone(), p.id.clone());
        let forget = h_flex()
            .id("forget")
            .min_h(px(52.))
            .px_4()
            .border_t_1()
            .border_color(border)
            .text_sm()
            .font_medium()
            .text_color(ui::red_text(cx))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                let id = id.clone();
                let forget: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| crate::store(cx).update(cx, |s, cx| s.fire("forget", json!({"id": id}), cx)));
                this.confirm("Remove device", format!("Remove {name}? You will need to pair it again to reconnect."), vec![("Remove".into(), true, forget)], window, cx);
            }))
            .child("Remove device");
        v_flex().gap_2().child(ui::label("Settings", cx)).child(
            v_flex()
                .rounded_2xl()
                .border_1()
                .border_color(border)
                .bg(ui::card_bg(cx))
                .children(rows.into_iter().enumerate().map(|(i, r)| r.min_h(px(56.)).px_4().py_2().when(i > 0, |d| d.border_t_1().border_color(border))))
                .child(forget),
        )
    }

    /// The phone's notifications, by day (Notifs in the Tauri page): reply, copied codes, and per
    /// app no pop-ups or hidden.
    fn notifs(&self, p: &Peer, s: &Store, cx: &Context<Self>) -> Div {
        let list: Vec<_> = s.notifs.iter().filter(|n| n.peer == p.id).collect();
        if list.is_empty() && s.modes.is_empty() {
            // Out of the flow, so the column's gap doesn't open around nothing.
            return div().absolute();
        }
        let app_name = |pkg: &str| list.iter().find(|n| n.pkg == pkg).map(|n| n.app.clone()).unwrap_or_else(|| pkg.rsplit('.').next().unwrap_or(pkg).to_string());
        let theme = cx.theme();
        let (border, mfg) = (theme.border, muted(cx));
        let st = self.store.clone();
        let id = p.id.clone();
        let header = h_flex()
            .px_6()
            .gap_2()
            .justify_between()
            .child(div().font_semibold().line_height(rems(1.)).child("Phone notifications"))
            .when(!list.is_empty(), |d| {
                let (st, id) = (st.clone(), id.clone());
                d.child(Button::new("notifs-clear").ghost().label("Clear").shad_sm().px_3().on_click(move |_, _, cx| {
                    st.update(cx, |s, cx| {
                        let l = s.notifs.iter().filter(|n| n.peer != id).cloned().collect();
                        s.set_notifs(l);
                        cx.notify();
                    })
                }))
            });
        let mut body = v_flex().px_6().gap_2();
        let mut day = String::new();
        for (i, n) in list.iter().enumerate() {
            let d = ui::day_label(n.when);
            if d != day {
                body = body.child(div().px_1().tw_xs().font_medium().text_color(mfg).child(d.clone()));
                day = d;
            }
            let silent = s.modes.get(&n.pkg).is_some_and(|m| m == "silent");
            let (st1, st2, st3, pkg1, pkg2, key) = (st.clone(), st.clone(), st.clone(), n.pkg.clone(), n.pkg.clone(), n.key.clone());
            let text = v_flex()
                .flex_1()
                .min_w_0()
                .child(div().tw_xs().text_color(mfg).child(format!("{} · {}", n.app, ui::clock(n.when))))
                .when(!n.title.is_empty(), |d| d.child(div().tw_base().font_medium().truncate().child(n.title.clone())))
                .child(div().tw_sm().child(n.text.clone()))
                .when_some(n.code.clone(), |d, code| {
                    d.child(
                        h_flex()
                            .mt_1()
                            .flex_wrap()
                            .gap_1()
                            .tw_xs()
                            .child("Code")
                            .child(div().my(px(-2.)).px_1p5().py_0p5().rounded_sm().bg(theme.primary.opacity(0.1)).font_family("Consolas").font_semibold().child(code))
                            .child("copied (cleared from the clipboard after 2 minutes)"),
                    )
                });
            let tip = if silent { format!("Show pop-ups from {}", n.app) } else { format!("No pop-ups from {}", n.app) };
            let row = h_flex()
                .items_start()
                .gap_1()
                .child(text)
                .child(
                    Button::new(("silent", i))
                        .with_variant(if silent { ButtonVariant::Secondary } else { ButtonVariant::Ghost })
                        .icon(icon("bell-off"))
                        .shad_icon_sm()
                        .tooltip(tip)
                        .on_click(move |_, _, cx| st1.update(cx, |s, cx| s.set_notif_mode(&pkg1, if silent { "show" } else { "silent" }, cx))),
                )
                .child(Button::new(("hide", i)).ghost().icon(icon("eye-off")).shad_icon_sm().tooltip(format!("Hide {}", n.app)).on_click(move |_, _, cx| st2.update(cx, |s, cx| s.set_notif_mode(&pkg2, "hide", cx))))
                .child(Button::new(("dismiss", i)).ghost().icon(icon("x")).shad_icon_sm().accessibility_label("Dismiss").on_click(move |_, _, cx| {
                    st3.update(cx, |s, cx| {
                        let l = s.notifs.iter().filter(|x| x.key != key).cloned().collect();
                        s.set_notifs(l);
                        cx.notify();
                    })
                }));
            let reply = self.replies.get(&n.key).filter(|_| n.reply).map(|input| {
                let (input, key, peer) = (input.clone(), n.key.clone(), n.peer.clone());
                let empty = !self.reply_full.contains(&key);
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&input).px_3()))
                    .child(
                        Button::new(("reply-send", i))
                            .primary()
                            .icon(icon("send"))
                            .shad_icon_sm()
                            .accessibility_label("Send reply")
                            .off(empty, Look::Primary, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.send_reply(&input, &key, &peer, window, cx))),
                    )
            });
            body = body.child(v_flex().gap_2().p_3().rounded_xl().border_1().border_color(border).child(row).children(reply));
        }
        if !s.modes.is_empty() {
            let (fg, bg) = (theme.foreground, theme.background);
            let chips = s.modes.iter().map(|(pkg, mode)| {
                let (st, pkg2) = (st.clone(), pkg.clone());
                h_flex()
                    .gap_1()
                    .py_0p5()
                    .pr_1()
                    .pl_2p5()
                    .rounded_full()
                    .bg(theme.muted)
                    .text_color(fg)
                    .child(format!("{}: {}", app_name(pkg), if mode == "silent" { "no pop-ups" } else { "hidden" }))
                    .child(
                        div()
                            .id(SharedString::from(format!("show-{pkg}")))
                            .p_0p5()
                            .rounded_full()
                            .hover(move |s| s.bg(bg))
                            .on_click(move |_, _, cx| st.update(cx, |s, cx| s.set_notif_mode(&pkg2, "show", cx)))
                            .child(icon("x").size_3p5()),
                    )
            });
            body = body.child(h_flex().flex_wrap().gap_1p5().pt_1().tw_xs().text_color(mfg).children(chips));
        }
        // The Tauri page's Card: py-6, gap-6, a light shadow.
        ui::card(cx).gap_6().p_0().py_6().shadow_sm().child(header).child(body)
    }

    /// Send what's typed in a notification's reply box.
    fn send_reply(&mut self, input: &Entity<InputState>, key: &str, peer: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        input.update(cx, |s, cx| s.set_value("", window, cx));
        self.reply_full.remove(key);
        cx.notify();
        let (st, key, peer) = (self.store.clone(), key.to_string(), peer.to_string());
        cx.spawn(async move |_, cx| {
            let r = shell::call("ext_request", json!({"peer": peer, "v": {"op": "notif_reply", "key": key, "text": text}})).await;
            cx.update(|cx| {
                st.update(cx, |s, cx| match r {
                    Ok(_) => {
                        s.toast(Toast::ok("Reply sent"), cx);
                        let l = s.notifs.iter().filter(|n| n.key != key).cloned().collect();
                        s.set_notifs(l);
                        cx.notify();
                    }
                    Err(e) => s.toast(Toast::err(e), cx),
                })
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ files

    /// The device's Files (FilesView in the Tauri page, under the back button the page puts over it).
    fn files_view(&self, p: &Peer, s: &Store, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let (border, card, mfg) = (theme.border, ui::card_bg(cx), muted(cx));
        let offers: Vec<&Transfer> = s.transfers.iter().filter(|t| t.peer == p.id && t.incoming && t.state == "offered").collect();
        let active: Vec<&Transfer> = s.transfers.iter().filter(|t| t.peer == p.id && !(t.incoming && t.state == "offered")).collect();
        let hist: Vec<&HistoryItem> = s
            .history
            .iter()
            .filter(|h| h.peer == p.id && (self.filter == 0 || (self.filter == 1) == h.incoming))
            .collect();
        let any_hist = s.history.iter().any(|h| h.peer == p.id);
        let (id1, id2) = (p.id.clone(), p.id.clone());
        let dir = s.info.as_ref().map(|i| i.download_dir.clone()).unwrap_or_default();
        let back = Button::new("back")
            .ghost()
            .child(icon("chevron-left").size_5())
            .child(p.name.clone())
            .accessibility_label(p.name.clone())
            .shad_md()
            .h_10()
            .ml(px(-12.))
            .self_start()
            .text_color(mfg)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.panel = Panel::Device;
                    cx.notify();
                })
            }));
        let send = v_flex()
            .gap_3()
            .p_4()
            .rounded_2xl()
            .border_1()
            .border_color(border)
            .bg(card)
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("send-files")
                            .primary()
                            .icon(icon("arrow-up-from-line"))
                            .label("Send files")
                            .shad_lg()
                            .h_12()
                            .flex_1()
                            .rounded_2xl()
                            .off(!p.online, Look::Primary, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_send(&id1, false, cx))),
                    )
                    .child(
                        Button::new("send-folder")
                            .outline()
                            .icon(icon("folder-up"))
                            .label("Send folder")
                            .shad_lg()
                            .h_12()
                            .flex_1()
                            .rounded_2xl()
                            .off(!p.online, Look::Outline, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_send(&id2, true, cx))),
                    ),
            )
            .child(div().tw_xs().text_color(mfg).child(if p.online { "Or drop files and folders on this window.".to_string() } else { format!("{} is offline.", p.name) }));
        let waiting = (!offers.is_empty()).then(|| {
            v_flex().gap_2().child(ui::label("Waiting for you", cx)).children(offers.iter().map(|t| {
                let (st1, st2, peer1, peer2, job) = (self.store.clone(), self.store.clone(), t.peer.clone(), t.peer.clone(), t.job);
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .p(px(14.))
                    .rounded_2xl()
                    .border_1()
                    .border_color(theme.primary.opacity(0.4))
                    .bg(card)
                    .child(icon("inbox").size_5().flex_none().text_color(mfg))
                    .child(
                        v_flex()
                            .min_w_40()
                            .flex_1()
                            .child(div().tw_sm().font_medium().truncate().child(t.label.clone()))
                            .child(div().tw_xs().text_color(mfg).child(format!("From {} · {} · {}", t.peer_name, ui::plural(t.count as usize, "file"), ui::fmt_bytes(t.total)))),
                    )
                    .child(
                        h_flex()
                            .ml_auto()
                            .gap_2()
                            .child(Button::new(("decline", job as usize)).outline().label("Decline").shad_md().px_4().on_click(move |_, _, cx| st1.update(cx, |s, cx| s.answer(&peer1, job, false, false, cx))))
                            .child(Button::new(("accept", job as usize)).primary().label("Accept").shad_md().px_4().on_click(move |_, _, cx| st2.update(cx, |s, cx| s.answer(&peer2, job, true, false, cx)))),
                    )
            }))
        });
        let moving = (!active.is_empty()).then(|| v_flex().gap_2().child(ui::label("In progress", cx)).children(active.iter().map(|t| transfer_row(t, cx))));
        // History: a filter, then the days, each a card of rows.
        let mut h = v_flex().gap_2().child(ui::label("History", cx).when(any_hist, |d| {
            let id = p.id.clone();
            d.child(Button::new("clear-history").ghost().icon(icon("trash")).label("Clear history").shad_sm().on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                let id = id.clone();
                let clear: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
                    crate::store(cx).update(cx, |s, cx| {
                        let l = s.history.iter().filter(|h| h.peer != id).cloned().collect();
                        s.set_history(l);
                        cx.notify();
                    })
                });
                this.confirm("Clear history", "Clear the file history on this device? The files themselves stay where they are.".into(), vec![("Clear".into(), true, clear)], window, cx);
            })))
        }));
        if any_hist {
            let tabs = ["All", "Received", "Sent"].into_iter().enumerate().map(|(i, l)| {
                let on = self.filter == i as u8;
                div()
                    .id(("filter", i))
                    .flex_1()
                    .h_9()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_xl()
                    .font_medium()
                    .text_color(if on { theme.foreground } else { mfg })
                    .when(on, |d| d.bg(theme.background).shadow_sm())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.filter = i as u8;
                        cx.notify();
                    }))
                    .child(l)
            });
            h = h.child(h_flex().w_full().max_w_96().gap_1().p_1().rounded_2xl().bg(theme.muted).tw_sm().children(tabs));
        }
        if hist.is_empty() {
            let text = if any_hist { "Nothing here yet." } else { "Files you send and receive show up here." };
            h = h.child(div().px_4().py_8().rounded_2xl().border_1().border_dashed().border_color(border).text_center().tw_sm().text_color(mfg).child(text));
        }
        let mut days: Vec<(String, Vec<(usize, &HistoryItem)>)> = Vec::new();
        for (i, it) in hist.iter().enumerate() {
            let d = ui::day_label(it.at);
            match days.last_mut() {
                Some((day, items)) if *day == d => items.push((i, *it)),
                _ => days.push((d, vec![(i, *it)])),
            }
        }
        for (day, items) in days {
            let n = items.len();
            let rows = items.into_iter().enumerate().map(|(j, (i, it))| {
                self.history_row(i, it, cx).when(j > 0, |d| d.border_t_1().border_color(border)).when(j == 0, |d| d.rounded_t_2xl()).when(j + 1 == n, |d| d.rounded_b_2xl())
            });
            h = h.child(
                v_flex()
                    .gap_1p5()
                    .child(div().mt_1().px_1().tw_xs().font_medium().text_color(mfg).child(day))
                    .child(v_flex().rounded_2xl().border_1().border_color(border).bg(card).children(rows)),
            );
        }
        let name = p.name.clone();
        let footer = h_flex()
            .flex_wrap()
            .gap_2()
            .tw_xs()
            .text_color(mfg)
            .child(
                div()
                    .id("saved-in")
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .tooltip({
                        let dir = dir.clone();
                        move |window, cx| Tooltip::new(dir.clone()).build(window, cx)
                    })
                    .child(format!("Files from {} are saved in {dir} › {}", p.name, p.name)),
            )
            // An outline button takes the footer's gray, as in the Tauri page.
            .child(Button::new("open-folder").outline().icon(icon("folder-open")).label("Open folder").shad_sm().text_color(mfg).on_click(move |_, _, _| {
                let _ = shell::call("open_downloads", json!({"device": name}));
            }));
        v_flex().gap_4().child(back).child(
            v_flex()
                .gap_6()
                .child(div().text_xl().line_height(rems(1.75)).font_semibold().child(format!("Files with {}", p.name)))
                .child(send)
                .children(waiting)
                .children(moving)
                .child(h)
                .child(footer),
        )
    }

    /// A history row: what, with whom, when. A click shows the file, a drag takes it out.
    fn history_row(&self, i: usize, h: &HistoryItem, cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let (hover, mfg) = (theme.muted.opacity(0.4), muted(cx));
        let bad = match h.state.as_str() {
            "failed" => Some("Failed"),
            "declined" => Some("Declined"),
            "cancelled" => Some("Cancelled"),
            _ => None,
        };
        let pre = bad.map_or(String::new(), |b| match &h.error {
            Some(e) if h.state == "failed" => format!("{b}: {e} · "),
            _ => format!("{b} · "),
        });
        let line = format!("{pre}{} {} · {} · {}", if h.incoming { "From" } else { "To" }, h.peer_name, ui::plural(h.count as usize, "file"), ui::fmt_bytes(h.total));
        let line = StyledText::new(line).with_highlights((!pre.is_empty()).then(|| (0..pre.len(), HighlightStyle::from(ui::red_text(cx)))));
        let done = h.state == "done";
        // Only a finished transfer opens: its file, or (older history) the device's folder.
        let open = match (&h.path, done) {
            (Some(p), true) => Some(("show_file", json!({"path": p}))),
            (None, true) if h.incoming => Some(("open_downloads", json!({"device": h.peer_name}))),
            _ => None,
        };
        let drag = h.path.clone().filter(|_| done);
        let files: Vec<String> = if h.incoming && done { h.path.clone().into_iter().collect() } else { vec![] };
        let job = h.job;
        let group = SharedString::from(format!("hist-{i}"));
        h_flex()
            .id(("hist", i))
            .group(group.clone())
            .hover(move |st| st.bg(hover))
            .child(
                h_flex()
                    .id(("hist-open", i))
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .py_3()
                    .pl(px(14.))
                    .when_some(open, |d, (cmd, arg)| {
                        d.tooltip(|window, cx| Tooltip::new("Show in folder").build(window, cx)).on_click(move |_, _, _| {
                            let _ = shell::call(cmd, arg.clone());
                        })
                    })
                    .when_some(drag, |d, p| {
                        d.on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, _, _| this.press = Some((e.position, p.clone()))))
                            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.press = None))
                            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                                let Some((at, path)) = this.press.clone() else { return };
                                if e.pressed_button != Some(MouseButton::Left) {
                                    this.press = None;
                                    return;
                                }
                                let (dx, dy) = (e.position.x - at.x, e.position.y - at.y);
                                if dx.abs() + dy.abs() > px(5.) {
                                    this.press = None;
                                    drag_out(path, cx);
                                }
                            }))
                    })
                    .child(
                        div()
                            .size_9()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_2xl()
                            .bg(theme.muted)
                            .when(bad.is_some(), |d| d.text_color(mfg))
                            .child(icon(if h.incoming { "arrow-down-to-line" } else { "arrow-up-from-line" }).size_4()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().tw_sm().font_medium().truncate().child(h.label.clone()))
                            .child(div().tw_xs().text_color(mfg).truncate().child(line)),
                    )
                    .child(div().flex_none().tw_xs().text_color(mfg).child(ui::clock(h.at))),
            )
            .child(
                div().flex_none().mx_1p5().opacity(0.).group_hover(group, |s| s.opacity(1.)).child(
                    Button::new(("hist-del", i)).ghost().icon(icon("trash")).shad_icon_sm().tooltip("Delete").on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        let on_list: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
                            crate::store(cx).update(cx, |s, cx| {
                                let l = s.history.iter().filter(|h| h.job != job).cloned().collect();
                                s.set_history(l);
                                cx.notify();
                            })
                        });
                        this.ask_delete("entry", "history", files.clone(), on_list, window, cx);
                    })),
                ),
            )
    }

    // ------------------------------------------------------------------ chat

    /// The conversation (Conversation in the Tauri page): messages by day, and the message box.
    fn chat_view(&self, p: &Peer, s: &Store, cx: &Context<Self>) -> Div {
        let msgs = s.chats.get(&p.id).map(Vec::as_slice).unwrap_or_default();
        let dir = s.info.as_ref().map(|i| PathBuf::from(&i.download_dir).join(&p.name)).unwrap_or_default();
        let theme = cx.theme();
        let (border, mfg) = (theme.border, muted(cx));
        let mut list = v_flex().gap_1p5().px_3().py_4();
        let mut day = String::new();
        for (i, m) in msgs.iter().enumerate() {
            let label = ui::day_label(m.at);
            let new_day = (label != day).then(|| label.clone());
            day = label;
            let me = m.me;
            let col = v_flex()
                .min_w_0()
                .map(|d| if me { d.items_end() } else { d.items_start() })
                .when(m.files.as_ref().is_some_and(|f| !f.is_empty()), |d| d.child(file_card(i, m, &dir, cx)))
                .when(!m.text.is_empty(), |d| {
                    d.child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded_2xl()
                            .tw_sm()
                            .map(|d| if me { d.rounded_br(px(10.)).bg(theme.primary).text_color(theme.primary_foreground) } else { d.rounded_bl(px(10.)).bg(theme.muted) })
                            .child(m.text.clone()),
                    )
                })
                .child(div().mt_0p5().px_1().text_size(px(11.)).line_height(px(16.5)).text_color(mfg).child(ui::clock(m.at)));
            let text = m.text.clone();
            let id = m.id;
            let files: Vec<String> = if me { vec![] } else { m.files.iter().flatten().map(|f| dir.join(f).to_string_lossy().into_owned()).collect() };
            let group = SharedString::from(format!("msg-{i}"));
            // Shown on pointing, under the bubble's corner (the time line's height above the bottom).
            let acts = h_flex()
                .mb_5()
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .when(me, |d| d.flex_row_reverse())
                .when(!text.is_empty(), |d| {
                    d.child(Button::new(("copy", i)).ghost().icon(icon("copy")).shad_icon_sm().tooltip("Copy").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        crate::store(cx).update(cx, |s, cx| s.toast(Toast::ok("Copied"), cx));
                    }))
                })
                .when(id.is_some(), |d| {
                    d.child(Button::new(("del", i)).ghost().icon(icon("trash")).shad_icon_sm().tooltip("Delete").on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let on_list: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| crate::store(cx).update(cx, |s, cx| s.fire("chat_delete", json!({"id": id}), cx)));
                        this.ask_delete("message", "chat", files.clone(), on_list, window, cx);
                    })))
                });
            let row = h_flex().group(group).max_w(relative(0.85)).items_end().gap_1();
            let row = if me { row.self_end().child(acts).child(col) } else { row.self_start().child(col).child(acts) };
            list = list.child(
                v_flex()
                    .when_some(new_day, |d, label| d.child(div().my_2().self_center().px_3().py_0p5().rounded_full().bg(theme.muted).tw_xs().text_color(mfg).child(label)))
                    .child(row),
            );
        }
        let (st, id, name) = (self.store.clone(), p.id.clone(), p.name.clone());
        let online = p.online;
        let id2 = p.id.clone();
        let header = h_flex()
            .gap_2()
            .px_2()
            .py_2p5()
            .border_b_1()
            .border_color(border)
            .child(Button::new("chat-back").ghost().child(icon("chevron-left").size_5()).size_11().accessibility_label("Back").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.panel = Panel::Device;
                    cx.notify();
                })
            })))
            .child(ui::device_icon_box(&p.platform, p.online, 40., cx).rounded_2xl())
            .child(v_flex().flex_1().min_w_0().child(div().tw_base().font_semibold().truncate().child(p.name.clone())).child(ui::status(p, None, false, cx)))
            .when(!msgs.is_empty(), |d| {
                d.child(Button::new("chat-clear").ghost().child(icon("trash").size_5()).size_11().tooltip("Delete this chat").accessibility_label("Delete this chat").on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let id = id.clone();
                    let clear: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| crate::store(cx).update(cx, |s, cx| s.fire("chat_clear", json!({"peer": id}), cx)));
                    this.confirm("Delete chat", format!("Delete this chat with {name}? This only clears it on this device."), vec![("Delete".into(), true, clear)], window, cx);
                })))
            });
        let middle = if msgs.is_empty() {
            div().flex_1().min_h_0().flex().items_center().justify_center().child(div().max_w(px(240.)).text_center().tw_sm().text_color(mfg).child("Say hi. Messages stay on your devices.")).into_any_element()
        } else {
            div().id("chat-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.chat_scroll).child(list).into_any_element()
        };
        let composer = h_flex()
            .items_end()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(border)
            .child(
                Button::new("attach")
                    .ghost()
                    .child(icon("paperclip").size_5())
                    .size_11()
                    .rounded_full()
                    .tooltip("Send files")
                    .accessibility_label("Send files")
                    .off(!online, Look::Ghost, cx)
                    .on_click(move |_, _, cx| {
                        let (st, id) = (st.clone(), id2.clone());
                        cx.spawn(async move |cx| {
                            let paths = ui::pick(cx, false, true).await;
                            cx.update(|cx| st.update(cx, |s, cx| s.attach(&id, paths, cx)));
                        })
                        .detach();
                    }),
            )
            .child({
                let (st, id) = (self.store.clone(), p.id.clone());
                // The Tauri page's textarea: rounded-2xl, the plain border, see-through, px-4 py-2.5.
                div().flex_1().min_w_0().child(
                    Textarea::new(&self.chat)
                        .min_h_11()
                        .rounded_2xl()
                        .border_color(border)
                        .bg(transparent_black())
                        .px(px(6.))
                        .py(px(2.))
                        .on_paste(move |item, _, cx| {
                            online && st.update(cx, |s, cx| s.attach_pasted(&id, item, cx))
                        }),
                )
            })
            .child(
                Button::new("chat-send")
                    .primary()
                    .icon(icon("send"))
                    .size_11()
                    .rounded_full()
                    .accessibility_label("Send")
                    .off(!online || !self.chat_full, Look::Primary, cx)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send_chat(window, cx))),
            );
        v_flex().size_full().child(header).child(middle).child(composer)
    }

    // ------------------------------------------------------------------ dialogs from the core

    /// Pairing, files offered, a permission asked, files picked in Explorer: the first of these.
    fn core_dialog(&self, s: &Store, main_open: bool, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let st = self.store.clone();
        let theme = cx.theme();
        // The Tauri page's dialogs: max-w-lg, buttons of the default size at the end.
        let footer = || h_flex().justify_end().gap_2();
        if let Some(a) = s.pair_asks.first() {
            let (id1, id2, s1, s2) = (a.id.clone(), a.id.clone(), st.clone(), st.clone());
            let answer = move |id: String, accept: bool, st: Entity<Store>, cx: &mut App| {
                st.update(cx, |s, cx| {
                    s.pair_asks.retain(|x| x.id != id);
                    s.fire("answer_pair", json!({"id": id, "accept": accept}), cx);
                    cx.notify();
                })
            };
            let deny: ui::Close = Rc::new(move |_, cx| answer(id1.clone(), false, s1.clone(), cx));
            let d2 = deny.clone();
            // font-mono text-4xl font-semibold tracking-widest: GPUI has no letter spacing, so a gap.
            let code = h_flex()
                .justify_center()
                .font_family("Consolas")
                .text_size(px(36.))
                .line_height(px(40.))
                .font_semibold()
                .children(a.code.chars().map(|c| div().pr(px(3.6)).child(c.to_string())));
            let body = v_flex().gap_4().child(code).child(
                footer()
                    .child(Button::new("pa-deny").outline().label("Deny").shad_md().px_4().on_click(move |_, w, cx| d2(w, cx)))
                    .child(Button::new("pa-allow").primary().label("Allow").shad_md().px_4().on_click(move |_, _, cx| answer(id2.clone(), true, s2.clone(), cx))),
            );
            return Some(ui::modal("pair-ask", format!("Pair with {}?", a.name), Some(format!("Allow only if {} shows the same code.", a.name)), 512., deny, body, cx));
        }
        let inline = |t: &Transfer| main_open && s.panel == Panel::Files && s.sel().is_some_and(|p| p.id == t.peer);
        if let Some(t) = s.transfers.iter().find(|t| t.incoming && t.state == "offered" && !inline(t)) {
            let (p1, p2, s1, s2, job) = (t.peer.clone(), t.peer.clone(), st.clone(), st.clone(), t.job);
            let always = self.offer_always;
            let decline: ui::Close = Rc::new(move |_, cx| s1.update(cx, |s, cx| s.answer(&p1, job, false, false, cx)));
            let d2 = decline.clone();
            let me = cx.entity().downgrade();
            let body = v_flex()
                .gap_4()
                .child(ui::switch_label("always", format!("Always accept from {}", t.peer_name), always, move |on, _, cx| {
                    let on = *on;
                    let _ = me.update(cx, |this, cx| {
                        this.offer_always = on;
                        cx.notify();
                    });
                }))
                .child(
                    footer()
                        .child(Button::new("of-decline").outline().label("Decline").shad_md().px_4().on_click(move |_, w, cx| d2(w, cx)))
                        .child(Button::new("of-accept").primary().label("Accept").shad_md().px_4().on_click(move |_, _, cx| s2.update(cx, |s, cx| s.answer(&p2, job, true, always, cx)))),
                );
            let desc = format!("{} · {} · {}", t.label, ui::plural(t.count as usize, "file"), ui::fmt_bytes(t.total));
            return Some(ui::modal("offer", format!("{} wants to send you files", t.peer_name), Some(desc), 512., decline, body, cx));
        }
        if let Some((peer, what)) = s.asks.first().cloned() {
            let name = s.peer(&peer).map_or("this device".to_string(), |p| p.name.clone());
            let pc = s.peer(&peer).is_some_and(|p| !p.phone());
            let text = match what.as_str() {
                "control" if pc => "control this PC: see and use its screen, mouse, keyboard, media, links, the clipboard and its sound".to_string(),
                "control" => "control this PC: see and use its screen, mouse, keyboard, media, links, the clipboard, its sound, and using the phone's mic and camera".to_string(),
                "display" => "be this PC's second screen: it shows an extra screen for this PC's windows, and you can use them there with touch or a mouse. It doesn't see your own screen".into(),
                "print" => "print on this PC's printers".into(),
                "clipboard" => "share clipboards with this device. Turn on “Share clipboard” for it on both devices".into(),
                "files" => "browse and download files on this PC".into(),
                w => w.to_string(),
            };
            let (s1, s2, peer2, what2) = (st.clone(), st.clone(), peer.clone(), what.clone());
            let not_now: ui::Close = Rc::new(move |_, cx| {
                s1.update(cx, |s, cx| {
                    s.asks.remove(0);
                    cx.notify();
                })
            });
            let n2 = not_now.clone();
            let body = footer()
                .child(Button::new("ask-no").outline().label("Not now").shad_md().px_4().on_click(move |_, w, cx| n2(w, cx)))
                .child(Button::new("ask-yes").primary().label("Allow").shad_md().px_4().on_click(move |_, _, cx| {
                    s2.update(cx, |s, cx| {
                        s.asks.remove(0);
                        s.set_perm(&peer2, &what2, true, cx);
                        cx.notify();
                    })
                }));
            return Some(ui::modal("ask", format!("Allow {name}?"), Some(format!("It wants to {text}. You can change this later under the device.")), 512., not_now, body, cx));
        }
        if let Some(peer) = s.second_asks.first().cloned() {
            let name = s.peer(&peer).map_or("the other PC".to_string(), |p| p.name.clone());
            let (s1, s2, name2) = (st.clone(), st.clone(), name.clone());
            let not_now: ui::Close = Rc::new(move |_, cx| {
                s1.update(cx, |s, cx| {
                    s.second_asks.remove(0);
                    cx.notify();
                })
            });
            let n2 = not_now.clone();
            let body = footer()
                .child(Button::new("sa-no").outline().label("Not now").shad_md().px_4().on_click(move |_, w, cx| n2(w, cx)))
                .child(Button::new("sa-yes").primary().label("Show it").shad_md().px_4().on_click(move |_, _, cx| {
                    s2.update(cx, |s, cx| {
                        s.second_asks.remove(0);
                        s.fire("second_screen_view", json!({"peer": peer, "name": name2}), cx);
                        cx.notify();
                    })
                }));
            let desc = format!("{name} wants to use this PC's screen for its windows. It fills the screen until you press Esc.");
            return Some(ui::modal("ask", format!("Second screen for {name}?"), Some(desc), 512., not_now, body, cx));
        }
        if s.second_setup {
            let s1 = st.clone();
            let close: ui::Close = Rc::new(move |_, cx| {
                s1.update(cx, |s, cx| {
                    s.second_setup = false;
                    cx.notify();
                })
            });
            let (c1, c2) = (close.clone(), close.clone());
            let body = footer()
                .child(Button::new("ss-no").outline().label("Not now").shad_md().px_4().on_click(move |_, w, cx| c1(w, cx)))
                .child(Button::new("ss-get").primary().label("Get the driver").shad_md().px_4().on_click(move |_, w, cx| {
                    cx.open_url(SECOND_SCREEN_PAGE);
                    c2(w, cx);
                }));
            let desc = "Windows needs a small driver to add a screen to this PC. Download it from our website and install it once; Windows asks for an administrator. Then open Second screen again.";
            return Some(ui::modal("second-setup", "Set up the second screen", Some(desc.into()), 512., close, body, cx));
        }
        if !s.send_pick.is_empty() {
            let names: Vec<String> = s.send_pick.iter().map(|p| file_name(p)).collect();
            let desc = if names.len() == 1 {
                names[0].clone()
            } else {
                format!("{} items: {}{}", names.len(), names[..3.min(names.len())].join(", "), if names.len() > 3 { "…" } else { "" })
            };
            let s1 = st.clone();
            let cancel: ui::Close = Rc::new(move |_, cx| {
                s1.update(cx, |s, cx| {
                    s.send_pick.clear();
                    cx.notify();
                })
            });
            let mut body = v_flex().gap_2();
            if s.peers.is_empty() {
                body = body.child(div().tw_sm().text_color(muted(cx)).child("No paired devices yet. Pair one first."));
            }
            let hover = theme.muted.opacity(0.5);
            for (i, p) in s.peers.iter().enumerate() {
                let (st, id) = (st.clone(), p.id.clone());
                body = body.child(
                    h_flex()
                        .id(("pick", i))
                        .min_h(px(56.))
                        .gap_3()
                        .p_3()
                        .rounded_2xl()
                        .border_1()
                        .border_color(theme.border)
                        .when(p.online, |d| {
                            d.hover(move |s| s.bg(hover)).on_click(move |_, _, cx| {
                                st.update(cx, |s, cx| {
                                    let paths = std::mem::take(&mut s.send_pick);
                                    s.send_to(&id, paths, cx);
                                    s.selected = Some(id.clone());
                                    s.panel = Panel::Files;
                                    cx.notify();
                                })
                            })
                        })
                        .when(!p.online, |d| d.opacity(0.5))
                        .child(ui::device_icon_box(&p.platform, p.online, 36., cx).rounded_2xl())
                        .child(v_flex().flex_1().min_w_0().child(div().tw_base().font_medium().truncate().child(p.name.clone())).child(ui::status(p, None, false, cx))),
                );
            }
            return Some(ui::modal("send-pick", "Send to which device?", Some(desc), 512., cancel, body, cx));
        }
        None
    }

    fn user_dialog(&self, s: &Store, cx: &Context<Self>) -> Option<AnyElement> {
        let close = Self::closer(cx);
        Some(match self.dialog.as_ref()? {
            Dlg::Pair(e) => e.clone().into_any_element(),
            Dlg::Settings(e) => e.clone().into_any_element(),
            Dlg::Web(e) => e.clone().into_any_element(),
            Dlg::Media(e) => e.clone().into_any_element(),
            Dlg::Photos(e) => e.clone().into_any_element(),
            Dlg::Quick(e) => e.clone().into_any_element(),
            Dlg::MicOut => ui::modal(
                "micout",
                "Phone mic",
                Some("Start the mic on the phone: open this PC, tap Mic. To use it in Zoom or Teams, install the free VB-Cable, pick \"CABLE Input\" here and \"CABLE Output\" as the microphone in the call.".into()),
                512.,
                close,
                v_flex().gap_1p5().tw_sm().font_medium().child("Plays on").child(dialogs::mic_out_select("dlg", false, s, self.store.clone())),
                cx,
            )
            .into_any_element(),
            Dlg::Confirm(c) => {
                // shadcn's destructive button (dimmer in dark) for the risky choice, outline for the other.
                let (red, dark) = (cx.theme().danger, cx.theme().is_dark());
                let (rest, hover) = if dark { (red.opacity(0.6), red.opacity(0.7)) } else { (red, red.opacity(0.9)) };
                let destructive = ButtonCustomVariant::new(cx).color(red).foreground(white()).hover_foreground(white()).hover(hover).active(hover);
                let buttons = c.buttons.iter().enumerate().map(|(i, (label, danger, f))| {
                    let (f, close) = (f.clone(), close.clone());
                    let b = Button::new(("confirm", i)).label(label.clone()).shad_md().px_4();
                    let b = if *danger { b.custom(destructive.clone()).bg(rest) } else { b.outline() };
                    b.on_click(move |_, w, cx| {
                        close(w, cx);
                        f(cx);
                    })
                });
                let c2 = close.clone();
                let body = h_flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("confirm-cancel").outline().label("Cancel").shad_md().px_4().on_click(move |_, w, cx| c2(w, cx)))
                    .children(buttons);
                ui::modal("confirm", c.title.clone(), Some(c.text.clone()), 512., close, body, cx).into_any_element()
            }
        })
    }

    /// A phone's camera, full window (CamView in the Tauri page); its buttons show on pointing.
    /// `area`: the window's size. The picture's own aspect ratio wins over a size_full here (it ran
    /// off the bottom, uncut at the sides), so it gets its fitted size in pixels, centered (object-contain).
    fn cam_view(&self, s: &Store, area: Size<Pixels>) -> Option<Stateful<Div>> {
        let (_, frame) = s.cam.as_ref()?;
        let st = self.store.clone();
        let f = frame.size(0);
        let (w, h) = (px(f.width.0.max(1) as f32), px(f.height.0.max(1) as f32));
        let k = (area.width / w).min(area.height / h);
        Some(
            div()
                .id("cam")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(black())
                .occlude()
                .group("cam")
                .child(img(frame.clone()).w(w * k).h(h * k))
                .child(
                    h_flex()
                        .absolute()
                        .top_2()
                        .right_2()
                        .gap_2()
                        .opacity(0.)
                        .group_hover("cam", |s| s.opacity(1.))
                        .child(Button::new("cam-full").secondary().icon(icon("maximize")).shad_icon().accessibility_label("Full screen").on_click(|_, w, _| w.toggle_fullscreen()))
                        .child(Button::new("cam-close").secondary().icon(icon("x")).shad_icon().accessibility_label("Close").on_click(move |_, w, cx| {
                            if w.is_fullscreen() {
                                w.toggle_fullscreen();
                            }
                            st.update(cx, |s, cx| s.close_cam(cx))
                        })),
                ),
        )
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Camera frames no longer shown: let go of them.
        for i in self.store.update(cx, |s, _| std::mem::take(&mut s.cam_old)) {
            let _ = window.drop_image(i);
        }
        let (sel, online, panel, len) = {
            let s = self.store.read(cx);
            let p = s.sel();
            (p.map(|p| (p.id.clone(), p.name.clone(), p.phone())), p.is_some_and(|p| p.online), s.panel, p.and_then(|p| s.chats.get(&p.id)).map_or(0, Vec::len))
        };
        if let Some((id, name, phone)) = &sel {
            let ph = if online { format!("Message {name}") } else { format!("{name} is offline") };
            if ph != self.chat_ph {
                self.chat_ph = ph.clone();
                self.chat.update(cx, |s, cx| s.set_placeholder(ph, window, cx));
            }
            if panel == Panel::Chat && (self.chat_seen.0 != *id || self.chat_seen.1 != len) {
                self.chat_seen = (id.clone(), len);
                let h = self.chat_scroll.clone();
                window.on_next_frame(move |window, _| {
                    h.scroll_to_bottom();
                    window.refresh();
                });
            }
            if *phone {
                let id = id.clone();
                self.store.update(cx, |s, cx| s.ensure_lock_leave(&id, cx));
                // A reply box for each notification that takes one.
                let keys: Vec<(String, String)> = self.store.read(cx).notifs.iter().filter(|n| n.reply && n.peer == id).map(|n| (n.key.clone(), n.peer.clone())).collect();
                self.replies.retain(|k, _| keys.iter().any(|(x, _)| x == k));
                let replies = &self.replies;
                self.reply_full.retain(|k| replies.contains_key(k));
                for (key, peer) in keys {
                    if self.replies.contains_key(&key) {
                        continue;
                    }
                    let input = cx.new(|cx| InputState::new(window, cx).placeholder("Reply"));
                    let k = key.clone();
                    cx.subscribe_in(&input, window, move |this, input, e: &InputEvent, window, cx| match e {
                        InputEvent::PressEnter { .. } => this.send_reply(input, &k, &peer, window, cx),
                        InputEvent::Change => {
                            let full = !input.read(cx).value().trim().is_empty();
                            if full != this.reply_full.contains(&k) {
                                if full {
                                    this.reply_full.insert(k.clone());
                                } else {
                                    this.reply_full.remove(&k);
                                }
                                cx.notify();
                            }
                        }
                        _ => {}
                    })
                    .detach();
                    self.replies.insert(key, input);
                }
            }
        }
        let main_open = true;
        let maximized = window.is_maximized();
        // The Tauri page's layout: max-w-6xl, px-6 py-5, a sidebar of 240 (288 from 1024 wide), gap-5.
        let vw = window.viewport_size().width.as_f32();
        let wide = vw >= 1024.;
        let card_w = vw.min(1152.) - 48. - if wide { 288. } else { 240. } - 20. - 2. - 48.;
        let cols = (((card_w + 12.) / 162.).floor() as u16).max(1);
        let s = self.store.read(cx);
        let theme = cx.theme();
        let content: AnyElement = match s.sel() {
            None => v_flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_12()
                .rounded_2xl()
                .border_1()
                .border_dashed()
                .border_color(theme.border)
                .child(img(ui::logo(theme.is_dark())).h(px(56.)).w(px(70.)).opacity(0.6))
                .child(div().max_w_80().text_center().text_sm().text_color(muted(cx)).child("No devices yet. Pair your phone or another PC on the same Wi-Fi."))
                .child(Button::new("pair-empty").primary().icon(icon("plus")).label("Pair a device").shad_md().on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_pair(window, cx))))
                .into_any_element(),
            Some(p) => {
                let card = div().id("panel").flex_1().min_w_0().h_full().rounded_3xl().border_1().border_color(theme.border).bg(ui::card_bg(cx));
                let card = match s.panel {
                    Panel::Chat => card.overflow_hidden().child(self.chat_view(p, s, cx)),
                    Panel::Files => card.overflow_y_scroll().track_scroll(&self.panel_scroll).p_6().child(self.files_view(p, s, cx)),
                    _ => card.overflow_y_scroll().track_scroll(&self.panel_scroll).p_6().flex().flex_col().gap_5().children(self.device_view(p, s, cols, cx)),
                };
                div().flex().flex_1().min_h_0().gap_5().child(self.sidebar(s, wide, cx)).child(card).into_any_element()
            }
        };
        v_flex()
            .id("main")
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .line_height(relative(1.4))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    this.escape(window, cx);
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.drop_files(None, paths, cx)))
            .child(self.title_bar(s, maximized, cx))
            .child(match &self.screen {
                Some((v, _)) => div().flex_1().min_h_0().child(v.clone()),
                // min_w_0: text measures as one unwrapped line for its minimum width, so without it a long chat
                // message holds this column at 1152 px, past the edges of a narrower window.
                None => div().flex().flex_1().min_h_0().justify_center().child(v_flex().flex_1().min_w_0().min_h_0().max_w(px(1152.)).px_6().pt_5().pb_10().gap_5().child(content)),
            })
            .children(self.user_dialog(s, cx))
            .children(self.core_dialog(s, main_open, cx))
            .children(self.cam_view(s, window.viewport_size()))
    }
}

/// A transfer (TransferRow in the Tauri page): what, with whom, how far, and a way to stop it.
fn transfer_row(t: &Transfer, cx: &App) -> Div {
    let files = format!("{} · {}", ui::plural(t.count as usize, "file"), ui::fmt_bytes(t.total));
    let status = match t.state.as_str() {
        "offered" => "Waiting for you to accept".to_string(),
        "waiting" => format!("Waiting for {} to accept · {files}", t.peer_name),
        "active" => format!("{} of {}{}", ui::fmt_bytes(t.done), ui::fmt_bytes(t.total), if t.speed > 0.0 { format!(" · {}/s", ui::fmt_bytes(t.speed as u64)) } else { String::new() }),
        "done" if t.incoming => format!("Saved · {files}"),
        "done" => format!("Sent · {files}"),
        "declined" => "Declined".into(),
        s => t.error.clone().unwrap_or_else(|| s.to_string()),
    };
    let theme = cx.theme();
    // text-destructive when it failed, Tailwind's green-600 / green-400 when done.
    let color: Hsla = match t.state.as_str() {
        "failed" | "cancelled" => ui::red_text(cx),
        "done" if theme.is_dark() => rgb(0x05df72).into(),
        "done" => rgb(0x00a63e).into(),
        _ => muted(cx),
    };
    let (peer, job) = (t.peer.clone(), t.job);
    let pct = if t.total > 0 { (t.done as f32 * 100.0 / t.total as f32).min(100.0) } else { 100.0 };
    v_flex()
        .gap_2()
        .p(px(14.))
        .rounded_2xl()
        .border_1()
        .border_color(theme.border)
        .bg(ui::card_bg(cx))
        .child(
            h_flex()
                .gap_2()
                .tw_sm()
                .child(icon(if t.incoming { "arrow-down-to-line" } else { "arrow-up-from-line" }).size_4().flex_none().text_color(muted(cx)))
                .child(div().min_w_0().flex_1().font_medium().truncate().child(t.label.clone()))
                .child(div().flex_none().tw_xs().text_color(muted(cx)).child(format!("{} {}", if t.incoming { "from" } else { "to" }, t.peer_name)))
                .when(!finished(&t.state), |d| {
                    d.child(Button::new(("cancel", job as usize)).ghost().icon(icon("x")).shad_icon_sm().accessibility_label(format!("Cancel {}", t.label)).on_click(move |_, _, _| {
                        let _ = shell::call("cancel", json!({"peer": peer, "job": job}));
                    }))
                }),
        )
        .when(matches!(t.state.as_str(), "active" | "waiting"), |d| d.child(Progress::new(("progress", job as usize)).value(pct).color(theme.primary)))
        .child(div().tw_xs().text_color(color).child(status))
}

/// A chat message's files (FileCard in the Tauri page): one picture shows, the rest are named.
fn file_card(i: usize, m: &ChatMsg, dir: &std::path::Path, cx: &App) -> Div {
    let files = m.files.clone().unwrap_or_default();
    let path = if m.me {
        m.path.clone()
    } else if files.len() == 1 {
        Some(dir.join(&files[0]).to_string_lossy().into_owned())
    } else {
        None
    };
    let pic = path.as_deref().filter(|_| files.len() == 1).and_then(ui::thumb);
    let device = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let more = files.len().saturating_sub(5);
    let mfg = muted(cx);
    v_flex()
        .w_64()
        .max_w_full()
        .gap_2()
        .p_2()
        .rounded_2xl()
        .map(|d| if m.me { d.rounded_br(px(10.)) } else { d.rounded_bl(px(10.)) })
        .border_1()
        .border_color(cx.theme().border)
        .when_some(pic.zip(path.clone()), |d, (t, p)| {
            d.child(img(t).id(("pic", i)).w_full().max_h_64().rounded_2xl().object_fit(ObjectFit::Cover).cursor_pointer().on_click(move |_, _, _| {
                let _ = shell::call("open_file", json!({"path": p}));
            }))
        })
        .children(files.iter().take(5).map(|f| h_flex().gap_2().px_1().tw_sm().child(icon("file").size_4().flex_none().text_color(mfg)).child(div().min_w_0().truncate().child(f.clone()))))
        .when(more > 0, |d| d.child(div().px_1().tw_xs().text_color(mfg).child(format!("and {more} more"))))
        .when(!m.me, |d| {
            d.child(Button::new(("open-dir", i)).ghost().icon(icon("folder-open")).label("Open folder").shad_sm().self_start().on_click(move |_, _, _| {
                let _ = shell::call("open_downloads", json!({"device": device}));
            }))
        })
}

/// Drag a received file out into another app. Not inside an update: the drag runs its own loop.
pub fn drag_out(path: String, cx: &mut App) {
    cx.spawn(async move |_| {
        if let Err(e) = shell::drag_out(&[path]) {
            eprintln!("drag out: {e}");
        }
    })
    .detach();
}

/// Ctrl+V outside a text box: files or a picture go to the device on screen.
pub fn paste(cx: &mut App) {
    let Some(item) = cx.read_from_clipboard() else { return };
    let store = crate::store(cx);
    let s = store.read(cx);
    let Some(id) = s.sel().filter(|p| p.online && s.panel == Panel::Files).map(|p| p.id.clone()) else { return };
    let Some(f) = Store::pasted_files(&item) else { return };
    cx.spawn(async move |cx| {
        let r = f.await;
        cx.update(|cx| {
            store.update(cx, |s, cx| match r {
                Ok(paths) => s.send_to(&id, paths, cx),
                Err(e) => s.toast(Toast::err(e), cx),
            })
        });
    })
    .detach();
}

pub fn file_name(p: &str) -> String {
    std::path::Path::new(p).file_name().map_or(p.to_string(), |n| n.to_string_lossy().into_owned())
}
