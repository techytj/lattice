//! The tiling state: managed windows, and one "surface" (layout + its state) per
//! monitor — and per virtual desktop when that option is on, like Krohnkite.

use crate::columns::Columns;
use crate::config::{Action, Config, Dir};
use crate::dwindle::{Axis, Dwindle, Id};
use crate::layout::{self, neighbor, Layout, Params, Rect};
use crate::win::{self, Monitor};
use crate::vd;
use crate::winops;
use std::collections::HashMap;
use windows_sys::Win32::Foundation::HWND;

pub struct Managed {
    pub hwnd: HWND,
    pub mon: String,
    pub floating: bool,
    /// Where we last put it (visible frame), for drag-and-drop hit-testing.
    pub tile: Option<Rect>,
    /// Where it was before we first tiled it, restored when it's floated.
    pub original: Rect,
    pub zoomed: bool,
    /// Bumped each time the window gets focus (newest = highest).
    pub focus: u64,
    /// When Lattice took it on; apps that maximize themselves right after opening
    /// (browsers restoring their last state) get un-maximized so they tile.
    pub added: std::time::Instant,
}

#[derive(Clone)]
pub struct Surface {
    pub layout: Layout,
    pub ratio: f32,
    pub masters: usize,
    /// Rotation for the simple layouts (0 = master left, 1 top, 2 right, 3 bottom).
    pub orient: u8,
    pub tree: Dwindle,
    pub cols: Columns,
    /// Window ids in the order they were last laid out (for next/previous focus).
    pub order: Vec<Id>,
}

pub struct Tiler {
    pub cfg: Config,
    pub enabled: bool,
    pub wins: Vec<Managed>,
    pub surfaces: HashMap<String, Surface>,
    pub drag: Option<(HWND, Rect)>,
    clock: u64,
    desktop: String,
    /// Monitor picked by "focus monitor" when it has no windows to focus.
    mon_override: Option<String>,
    /// Full-screen windows: where they were, their old style, and whether they were floating.
    fullscreen: HashMap<Id, (Rect, isize, bool)>,
}

pub enum Feedback {
    None,
    Osd(String),
}

pub fn id(h: HWND) -> Id {
    h as usize
}

impl Surface {
    fn new(cfg: &Config) -> Surface {
        Surface {
            layout: cfg.default_layout(),
            ratio: cfg.master_ratio,
            masters: cfg.master_count,
            orient: 0,
            tree: Dwindle::default(),
            cols: Columns::default(),
            order: vec![],
        }
    }
}

/// Lay out `ids` with a surface's layout. Pure apart from the surface's own state.
fn compute(s: &mut Surface, eff: Layout, area: Rect, ids: &[Id], rank: &HashMap<Id, u64>, cfg: &Config, stair: i32) -> Vec<(Id, Rect)> {
    let rank_of = |x: Id| rank.get(&x).copied().unwrap_or(0);
    match eff {
        Layout::Floating => vec![],
        Layout::BTree => {
            s.tree.sync(ids, rank_of, cfg.new_window_position == "first");
            s.tree.geometry(area)
        }
        Layout::Columns => {
            s.cols.sync(ids, rank_of, cfg.columns_count);
            s.cols.geometry(area)
        }
        _ => {
            let p = Params { ratio: s.ratio, masters: s.masters, stair_step: stair };
            ids.iter().copied().zip(layout::arrange_oriented(eff, area, ids.len(), &p, s.orient)).collect()
        }
    }
}

impl Tiler {
    pub fn new(cfg: Config, enabled: bool) -> Self {
        Tiler {
            cfg,
            enabled,
            wins: vec![],
            surfaces: HashMap::new(),
            fullscreen: HashMap::new(),
            drag: None,
            clock: 1,
            desktop: String::new(),
            mon_override: None,
        }
    }

    // ------------------------------------------------------------ surfaces

    pub fn surface_key(&self, mon: &str) -> String {
        if self.cfg.layout_per_desktop && !self.desktop.is_empty() {
            format!("{mon}|{}", self.desktop)
        } else {
            mon.to_string()
        }
    }

    fn surface(&mut self, mon: &str) -> &mut Surface {
        let key = self.surface_key(mon);
        let cfg = &self.cfg;
        self.surfaces.entry(key).or_insert_with(|| Surface::new(cfg))
    }

    pub fn layout_of(&mut self, mon: &str) -> Layout {
        self.surface(mon).layout
    }

    /// The layout actually in use on `mon` right now (window-count rules applied).
    fn effective(&mut self, mon: &str) -> Layout {
        let n = self.tiled_on(mon).len();
        let base = self.surface(mon).layout;
        if base == Layout::Floating {
            return base;
        }
        self.cfg.layout_for_count(n).unwrap_or(base)
    }

