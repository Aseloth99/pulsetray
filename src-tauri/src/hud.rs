//! Desktop mini gauge ("Mini gösterge"): a small always-on-top window with a few live numbers.
//!
//! The settings live in the main window (it is the only one that writes them); it sends them here with
//! `set_hud`, and the tray menu can switch the gauge on and off. The window never takes focus (it is a tool
//! window that doesn't activate), can be dragged unless it is locked (then clicks pass through to what is
//! under it), hides while a full-screen app is in front, and remembers where it was put (`hud.json`).
//!
//! A click makes it small (rings with nothing but percentages) and open again. The window then keeps the corner that is
//! nearest to its monitor's edges, so it opens towards the side with room and closes back to the very same place.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const LABEL: &str = "hud";
pub const MIN_OPACITY: f32 = 0.5;
pub const ITEMS: [&str; 10] = ["fps", "cpu", "ram", "gpu", "vram", "net", "disk", "ping", "battery", "clock"];
/// What the small gauge can show: only what one number says on its own.
pub const RINGS: [&str; 7] = ["fps", "cpu", "ram", "gpu", "vram", "disk", "battery"];
const FILE: &str = "hud.json";
/// How much of the gauge must still be on a monitor for a saved position to be reused (px).
const MIN_VISIBLE: i32 = 40;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HudConfig {
    pub on: bool,
    pub items: Vec<String>,
    /// Card opacity in steps of 0.1, 0.5 ... 1 (Settings offers 50 ... 100 %). At the low end whatever moves behind
    /// the card (a chat scrolling, a video) shows through, so it can look as if the gauge flickers.
    pub opacity: f32,
    /// Clicks pass through (the gauge can't be dragged while locked).
    pub locked: bool,
    pub hide_fullscreen: bool,
    /// Small: rings with the percentages only.
    pub compact: bool,
    /// The rings of the small gauge.
    pub rings: Vec<String>,
}

impl Default for HudConfig {
    fn default() -> Self {
        Self {
            on: false,
            items: ["cpu", "ram", "gpu", "net"].map(String::from).to_vec(),
            opacity: 0.9,
            locked: false,
            hide_fullscreen: true,
            compact: false,
            rings: ["cpu", "ram", "gpu", "disk"].map(String::from).to_vec(),
        }
    }
}

/// The known names, each once, in the order they came.
fn known(list: &[String], of: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in list {
        if of.contains(&i.as_str()) && !out.contains(i) {
            out.push(i.clone());
        }
    }
    out
}

impl HudConfig {
    /// Known items only, each once, in the order the user chose; opacity in range.
    pub fn sanitized(mut self) -> Self {
        self.items = known(&self.items, &ITEMS);
        self.rings = known(&self.rings, &RINGS);
        // Snapped to the steps Settings offers, so an older value (0.85, 0.95) still lights one of the buttons.
        self.opacity =
            if self.opacity.is_finite() { ((self.opacity * 10.0).round() / 10.0).clamp(MIN_OPACITY, 1.0) } else { 0.9 };
        self
    }

    /// Is it on the gauge as it is now, small or open? (Nothing is measured for what is not.)
    pub fn shows(&self, item: &str) -> bool {
        if self.compact { &self.rings } else { &self.items }.iter().any(|i| i == item)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    pub x: i32,
    pub y: i32,
}

/// Where the gauge stands, how big it was there, and which of its corners holds still when its size changes.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    /// 0 in a file of an older version: the size was not kept, and the top-left corner held still.
    #[serde(default)]
    pub w: u32,
    #[serde(default)]
    pub h: u32,
    #[serde(default)]
    pub right: bool,
    #[serde(default)]
    pub bottom: bool,
}

impl Place {
    /// Put there by the user: it holds on to the edges of its monitor that are nearer.
    pub fn new(at: Pos, size: (u32, u32), areas: &[Area]) -> Self {
        let mid = (at.x + size.0 as i32 / 2, at.y + size.1 as i32 / 2);
        let on = |&&(x, y, w, h): &&Area| mid.0 >= x && mid.0 < x + w as i32 && mid.1 >= y && mid.1 < y + h as i32;
        let (right, bottom) = match areas.iter().find(on) {
            Some(&(x, y, w, h)) => (mid.0 > x + w as i32 / 2, mid.1 > y + h as i32 / 2),
            None => (false, false),
        };
        Self { x: at.x, y: at.y, w: size.0, h: size.1, right, bottom }
    }

    pub fn pos(&self) -> Pos {
        Pos { x: self.x, y: self.y }
    }

    /// The same place with another size: its corner stays, and what was wholly on the monitor stays wholly on it.
    pub fn resized(&self, new: (u32, u32), areas: &[Area]) -> Self {
        if self.w == 0 || self.h == 0 {
            return Self::new(self.pos(), new, areas);
        }
        let old = (self.w, self.h);
        let edge = |at: i32, old: u32, new: u32, far: bool| if far { at + old as i32 - new as i32 } else { at };
        let want = Pos { x: edge(self.x, old.0, new.0, self.right), y: edge(self.y, old.1, new.1, self.bottom) };
        let at = kept_inside(self.pos(), old, want, new, areas);
        Self { x: at.x, y: at.y, w: new.0, h: new.1, ..*self }
    }
}

