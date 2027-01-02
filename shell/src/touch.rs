//! Fingers on a second screen, as real Windows touch: several at once, so scrolling, pinching and
//! holding work as on a tablet. They only ever land on the extra screen.

use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::Pointer::*;
use windows::Win32::UI::WindowsAndMessaging::{PT_TOUCH, TOUCH_MASK_CONTACTAREA};

type R<T> = Result<T, String>;

const MAX: usize = 10;
/// Windows lets go of a finger it hears nothing of, so held ones are repeated this often.
const AGAIN: Duration = Duration::from_millis(40);

/// The fingers that are down, by Windows' number for them: the viewer's own, and where.
static DOWN: Mutex<BTreeMap<u32, (u64, (i32, i32))>> = Mutex::new(BTreeMap::new());

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Down,
    Move,
    Up,
}

/// What Windows is told for a message: every finger that is down, with what it did. `at` turns a
/// spot (0 to 1 each way) into a pixel of the extra screen.
fn steps(down: &mut BTreeMap<u32, (u64, (i32, i32))>, v: &Value, at: impl Fn(f64, f64) -> (i32, i32)) -> Vec<(u32, (i32, i32), Step)> {
    let mut all: BTreeMap<u32, Step> = down.keys().map(|k| (*k, Step::Move)).collect();
    for p in v["p"].as_array().into_iter().flatten().take(MAX) {
        let (Some(id), Some(x), Some(y)) = (p["id"].as_u64(), p["x"].as_f64(), p["y"].as_f64()) else { continue };
        let spot = at(x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)); // a finger that slides off stays at the edge
        let slot = down.iter().find(|(_, d)| d.0 == id).map(|(k, _)| *k);
        match (slot, p["s"].as_str()) {
            (Some(k), s) => {
                down.insert(k, (id, spot));
                all.insert(k, if s == Some("up") { Step::Up } else { Step::Move });
            }
            (None, Some("down")) => {
                let Some(k) = (0..MAX as u32).find(|k| !down.contains_key(k)) else { continue };
                down.insert(k, (id, spot));
                all.insert(k, Step::Down);
            }
            _ => {} // lifted here already
        }
    }
    let out = all.iter().map(|(k, s)| (*k, down[k].1, *s)).collect();
    down.retain(|k, _| all[k] != Step::Up);
    out
}

fn inject(list: &[(u32, (i32, i32), Step)]) -> windows::core::Result<()> {
    if list.is_empty() {
        return Ok(());
    }
    let info: Vec<POINTER_TOUCH_INFO> = list
        .iter()
        .map(|&(id, (x, y), s)| POINTER_TOUCH_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_TOUCH,
                pointerId: id,
                ptPixelLocation: POINT { x, y },
                pointerFlags: match s {
                    Step::Down => POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT,
                    Step::Move => POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT,
                    Step::Up => POINTER_FLAG_UP,
                },
                ..Default::default()
            },
            touchMask: TOUCH_MASK_CONTACTAREA,
            rcContact: RECT { left: x - 2, top: y - 2, right: x + 2, bottom: y + 2 },
            ..Default::default()
        })
        .collect();
    unsafe { InjectTouchInput(&info) }
}

/// A viewer's fingers: `{"p": [{"id", "x", "y", "s": "down" | "move" | "up"}]}`.
pub fn touch(v: &Value) -> R<()> {
    static READY: Mutex<bool> = Mutex::new(false);
    let es = |e: windows::core::Error| e.message().to_string();
    let Some((l, t, w, h)) = crate::display::extra().and_then(|e| e.at) else {
        lift(); // it went away under the fingers
        return Err("The extra screen is off".into());
    };
    let mut ready = READY.lock().unwrap();
    if !*ready {
        unsafe { InitializeTouchInjection(MAX as u32, TOUCH_FEEDBACK_DEFAULT) }.map_err(es)?;
        *ready = true;
    }
    drop(ready);
    let mut down = DOWN.lock().unwrap();
    let first = down.is_empty();
    let list = steps(&mut down, v, |x, y| (l + (x * (w - 1) as f64).round() as i32, t + (y * (h - 1) as f64).round() as i32));
    let r = inject(&list);
    if r.is_err() {
        down.clear(); // Windows let go of them all: start over with the next finger
    }
    if first && !down.is_empty() {
        std::thread::spawn(|| loop {
            std::thread::sleep(AGAIN);
            let mut down = DOWN.lock().unwrap();
            if down.is_empty() {
                return;
            }
            let held: Vec<_> = down.iter().map(|(k, d)| (*k, d.1, Step::Move)).collect();
            if inject(&held).is_err() {
                down.clear();
            }
        });
    }
    r.map_err(es)
}

/// Lift every finger: its device is gone.
pub fn lift() {
    let mut down = DOWN.lock().unwrap();
    let list: Vec<_> = down.iter().map(|(k, d)| (*k, d.1, Step::Up)).collect();
    down.clear();
    let _ = inject(&list);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fingers_land_on_the_extra_screen() {
        let at = |x: f64, y: f64| (1920 + (x * 1599.0).round() as i32, (y * 719.0).round() as i32);
        let mut d = BTreeMap::new();
        let mut go = |v: Value| steps(&mut d, &v, at);
        // A stray move does nothing; the first finger comes down in the middle.
        assert_eq!(go(json!({"p": [{"id": 7, "x": 0.5, "y": 0.5, "s": "move"}]})), vec![]);
        assert_eq!(go(json!({"p": [{"id": 7, "x": 0.5, "y": 0.5, "s": "down"}]})), vec![(0, (2720, 360), Step::Down)]);
        // A second one: both are told to Windows. Off the screen's edge means at its edge.
        assert_eq!(go(json!({"p": [{"id": 9, "x": 7.0, "y": -3.0, "s": "down"}]})), vec![(0, (2720, 360), Step::Move), (1, (3519, 0), Step::Down)]);
        // The first lifts where it was, then its place is free again.
        assert_eq!(go(json!({"p": [{"id": 7, "x": 0.0, "y": 0.0, "s": "up"}]})), vec![(0, (1920, 0), Step::Up), (1, (3519, 0), Step::Move)]);
        assert_eq!(go(json!({"p": [{"id": 8, "x": 0.0, "y": 1.0, "s": "down"}]})), vec![(0, (1920, 719), Step::Down), (1, (3519, 0), Step::Move)]);
        assert_eq!(go(json!({"p": [{"id": 8}, {"x": 1}, 5]})).len(), 2); // nonsense: the two just stay down
    }
}