    /// Work out which virtual desktop is showing, from a visible managed window.
    fn refresh_desktop(&mut self) {
        let fg = win::foreground();
        let probe = std::iter::once(fg)
            .chain(self.wins.iter().map(|w| w.hwnd))
            .find(|&h| self.index_of(h).is_some() && win::visible(h) && !win::minimized(h) && !win::cloaked(h));
        if let Some(d) = probe.and_then(vd::desktop_of) {
            self.desktop = d;
        }
    }

    pub fn index_of(&self, h: HWND) -> Option<usize> {
        self.wins.iter().position(|w| w.hwnd == h)
    }

    // ------------------------------------------------------------ window set

    fn rule_hit(list: &[String], value: &str, substring: bool) -> bool {
        let v = value.to_ascii_lowercase();
        list.iter().any(|r| {
            let r = r.trim().to_ascii_lowercase();
            if substring { !r.is_empty() && v.contains(&r) } else { r == v }
        })
    }

    /// Your window rules for `h`: None if it's ignored, else whether it floats.
    fn rules(&self, h: HWND) -> Option<bool> {
        let cls = win::class_name(h);
        let title = win::title(h);
        let exe = win::exe_name(h);
        let c = &self.cfg;
        if c.ignore_classes.iter().any(|x| x.trim() == cls)
            || Self::rule_hit(&c.ignore_exes, &exe, false)
            || Self::rule_hit(&c.ignore_titles, &title, true)
        {
            return None;
        }
        Some(
            (c.float_dialogs && (!win::resizable(h) || cls == "#32770"))
                || c.float_classes.iter().any(|x| x.trim() == cls)
                || Self::rule_hit(&c.float_exes, &exe, false)
                || Self::rule_hit(&c.float_titles, &title, true),
        )
    }

    /// Where a window that has been created but not shown yet will be tiled once it
    /// appears, so it can be moved there while still invisible. Nothing changes here;
    /// the real tiling happens when it's shown. None if it wouldn't be tiled.
    pub fn predict(&mut self, h: HWND) -> Option<Rect> {
        if !self.enabled || self.index_of(h).is_some() || win::title(h).is_empty() || win::maximized(h) {
            return None;
        }
        if self.rules(h)? {
            return None; // floats
        }
        let mon = win::monitor_of_window(h);
        let m = win::monitors().into_iter().find(|m| m.key == mon)?;
        let mut ids: Vec<Id> = self.tiled_on(&mon).iter().map(|&i| id(self.wins[i].hwnd)).collect();
        let new = id(h);
        match self.cfg.new_window_position.as_str() {
            "first" => ids.insert(0, new),
            "second" => ids.insert(ids.len().min(1), new),
            _ => ids.push(new),
        }
        let base = self.surface(&mon).layout;
        if base == Layout::Floating {
            return None;
        }
        let eff = self.cfg.layout_for_count(ids.len()).unwrap_or(base);
        let (area, half) = self.area(&m, ids.len());
        let stair = (self.cfg.stair_step as f32 * m.scale).round() as i32;
        let mut rank: HashMap<Id, u64> = self.wins.iter().map(|w| (id(w.hwnd), w.focus)).collect();
        rank.insert(new, self.clock + 1);
        let mut s = self.surface(&mon).clone();
        let cfg = self.cfg.clone();
        compute(&mut s, eff, area, &ids, &rank, &cfg, stair).into_iter().find(|(i, _)| *i == new).map(|(_, r)| r.inset(half))
    }

    /// Start managing `h` if it's an app window we haven't seen. Returns true if added.
    pub fn consider(&mut self, h: HWND) -> bool {
        if self.index_of(h).is_some() || !win::is_app_window(h) {
            return false;
        }
        let Some(floating) = self.rules(h) else { return false };
        self.clock += 1;
        // A window that opens maximized (Brave, Chrome, Explorer remember it) would sit
        // on top of everything and be skipped by tiling. Krohnkite tiles these, so do we.
        if !floating && win::maximized(h) {
            win::restore(h);
        }
        let w = Managed {
            hwnd: h,
            mon: win::monitor_of_window(h),
            floating,
            tile: None,
            original: win::visual_rect(h),
            zoomed: false,
            focus: self.clock,
            added: std::time::Instant::now(),
        };
        match self.cfg.new_window_position.as_str() {
            "first" => self.wins.insert(0, w),
            "second" => {
                let at = self.wins.iter().position(|x| x.mon == w.mon).map(|i| i + 1).unwrap_or(self.wins.len());
                self.wins.insert(at, w);
            }
            _ => self.wins.push(w),
        }
        true
    }