/// A monitor's work area in physical pixels: (x, y, width, height).
pub type Area = (i32, i32, u32, u32);

pub fn load_pos(dir: Option<&Path>) -> Option<Place> {
    let text = std::fs::read_to_string(dir?.join(FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save_pos(dir: Option<&PathBuf>, pos: Place) {
    if let Some(dir) = dir {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(text) = serde_json::to_string(&pos) {
            let _ = std::fs::write(dir.join(FILE), text);
        }
    }
}

/// First place: the top-right corner of the (primary) work area, `margin` px in.
pub fn default_pos(work: Area, size: (u32, u32), margin: i32) -> Pos {
    let (x, y, w, _h) = work;
    Pos { x: x + w as i32 - size.0 as i32 - margin, y: y + margin }
}

/// Is enough of the gauge on one of the monitors? (A saved spot may be on a monitor that was unplugged.)
pub fn on_screen(pos: Pos, size: (u32, u32), areas: &[Area]) -> bool {
    areas.iter().any(|&(x, y, w, h)| {
        let left = pos.x.max(x);
        let right = (pos.x + size.0 as i32).min(x + w as i32);
        let top = pos.y.max(y);
        let bottom = (pos.y + size.1 as i32).min(y + h as i32);
        right - left >= MIN_VISIBLE && bottom - top >= MIN_VISIBLE.min(size.1 as i32)
    })
}

/// Where the gauge goes when its size changes (`want`): if it was wholly on a monitor and would now stick out, just far
/// enough back. One that hung over an edge before (put there on purpose) goes where it wants to.
fn kept_inside(pos: Pos, old: (u32, u32), want: Pos, new: (u32, u32), areas: &[Area]) -> Pos {
    let inside = |at: Pos, size: (u32, u32), (x, y, w, h): Area| {
        at.x >= x && at.y >= y && at.x + size.0 as i32 <= x + w as i32 && at.y + size.1 as i32 <= y + h as i32
    };
    let Some(&(x, y, w, h)) = areas.iter().find(|&&a| inside(pos, old, a)) else { return want };
    Pos { x: want.x.min(x + w as i32 - new.0 as i32).max(x), y: want.y.min(y + h as i32 - new.1 as i32).max(y) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_growing_gauge_stays_on_its_monitor() {
        let areas = [(0, 0, 1920, 1040), (1920, 0, 1280, 1024)];
        let (old, new) = ((172, 120), (204, 160));
        let kept = |at: Pos, old, new| kept_inside(at, old, at, new, &areas);
        let at = |x, y| kept(Pos { x, y }, old, new);
        assert_eq!(at(500, 300), Pos { x: 500, y: 300 }, "room enough: not moved");
        assert_eq!(at(1732, 16), Pos { x: 1716, y: 16 }, "16 px from the right edge");
        assert_eq!(at(1732, 900), Pos { x: 1716, y: 880 }, "in the corner");
        assert_eq!(at(1800, 300), Pos { x: 1800, y: 300 }, "across two monitors on purpose");
        assert_eq!(at(1925, 300), Pos { x: 1925, y: 300 });
        assert_eq!(kept(Pos { x: 1732, y: 16 }, new, new), Pos { x: 1732, y: 16 }, "stuck out before");
        // the next start (the same saved place, now with the new size) moves nothing again
        assert_eq!(kept(at(1732, 16), old, new), at(1732, 16));
        assert_eq!(kept(Pos { x: 0, y: 0 }, (10, 10), (3000, 2000)), Pos { x: 0, y: 0 });
    }

    #[test]
    fn it_opens_towards_the_side_with_room_and_closes_back_to_its_place() {
        let areas = [(0, 0, 1920, 1040), (-1280, 0, 1280, 1024)];
        let (small, open) = ((204, 68), (204, 230));
        let there_and_back = |x, y, small, open| {
            let put = Place::new(Pos { x, y }, small, &areas);
            let big = put.resized(open, &areas);
            assert_eq!(big.resized(small, &areas), put, "back at {x},{y}");
            // the open one is wholly on the monitor again
            assert!(areas.iter().any(|a| big.x >= a.0 && big.y >= a.1 && big.x + big.w as i32 <= a.0 + a.2 as i32 && big.y + big.h as i32 <= a.1 + a.3 as i32));
            (big.x, big.y)
        };
        assert_eq!(there_and_back(16, 16, small, open), (16, 16), "top left: downwards");
        assert_eq!(there_and_back(1700, 956, small, open), (1700, 794), "bottom right: upwards");
        assert_eq!(there_and_back(1700, 500, small, open), (1700, 338), "just below the middle: upwards, and still back");
        assert_eq!(there_and_back(1760, 16, (144, 68), open), (1700, 16), "narrower: the right edge holds still");
        assert_eq!(there_and_back(-300, 900, small, open), (-300, 738), "on the second monitor");
        // hanging over the bottom edge on purpose: the same corner
        let over = Place::new(Pos { x: 1700, y: 1000 }, small, &areas);
        assert_eq!(over.resized(open, &areas).pos(), Pos { x: 1700, y: 838 });
        // a start: the window has its first size until the page has measured itself; then it is where it was
        let saved = Place::new(Pos { x: 1700, y: 794 }, open, &areas);
        assert_eq!(saved.resized((204, 120), &areas).resized(open, &areas), saved);
        // a place an older version saved, without a size: nothing moves
        let old: Place = serde_json::from_str(r#"{"x":1700,"y":794}"#).unwrap();
        assert_eq!(old.resized(open, &areas), saved);
    }

    #[test]
    fn sanitize_keeps_known_items_in_the_chosen_order_and_clamps_opacity() {
        let c = HudConfig {
            items: ["net", "bogus", "cpu", "net", "clock"].map(String::from).to_vec(),
            opacity: 7.0,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(c.items, vec!["net", "cpu", "clock"], "the user's order, each once, unknown ones dropped");
        assert_eq!(c.opacity, 1.0);
        assert!(c.shows("cpu") && !c.shows("gpu"));
        assert_eq!(HudConfig { opacity: f32::NAN, ..Default::default() }.sanitized().opacity, 0.9);
        assert_eq!(HudConfig { opacity: 0.0, ..Default::default() }.sanitized().opacity, MIN_OPACITY);
        // every choice Settings offers (50 ... 100 %) is kept as it is
        for step in [0.5f32, 0.6, 0.7, 0.8, 0.9, 1.0] {
            assert_eq!(HudConfig { opacity: step, ..Default::default() }.sanitized().opacity, step);
        }
        // values stored by an older version (85 / 95 %) snap to the nearest step; the old range's floor stays valid
        assert_eq!(HudConfig { opacity: 0.95, ..Default::default() }.sanitized().opacity, 1.0);
        assert_eq!(HudConfig { opacity: 0.62, ..Default::default() }.sanitized().opacity, 0.6);
        assert_eq!(HudConfig { opacity: 0.3, ..Default::default() }.sanitized().opacity, MIN_OPACITY);
    }

    #[test]
    fn config_from_the_ui_fills_missing_fields() {
        let c: HudConfig = serde_json::from_str(r#"{"on":true}"#).unwrap();
        assert!(c.on && c.hide_fullscreen && !c.locked && !c.compact);
        assert_eq!((c.items.len(), c.rings.len()), (4, 4));
    }

    #[test]
    fn the_small_gauge_measures_only_its_rings() {
        let c = HudConfig {
            items: ["fps", "cpu", "net"].map(String::from).to_vec(),
            rings: ["disk", "net", "cpu", "cpu"].map(String::from).to_vec(),
            ..Default::default()
        }
        .sanitized();
        assert_eq!(c.rings, vec!["disk", "cpu"], "a speed is no ring");
        assert!(c.shows("fps") && c.shows("net") && !c.shows("disk"));
        let c = HudConfig { compact: true, ..c };
        assert!(!c.shows("fps") && !c.shows("net") && c.shows("disk") && c.shows("cpu"));
        assert!(RINGS.iter().all(|r| ITEMS.contains(r)));
    }

    #[test]
    fn default_place_is_the_top_right_corner() {
        // 1920x1040 work area (taskbar at the bottom), second monitor to the left.
        assert_eq!(default_pos((0, 0, 1920, 1040), (200, 120), 16), Pos { x: 1704, y: 16 });
        assert_eq!(default_pos((-1280, 0, 1280, 1024), (200, 120), 16), Pos { x: -216, y: 16 });
    }

    #[test]
    fn saved_place_on_a_missing_monitor_is_not_reused() {
        let areas = [(0, 0, 1920, 1040)];
        assert!(on_screen(Pos { x: 1704, y: 16 }, (200, 120), &areas));
        assert!(on_screen(Pos { x: 1900, y: 1000 }, (200, 120), &areas) == false, "only 20 px visible");
        assert!(!on_screen(Pos { x: -900, y: 100 }, (200, 120), &areas), "monitor on the left was unplugged");
        assert!(on_screen(Pos { x: -900, y: 100 }, (200, 120), &[(-1280, 0, 1280, 1024), (0, 0, 1920, 1040)]));
    }

    #[test]
    fn position_round_trips_through_the_file() {
        let dir = std::env::temp_dir().join(format!("pulsetray-hud-test-{}", std::process::id()));
        let place = Place { x: -12, y: 345, w: 204, h: 68, right: true, bottom: false };
        save_pos(Some(&dir), place);
        assert_eq!(load_pos(Some(&dir)), Some(place));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load_pos(Some(&dir)), None);
    }
}