    pub fn forget(&mut self, h: HWND) -> bool {
        let before = self.wins.len();
        self.wins.retain(|w| w.hwnd != h);
        self.wins.len() != before
    }

    pub fn focused(&mut self, h: HWND) {
        if let Some(i) = self.index_of(h) {
            self.clock += 1;
            self.wins[i].focus = self.clock;
            self.mon_override = None;
            if let Some(d) = vd::desktop_of(h) {
                self.desktop = d;
            }
        }
    }

    /// Re-read every top-level window: pick up new ones, drop dead/hidden ones.
    pub fn rescan(&mut self) {
        self.wins.retain(|w| win::alive(w.hwnd) && win::visible(w.hwnd));
        for h in win::top_level_windows().into_iter().rev() {
            self.consider(h);
        }
    }

    pub fn fix_monitors(&mut self, mons: &[Monitor]) {
        for w in &mut self.wins {
            if !mons.iter().any(|m| m.key == w.mon) {
                w.mon = win::monitor_of_window(w.hwnd);
            }
        }
    }

    // ------------------------------------------------------------ arranging

    fn tileable_now(&self, w: &Managed) -> bool {
        !w.floating
            && win::alive(w.hwnd)
            && win::visible(w.hwnd)
            && !win::minimized(w.hwnd)
            && !win::maximized(w.hwnd)
            && (!win::cloaked(w.hwnd) || self.still_loading(w))
    }

    /// Store apps stay hidden by Windows while they load. One that's new and belongs
    /// to the desktop you're on is placed now, so it appears in its tile rather than
    /// at its own spot first. (Windows on other desktops are hidden too; those wait.)
    fn still_loading(&self, w: &Managed) -> bool {
        w.added.elapsed().as_millis() < 3000 && !self.desktop.is_empty() && vd::desktop_of(w.hwnd).as_deref() == Some(self.desktop.as_str())
    }

    fn focusable_now(w: &Managed) -> bool {
        win::alive(w.hwnd) && win::visible(w.hwnd) && !win::minimized(w.hwnd) && !win::cloaked(w.hwnd)
    }

    fn tiled_on(&self, mon: &str) -> Vec<usize> {
        (0..self.wins.len()).filter(|&i| self.wins[i].mon == mon && self.tileable_now(&self.wins[i])).collect()
    }

    fn focusable_on(&self, mon: &str) -> Vec<usize> {
        (0..self.wins.len()).filter(|&i| self.wins[i].mon == mon && Self::focusable_now(&self.wins[i])).collect()
    }

    /// The usable area for `n` windows on `m`, and half the inner gap.
    fn area(&self, m: &Monitor, n: usize) -> (Rect, i32) {
        if n == 1 && self.cfg.sole_window_no_gaps {
            return (m.work, 0);
        }
        let px = |v: i32| (v as f32 * m.scale).round() as i32;
        let half = px(self.cfg.gap) / 2;
        let (l, t, r, b) = (px(self.cfg.gap_left) - half, px(self.cfg.gap_top) - half, px(self.cfg.gap_right) - half, px(self.cfg.gap_bottom) - half);
        let w = m.work;
        (Rect::new(w.x + l, w.y + t, (w.w - l - r).max(50), (w.h - t - b).max(50)), half)
    }

    pub fn retile(&mut self) {
        if !self.enabled {
            return;
        }
        let mons = win::monitors();
        self.fix_monitors(&mons);
        self.refresh_desktop();
        let rank: HashMap<Id, u64> = self.wins.iter().map(|w| (id(w.hwnd), w.focus)).collect();
        for m in &mons {
            let idx = self.tiled_on(&m.key);
            let ids: Vec<Id> = idx.iter().map(|&i| id(self.wins[i].hwnd)).collect();
            let eff = self.effective(&m.key);
            let (area, half) = self.area(m, ids.len());
            let stair = (self.cfg.stair_step as f32 * m.scale).round() as i32;
            let key = self.surface_key(&m.key);
            let cfg = self.cfg.clone();
            let s = self.surfaces.entry(key).or_insert_with(|| Surface::new(&cfg));
            let rects = compute(s, eff, area, &ids, &rank, &cfg, stair);
            s.order = rects.iter().map(|(i, _)| *i).collect();
            for (wid, r) in rects {
                if let Some(i) = self.wins.iter().position(|w| id(w.hwnd) == wid) {
                    let r = r.inset(half);
                    self.wins[i].tile = Some(r);
                    win::place(self.wins[i].hwnd, r);
                }
            }
        }
    }

    /// Rectangles for the Settings previews: `n` windows opened one after another
    /// on a 16:9 screen with the current gaps. Returns visible-frame rects.
    pub fn preview(cfg: &Config, layout: Layout, n: usize, ratio: f32, masters: usize, w: i32, h: i32) -> Vec<Rect> {
        let screen = Rect::new(0, 0, w, h);
        let mon = Monitor { key: String::new(), work: screen, scale: 1.0, name: String::new(), primary: true, bounds: screen };
        let t = Tiler::new(cfg.clone(), true);
        let (area, half) = t.area(&mon, n);
        let mut s = Surface::new(cfg);
        s.ratio = ratio;
        s.masters = masters;
        let mut rank = HashMap::new();
        let mut out = vec![];
        // Open them one at a time so stateful layouts grow the way they really do.
        for k in 1..=n {
            rank.insert(k, k as u64);
            let ids: Vec<Id> = (1..=k).collect();
            out = compute(&mut s, layout, area, &ids, &rank, cfg, cfg.stair_step);
        }
        out.sort_by_key(|(i, _)| *i);
        out.into_iter().map(|(_, r)| r.inset(half)).collect()
    }

    // ------------------------------------------------------------ mouse

    pub fn drag_start(&mut self, h: HWND) {
        if self.index_of(h).is_some() {
            self.drag = Some((h, win::visual_rect(h)));
        }
    }

    /// The user finished dragging or resizing a window. Returns true if a retile is due.
    pub fn drag_end(&mut self, h: HWND) -> bool {
        let Some((dh, start)) = self.drag.take() else { return false };
        let Some(i) = self.index_of(h) else { return false };
        if dh != h || !self.enabled {
            return false;
        }
        let now = win::visual_rect(h);
        if self.wins[i].floating {
            self.wins[i].mon = win::monitor_of_window(h);
            return false;
        }
        let mon = self.wins[i].mon.clone();
        let wid = id(h);
        let dw = now.w - start.w;
        let dh_ = now.h - start.h;
        if dw.abs() > 2 || dh_.abs() > 2 {
            let Some(m) = win::monitors().into_iter().find(|m| m.key == mon) else { return true };
            let n = self.tiled_on(&mon).len();
            let (area, _) = self.area(&m, n);
            let eff = self.effective(&mon);
            let pos = self.surface(&mon).order.iter().position(|&x| x == wid).unwrap_or(0);
            let s = self.surface(&mon);
            match eff {
                Layout::BTree => {
                    if dw.abs() > 2 {
                        s.tree.adjust(wid, Axis::H, dw as f32 / area.w as f32);
                    }
                    if dh_.abs() > 2 {
                        s.tree.adjust(wid, Axis::V, dh_ as f32 / area.h as f32);
                    }
                }
                Layout::Columns => {
                    let across_w = s.cols.width_is_across();
                    if dw.abs() > 2 {
                        s.cols.resize(wid, across_w, dw > 0);
                    }
                    if dh_.abs() > 2 {
                        s.cols.resize(wid, !across_w, dh_ > 0);
                    }
                }
                Layout::Tile if s.orient == 0 => {
                    let edge = if pos < s.masters { now.right() } else { now.x };
                    s.ratio = ((edge - area.x) as f32 / area.w as f32).clamp(0.1, 0.9);
                }
                _ => {}
            }
            return true;
        }
        // A move: drop onto another tile to swap, or onto another monitor to move there.
        let (cx, cy) = win::cursor();
        let target_mon = win::monitor_of_point(cx, cy);
        let hit = self
            .tiled_on(&target_mon)
            .into_iter()
            .find(|&j| j != i && self.wins[j].tile.is_some_and(|r| r.contains(cx, cy)));
        if target_mon != mon {
            self.wins[i].mon = target_mon;
            return true;
        }
        if let Some(j) = hit {
            let other = id(self.wins[j].hwnd);
            match self.effective(&mon) {
                Layout::BTree => self.surface(&mon).tree.swap(wid, other),
                Layout::Columns => self.surface(&mon).cols.swap(wid, other),
                _ => self.wins.swap(i, j),
            }
        }
        true
    }

    pub fn location_changed(&mut self, h: HWND) -> bool {
        let Some(i) = self.index_of(h) else { return false };
        let z = win::maximized(h);
        // Maximized by the app itself just after opening: undo it so it tiles.
        if z && !self.wins[i].zoomed && !self.wins[i].floating && self.wins[i].added.elapsed().as_millis() < 2500 {
            win::restore(h);
            return true;
        }
        if z != self.wins[i].zoomed {
            self.wins[i].zoomed = z;
            return true;
        }
        false
    }

    // ------------------------------------------------------------ keyboard actions

    /// The monitor the user is working on: the focused window's, else the cursor's.
    pub fn active_monitor(&self) -> String {
        if let Some(m) = &self.mon_override {
            return m.clone();
        }
        let fg = win::foreground();
        match self.index_of(fg) {
            Some(i) => self.wins[i].mon.clone(),
            None => {
                let (x, y) = win::cursor();
                win::monitor_of_point(x, y)
            }
        }
    }

    fn monitor_by_list(&self, key: &str, delta: i32) -> Option<Monitor> {
        let mons = win::monitors();
        if mons.len() < 2 {
            return None;
        }
        let pos = mons.iter().position(|m| m.key == key)? as i32;
        let n = mons.len() as i32;
        Some(mons[((pos + delta) % n + n) as usize % n as usize].clone())
    }

    fn monitor_in_dir(&self, key: &str, dir: Dir) -> Option<Monitor> {
        let mons = win::monitors();
        let from = mons.iter().find(|m| m.key == key)?.bounds;
        let cands: Vec<(usize, Rect)> = mons.iter().enumerate().filter(|(_, m)| m.key != key).map(|(i, m)| (i, m.bounds)).collect();
        neighbor(from, &cands, dir).map(|i| mons[i].clone())
    }

    fn follow_mouse(&self, h: HWND) {
        if self.cfg.mouse_follows_focus != "off" {
            let r = win::visual_rect(h);
            win::set_cursor(r.cx(), r.cy());
        }
    }

    fn focus_window(&mut self, h: HWND) {
        win::focus(h);
        self.focused(h);
        self.follow_mouse(h);
    }

    /// Move to an empty monitor: park the cursor there and treat it as active.
    fn focus_empty_monitor(&mut self, m: &Monitor) {
        win::set_cursor(m.work.cx(), m.work.cy());
        self.mon_override = Some(m.key.clone());
    }

    /// Give `mon` a window coming in from `dir`, placing it on the near side when we can.
    fn send_to_monitor(&mut self, i: usize, m: &Monitor) {
        let h = self.wins[i].hwnd;
        self.wins[i].mon = m.key.clone();
        if self.wins[i].floating || self.layout_of(&m.key) == Layout::Floating {
            let r = win::visual_rect(h);
            let (w, hh) = (r.w.min(m.work.w), r.h.min(m.work.h));
            win::place(h, Rect::new(m.work.x + (m.work.w - w) / 2, m.work.y + (m.work.h - hh) / 2, w, hh));
        }
        self.retile();
        win::focus(h);
        self.follow_mouse(h);
    }

    /// Cover the whole monitor (taskbar included) with no frame; again to put it back.
    fn toggle_fullscreen(&mut self, h: HWND) {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        if !win::is_user_window(h) {
            return;
        }
        let i = self.index_of(h);
        if let Some((rect, style, was_floating)) = self.fullscreen.remove(&id(h)) {
            unsafe {
                SetWindowLongPtrW(h, GWL_STYLE, style);
                SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            win::place(h, rect);
            if let Some(i) = i {
                self.wins[i].floating = was_floating;
            }
            self.retile();
            return;
        }
        let Some(m) = win::monitors().into_iter().find(|m| m.key == win::monitor_of_window(h)) else { return };
        if win::maximized(h) {
            win::restore(h);
        }
        let rect = win::visual_rect(h);
        let was_floating = i.map(|i| self.wins[i].floating).unwrap_or(true);
        unsafe {
            let style = GetWindowLongPtrW(h, GWL_STYLE);
            self.fullscreen.insert(id(h), (rect, style, was_floating));
            if let Some(i) = i {
                self.wins[i].floating = true;
            }
            SetWindowLongPtrW(h, GWL_STYLE, style & !((WS_CAPTION | WS_THICKFRAME) as isize));
            let b = m.bounds;
            SetWindowPos(h, HWND_TOP, b.x, b.y, b.w, b.h, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        }
        self.retile();
    }

    pub fn set_layout(&mut self, mon: &str, l: Layout) -> Feedback {
        self.surface(mon).layout = l;
        self.retile();
        Feedback::Osd(l.name().into())
    }

    pub fn act(&mut self, a: Action) -> Feedback {
        let mon = self.active_monitor();
        let fg = win::foreground();
        let cur = self.index_of(fg).filter(|&i| self.wins[i].mon == mon);
        let wid = cur.map(|i| id(self.wins[i].hwnd));
        let eff = self.effective(&mon);
        match a {
            Action::ToggleEnabled | Action::OpenSettings | Action::Launch(_) | Action::LaunchCustom(_) | Action::Power(_) => {}
            Action::FocusNext | Action::FocusPrev => {
                let order = self.surface(&mon).order.clone();
                let mut list: Vec<usize> = order.iter().filter_map(|&x| self.wins.iter().position(|w| id(w.hwnd) == x)).filter(|&i| Self::focusable_now(&self.wins[i])).collect();
                for i in self.focusable_on(&mon) {
                    if !list.contains(&i) {
                        list.push(i);
                    }
                }
                if list.is_empty() {
                    return Feedback::None;
                }
                let d = if a == Action::FocusNext { 1 } else { -1 };
                let n = list.len() as i32;
                let next = match cur.and_then(|c| list.iter().position(|&j| j == c)) {
                    Some(p) => ((p as i32 + d) % n + n) % n,
                    None => 0,
                };
                let h = self.wins[list[next as usize]].hwnd;
                self.focus_window(h);
            }
            Action::Focus(dir) => {
                let from = match cur {
                    Some(c) => win::visual_rect(self.wins[c].hwnd),
                    None => {
                        let (x, y) = win::cursor();
                        Rect::new(x, y, 1, 1)
                    }
                };
                let cands: Vec<(HWND, Rect)> = self.focusable_on(&mon).into_iter().filter(|&i| Some(i) != cur).map(|i| (self.wins[i].hwnd, win::visual_rect(self.wins[i].hwnd))).collect();
                if let Some(h) = neighbor(from, &cands, dir) {
                    self.focus_window(h);
                } else if self.cfg.focus_crosses_monitors {
                    if let Some(m) = self.monitor_in_dir(&mon, dir) {
                        let cands: Vec<(HWND, Rect)> = self.focusable_on(&m.key).into_iter().map(|i| (self.wins[i].hwnd, win::visual_rect(self.wins[i].hwnd))).collect();
                        // Enter the other monitor at the edge nearest to where we came from.
                        let entry = match neighbor(from, &cands, dir) {
                            Some(h) => Some(h),
                            None => cands.first().map(|c| c.0),
                        };
                        match entry {
                            Some(h) => self.focus_window(h),
                            None => self.focus_empty_monitor(&m),
                        }
                    }
                }
            }
            Action::Move(dir) => {
                let (Some(c), Some(w)) = (cur, wid) else { return Feedback::None };
                if self.wins[c].floating {
                    return Feedback::None;
                }
                let moved = match eff {
                    Layout::BTree => {
                        let from = win::visual_rect(fg);
                        let cands: Vec<(Id, Rect)> = self.tiled_on(&mon).into_iter().filter(|&i| i != c).filter_map(|i| self.wins[i].tile.map(|r| (id(self.wins[i].hwnd), r))).collect();
                        match neighbor(from, &cands, dir) {
                            Some(t) => {
                                let axis = if matches!(dir, Dir::Left | Dir::Right) { Axis::H } else { Axis::V };
                                self.surface(&mon).tree.move_beside(w, t, matches!(dir, Dir::Left | Dir::Up), axis)
                            }
                            None => false,
                        }
                    }
                    Layout::Columns => self.surface(&mon).cols.move_window(w, dir),
                    Layout::Floating => false,
                    _ => {
                        let list = self.tiled_on(&mon);
                        let p = list.iter().position(|&j| j == c);
                        let target = match (dir, p) {
                            (Dir::Up, Some(p)) if p > 0 => Some(list[p - 1]),
                            (Dir::Down, Some(p)) if p + 1 < list.len() => Some(list[p + 1]),
                            (Dir::Left | Dir::Right, _) => {
                                let from = win::visual_rect(fg);
                                let cands: Vec<(usize, Rect)> = list.iter().filter(|&&i| i != c).filter_map(|&i| self.wins[i].tile.map(|r| (i, r))).collect();
                                neighbor(from, &cands, dir)
                            }
                            _ => None,
                        };
                        match target {
                            Some(t) => {
                                self.wins.swap(c, t);
                                true
                            }
                            None => false,
                        }
                    }
                };
                if moved {
                    self.retile();
                    self.follow_mouse(fg);
                } else if self.cfg.focus_crosses_monitors {
                    if let Some(m) = self.monitor_in_dir(&mon, dir) {
                        if let Some(c) = self.index_of(fg) {
                            self.send_to_monitor(c, &m);
                        }
                    }
                }
            }
            Action::SwapNext | Action::SwapPrev | Action::SetMaster => {
                let Some(w) = wid else { return Feedback::None };
                let order = self.surface(&mon).order.clone();
                let Some(p) = order.iter().position(|&x| x == w) else { return Feedback::None };
                let n = order.len() as i32;
                let q = match a {
                    Action::SwapNext => ((p as i32 + 1) % n) as usize,
                    Action::SwapPrev => ((p as i32 - 1 + n) % n) as usize,
                    _ => 0,
                };
                if q == p {
                    return Feedback::None;
                }
                let other = order[q];
                match eff {
                    Layout::BTree => self.surface(&mon).tree.swap(w, other),
                    Layout::Columns => self.surface(&mon).cols.swap(w, other),
                    _ => {
                        let (Some(i), Some(j)) = (self.wins.iter().position(|x| id(x.hwnd) == w), self.wins.iter().position(|x| id(x.hwnd) == other)) else { return Feedback::None };
                        if a == Action::SetMaster {
                            let item = self.wins.remove(i);
                            let j = if j > i { j - 1 } else { j };
                            self.wins.insert(j, item);
                        } else {
                            self.wins.swap(i, j);
                        }
                    }
                }
                self.retile();
                self.follow_mouse(fg);
            }
            Action::GrowWidth | Action::ShrinkWidth | Action::GrowHeight | Action::ShrinkHeight => {
                let Some(w) = wid else { return Feedback::None };
                let grow = matches!(a, Action::GrowWidth | Action::GrowHeight);
                let width = matches!(a, Action::GrowWidth | Action::ShrinkWidth);
                let order = self.surface(&mon).order.clone();
                let pos = order.iter().position(|&x| x == w).unwrap_or(0);
                let s = self.surface(&mon);
                let d = if grow { 0.05 } else { -0.05 };
                match eff {
                    Layout::BTree => {
                        s.tree.adjust(w, if width { Axis::H } else { Axis::V }, d);
                    }
                    Layout::Columns => {
                        let across = if width { s.cols.width_is_across() } else { !s.cols.width_is_across() };
                        s.cols.resize(w, across, grow);
                    }
                    Layout::Tile | Layout::ThreeColumn | Layout::Spiral | Layout::Quarter => {
                        // The master split runs along x when upright, along y when rotated.
                        let along_x = s.orient % 2 == 0;
                        if width == along_x {
                            let is_master = match eff {
                                Layout::Quarter => pos == 0 || (order.len() >= 4 && pos == 2),
                                _ => pos < s.masters.max(1),
                            };
                            let flipped = s.orient >= 2;
                            let sign = if is_master != flipped { 1.0 } else { -1.0 };
                            s.ratio = (s.ratio + sign * d).clamp(0.1, 0.9);
                        }
                    }
                    _ => {}
                }
                self.retile();
            }
            Action::IncMasters | Action::DecMasters => {
                let s = self.surface(&mon);
                if a == Action::IncMasters {
                    s.masters += 1;
                } else {
                    s.masters = s.masters.saturating_sub(1);
                }
                let m = s.masters;
                self.retile();
                return Feedback::Osd(format!("{m} in master"));
            }
            Action::ToggleFloat => {
                if let Some(c) = self.index_of(fg) {
                    let w = &mut self.wins[c];
                    w.floating = !w.floating;
                    let (now_floating, orig, h) = (w.floating, w.original, w.hwnd);
                    if now_floating {
                        win::place(h, orig);
                    }
                    self.retile();
                    return Feedback::Osd(if now_floating { "Floating" } else { "Tiled" }.into());
                }
            }
            Action::FloatAll => {
                let on_mon: Vec<usize> = (0..self.wins.len()).filter(|&i| self.wins[i].mon == mon).collect();
                let any_tiled = on_mon.iter().any(|&i| !self.wins[i].floating);
                for i in on_mon {
                    self.wins[i].floating = any_tiled;
                }
                self.retile();
                return Feedback::Osd(if any_tiled { "All floating" } else { "All tiled" }.into());
            }
            Action::NextLayout | Action::PrevLayout => {
                let cycle = self.cfg.cycle();
                let curl = self.layout_of(&mon);
                let n = cycle.len() as i32;
                let p = cycle.iter().position(|l| *l == curl).map(|p| p as i32).unwrap_or(-1);
                let d = if a == Action::NextLayout { 1 } else { -1 };
                let next = cycle[(((p + d) % n + n) % n) as usize];
                return self.set_layout(&mon, next);
            }
            Action::SetLayout(l) => return self.set_layout(&mon, l),
            Action::Rotate | Action::RotatePart => {
                let cw = a == Action::Rotate;
                let s = self.surface(&mon);
                let msg = match eff {
                    Layout::BTree => {
                        if cw {
                            s.tree.rotate_all();
                            "Rotated".to_string()
                        } else if let Some(w) = wid {
                            s.tree.toggle_split(w);
                            "Rotated part".to_string()
                        } else {
                            return Feedback::None;
                        }
                    }
                    Layout::Columns => {
                        s.cols.rotate(cw);
                        s.cols.direction_name().to_string()
                    }
                    Layout::Floating | Layout::Monocle => return Feedback::None,
                    _ => {
                        s.orient = if cw { (s.orient + 1) % 4 } else { (s.orient + 3) % 4 };
                        format!("Master {}", ["left", "top", "right", "bottom"][s.orient as usize])
                    }
                };
                self.retile();
                return Feedback::Osd(msg);
            }
            Action::MoveToPrevMonitor | Action::MoveToNextMonitor => {
                let d = if a == Action::MoveToNextMonitor { 1 } else { -1 };
                if let (Some(c), Some(m)) = (self.index_of(fg), self.monitor_by_list(&mon, d)) {
                    self.send_to_monitor(c, &m);
                }
            }
            Action::FocusPrevMonitor | Action::FocusNextMonitor => {
                let d = if a == Action::FocusNextMonitor { 1 } else { -1 };
                if let Some(m) = self.monitor_by_list(&mon, d) {
                    let best = self.focusable_on(&m.key).into_iter().max_by_key(|&i| self.wins[i].focus);
                    match best {
                        Some(j) => {
                            let h = self.wins[j].hwnd;
                            self.focus_window(h);
                        }
                        None => self.focus_empty_monitor(&m),
                    }
                }
            }
            Action::CloseWindow => {
                // Like Alt+F4 on the active window. Never the desktop or taskbar.
                if win::is_user_window(fg) {
                    win::close(fg);
                }
            }
            Action::Minimize => winops::minimize(fg),
            Action::ToggleMaximize => {
                if self.fullscreen.contains_key(&id(fg)) {
                    self.toggle_fullscreen(fg);
                }
                winops::toggle_maximize(fg);
            }
            Action::ToggleFullscreen => self.toggle_fullscreen(fg),
            Action::RestoreWindow => {
                if self.fullscreen.contains_key(&id(fg)) {
                    self.toggle_fullscreen(fg);
                } else if !fg.is_null() && win::maximized(fg) {
                    win::restore(fg);
                } else if !winops::restore_last_minimized() {
                    return Feedback::Osd("Nothing to restore".into());
                }
            }
            Action::KillWindow => {
                return Feedback::Osd(match winops::kill(fg) {
                    Ok(m) | Err(m) => m,
                });
            }
            Action::WindowMenu => winops::window_menu(fg),
            Action::MouseToFocus => {
                if !fg.is_null() {
                    let r = win::visual_rect(fg);
                    win::set_cursor(r.cx(), r.cy());
                }
            }
            Action::MouseToCenter => {
                if let Some(m) = win::monitors().into_iter().find(|m| m.key == mon) {
                    win::set_cursor(m.bounds.cx(), m.bounds.cy());
                }
            }
            Action::MoveToMonitor(d) => {
                if let Some(m) = self.monitor_in_dir(&mon, d) {
                    match self.index_of(fg) {
                        Some(c) => self.send_to_monitor(c, &m),
                        None if !fg.is_null() && win::is_app_window(fg) => {
                            let r = win::visual_rect(fg);
                            let (w, hh) = (r.w.min(m.work.w), r.h.min(m.work.h));
                            win::place(fg, Rect::new(m.work.x + (m.work.w - w) / 2, m.work.y + (m.work.h - hh) / 2, w, hh));
                        }
                        None => {}
                    }
                }
            }
            Action::CycleAppWindows(fwd) => winops::cycle_app_windows(fg, fwd),
            Action::TaskView => winops::task_view(),
            Action::GoToDesktop(n) => winops::go_to_desktop(n as usize),
            Action::NextDesktop => winops::cycle_desktop(true),
            Action::PrevDesktop => winops::cycle_desktop(false),
            Action::Retile => {
                self.rescan();
                self.retile();
                return Feedback::Osd("Retiled".into());
            }
        }
        Feedback::None
    }

    /// For the Settings window: each monitor and the layout it's using now.
    pub fn monitor_report(&mut self) -> Vec<(Monitor, Layout, usize)> {
        self.refresh_desktop();
        win::monitors()
            .into_iter()
            .map(|m| {
                let l = self.layout_of(&m.key);
                let n = self.tiled_on(&m.key).len();
                (m, l, n)
            })
            .collect()
    }
}
