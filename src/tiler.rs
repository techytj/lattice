//! The tiling state: which windows are managed, their order, and per-monitor layouts.

use crate::config::{Action, Config};
use crate::layout::{self, Layout, Params, Rect};
use crate::win::{self, Monitor};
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
}

#[derive(Clone)]
pub struct MonState {
    pub layout: Layout,
    pub ratio: f32,
    pub masters: usize,
}

pub struct Tiler {
    pub cfg: Config,
    pub enabled: bool,
    pub wins: Vec<Managed>,
    pub mons: HashMap<String, MonState>,
    pub drag: Option<(HWND, Rect)>,
}

/// What the UI layer should do after an action.
pub enum Feedback {
    None,
    Osd(String),
}

impl Tiler {
    pub fn new(cfg: Config, enabled: bool) -> Self {
        Tiler { cfg, enabled, wins: vec![], mons: HashMap::new(), drag: None }
    }

    fn mon_state(&mut self, key: &str) -> &mut MonState {
        let cfg = &self.cfg;
        self.mons.entry(key.to_string()).or_insert_with(|| MonState {
            layout: cfg.default_layout(),
            ratio: cfg.master_ratio,
            masters: cfg.master_count,
        })
    }

    pub fn layout_of(&mut self, key: &str) -> Layout {
        self.mon_state(key).layout
    }

    pub fn index_of(&self, h: HWND) -> Option<usize> {
        self.wins.iter().position(|w| w.hwnd == h)
    }

    // ------------------------------------------------------------ window set

    fn rule_hit(list: &[String], value: &str, substring: bool) -> bool {
        let v = value.to_ascii_lowercase();
        list.iter().any(|r| {
            let r = r.to_ascii_lowercase();
            if substring { !r.is_empty() && v.contains(&r) } else { r == v }
        })
    }

    /// Start managing `h` if it's an app window we haven't seen. Returns true if added.
    pub fn consider(&mut self, h: HWND) -> bool {
        if self.index_of(h).is_some() || !win::is_app_window(h) {
            return false;
        }
        let cls = win::class_name(h);
        let title = win::title(h);
        let exe = win::exe_name(h);
        let c = &self.cfg;
        if c.ignore_classes.iter().any(|x| *x == cls)
            || Self::rule_hit(&c.ignore_exes, &exe, false)
            || Self::rule_hit(&c.ignore_titles, &title, true)
        {
            return false;
        }
        let floating = !win::resizable(h)
            || c.float_classes.iter().any(|x| *x == cls)
            || Self::rule_hit(&c.float_exes, &exe, false)
            || Self::rule_hit(&c.float_titles, &title, true);
        let w = Managed {
            hwnd: h,
            mon: win::monitor_of_window(h),
            floating,
            tile: None,
            original: win::visual_rect(h),
            zoomed: win::maximized(h),
        };
        if self.cfg.new_window_as_master {
            self.wins.insert(0, w);
        } else {
            self.wins.push(w);
        }
        true
    }

    pub fn forget(&mut self, h: HWND) -> bool {
        let before = self.wins.len();
        self.wins.retain(|w| w.hwnd != h);
        self.wins.len() != before
    }

    /// Re-read every top-level window: pick up new ones, drop dead/hidden ones.
    pub fn rescan(&mut self) {
        self.wins.retain(|w| win::alive(w.hwnd) && win::visible(w.hwnd));
        // EnumWindows is topmost-first; add bottom-up so the front window ends up last
        // (and therefore in the stack, not stealing the master slot).
        for h in win::top_level_windows().into_iter().rev() {
            self.consider(h);
        }
    }

    /// Point windows on unplugged monitors at whatever monitor they now sit on.
    pub fn fix_monitors(&mut self, mons: &[Monitor]) {
        for w in &mut self.wins {
            if !mons.iter().any(|m| m.key == w.mon) {
                w.mon = win::monitor_of_window(w.hwnd);
            }
        }
    }

    // ------------------------------------------------------------ arranging

    fn tileable_now(w: &Managed) -> bool {
        !w.floating
            && win::alive(w.hwnd)
            && win::visible(w.hwnd)
            && !win::minimized(w.hwnd)
            && !win::maximized(w.hwnd)
            && !win::cloaked(w.hwnd)
    }

    fn focusable_now(w: &Managed) -> bool {
        win::alive(w.hwnd) && win::visible(w.hwnd) && !win::minimized(w.hwnd) && !win::cloaked(w.hwnd)
    }

    /// Indices into `wins` of the windows currently tiled on monitor `key`, in order.
    fn tiled_on(&self, key: &str) -> Vec<usize> {
        (0..self.wins.len()).filter(|&i| self.wins[i].mon == key && Self::tileable_now(&self.wins[i])).collect()
    }

    fn focusable_on(&self, key: &str) -> Vec<usize> {
        (0..self.wins.len()).filter(|&i| self.wins[i].mon == key && Self::focusable_now(&self.wins[i])).collect()
    }

    fn area(&self, m: &Monitor) -> Rect {
        let half_gap = (self.cfg.gap as f32 * m.scale / 2.0).round() as i32;
        let outer = (self.cfg.outer_gap as f32 * m.scale).round() as i32;
        // Inset by (outer - gap/2) here, then every tile by gap/2: edges get `outer`,
        // neighbours get `gap` between them.
        m.work.inset(outer - half_gap)
    }

    pub fn retile(&mut self) {
        if !self.enabled {
            return;
        }
        let mons = win::monitors();
        self.fix_monitors(&mons);
        for m in &mons {
            let st = self.mon_state(&m.key).clone();
            let idx = self.tiled_on(&m.key);
            if st.layout == Layout::Floating {
                continue;
            }
            let p = Params {
                ratio: st.ratio,
                masters: st.masters,
                stair_step: (self.cfg.stair_step as f32 * m.scale).round() as i32,
            };
            let rects = layout::arrange(st.layout, self.area(m), idx.len(), &p);
            let half_gap = (self.cfg.gap as f32 * m.scale / 2.0).round() as i32;
            for (i, r) in idx.iter().zip(rects) {
                let r = r.inset(half_gap);
                self.wins[*i].tile = Some(r);
                win::place(self.wins[*i].hwnd, r);
            }
        }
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
        let resized = (now.w - start.w).abs() > 2 || (now.h - start.h).abs() > 2;
        if self.wins[i].floating {
            self.wins[i].mon = win::monitor_of_window(h);
            return false;
        }
        let key = self.wins[i].mon.clone();
        if resized {
            let st = self.mon_state(&key).clone();
            if st.layout == Layout::Tile {
                if let Some(m) = win::monitors().into_iter().find(|m| m.key == key) {
                    let area = self.area(&m);
                    let pos = self.tiled_on(&key).iter().position(|&j| j == i).unwrap_or(0);
                    let edge = if pos < st.masters { now.right() } else { now.x };
                    let ratio = (edge - area.x) as f32 / area.w as f32;
                    self.mon_state(&key).ratio = ratio.clamp(0.1, 0.9);
                }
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
        if target_mon != key {
            self.wins[i].mon = target_mon;
            if let Some(j) = hit {
                let w = self.wins.remove(i);
                let j = if j > i { j - 1 } else { j };
                self.wins.insert(j, w);
            }
        } else if let Some(j) = hit {
            self.wins.swap(i, j);
        }
        true
    }

    /// Track maximize/restore so a restored window drops back into its tile.
    pub fn location_changed(&mut self, h: HWND) -> bool {
        let Some(i) = self.index_of(h) else { return false };
        let z = win::maximized(h);
        if z != self.wins[i].zoomed {
            self.wins[i].zoomed = z;
            return true;
        }
        false
    }

    // ------------------------------------------------------------ keyboard actions

    /// The monitor the user is working on: the focused window's, else the cursor's.
    pub fn active_monitor(&self) -> String {
        let fg = win::foreground();
        match self.index_of(fg) {
            Some(i) => self.wins[i].mon.clone(),
            None => {
                let (x, y) = win::cursor();
                win::monitor_of_point(x, y)
            }
        }
    }

    fn neighbour_monitor(&self, key: &str, delta: i32) -> Option<Monitor> {
        let mons = win::monitors();
        if mons.len() < 2 {
            return None;
        }
        let pos = mons.iter().position(|m| m.key == key)? as i32;
        let n = mons.len() as i32;
        Some(mons[((pos + delta) % n + n) as usize % n as usize].clone())
    }

    pub fn set_layout(&mut self, key: &str, l: Layout) -> Feedback {
        self.mon_state(key).layout = l;
        self.retile();
        Feedback::Osd(l.name().into())
    }

    pub fn act(&mut self, a: Action) -> Feedback {
        let key = self.active_monitor();
        let fg = win::foreground();
        let cur = self.index_of(fg);
        match a {
            Action::ToggleEnabled => unreachable!("handled by the app"),
            Action::FocusNext | Action::FocusPrev => {
                let list = self.focusable_on(&key);
                if list.is_empty() {
                    return Feedback::None;
                }
                let d = if a == Action::FocusNext { 1 } else { -1 };
                let pos = cur.and_then(|c| list.iter().position(|&j| j == c));
                let n = list.len() as i32;
                let next = match pos {
                    Some(p) => ((p as i32 + d) % n + n) % n,
                    None => 0,
                };
                win::focus(self.wins[list[next as usize]].hwnd);
            }
            Action::SwapNext | Action::SwapPrev => {
                let list = self.tiled_on(&key);
                if let Some(p) = cur.and_then(|c| list.iter().position(|&j| j == c)) {
                    let n = list.len() as i32;
                    let d = if a == Action::SwapNext { 1 } else { -1 };
                    let q = ((p as i32 + d) % n + n) % n;
                    self.wins.swap(list[p], list[q as usize]);
                    self.retile();
                }
            }
            Action::SetMaster => {
                let list = self.tiled_on(&key);
                if let (Some(c), Some(&first)) = (cur, list.first()) {
                    if list.contains(&c) && c != first {
                        let w = self.wins.remove(c);
                        self.wins.insert(first, w);
                        self.retile();
                    }
                }
            }
            Action::ShrinkMaster | Action::GrowMaster => {
                let d = if a == Action::GrowMaster { 0.05 } else { -0.05 };
                let st = self.mon_state(&key);
                st.ratio = (st.ratio + d).clamp(0.1, 0.9);
                self.retile();
            }
            Action::IncMasters | Action::DecMasters => {
                let st = self.mon_state(&key);
                if a == Action::IncMasters {
                    st.masters += 1;
                } else {
                    st.masters = st.masters.saturating_sub(1);
                }
                let m = st.masters;
                self.retile();
                return Feedback::Osd(format!("{m} in master"));
            }
            Action::ToggleFloat => {
                if let Some(c) = cur {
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
                let on_mon: Vec<usize> = (0..self.wins.len()).filter(|&i| self.wins[i].mon == key).collect();
                let any_tiled = on_mon.iter().any(|&i| !self.wins[i].floating);
                for i in on_mon {
                    self.wins[i].floating = any_tiled;
                }
                self.retile();
                return Feedback::Osd(if any_tiled { "All floating" } else { "All tiled" }.into());
            }
            Action::NextLayout | Action::PrevLayout => {
                let cycle = self.cfg.cycle();
                let curl = self.layout_of(&key);
                let n = cycle.len() as i32;
                let p = cycle.iter().position(|l| *l == curl).map(|p| p as i32).unwrap_or(-1);
                let d = if a == Action::NextLayout { 1 } else { -1 };
                let next = cycle[(((p + d) % n + n) % n) as usize];
                return self.set_layout(&key, next);
            }
            Action::SetLayout(l) => return self.set_layout(&key, l),
            Action::MoveToPrevMonitor | Action::MoveToNextMonitor => {
                let d = if a == Action::MoveToNextMonitor { 1 } else { -1 };
                if let (Some(c), Some(m)) = (cur, self.neighbour_monitor(&key, d)) {
                    self.wins[c].mon = m.key.clone();
                    if self.wins[c].floating || self.layout_of(&m.key) == Layout::Floating {
                        // Keep its size, centre it on the new monitor.
                        let r = win::visual_rect(self.wins[c].hwnd);
                        let (w, h) = (r.w.min(m.work.w), r.h.min(m.work.h));
                        win::place(
                            self.wins[c].hwnd,
                            Rect::new(m.work.x + (m.work.w - w) / 2, m.work.y + (m.work.h - h) / 2, w, h),
                        );
                    }
                    self.retile();
                    win::focus(fg);
                }
            }
            Action::FocusPrevMonitor | Action::FocusNextMonitor => {
                let d = if a == Action::FocusNextMonitor { 1 } else { -1 };
                if let Some(m) = self.neighbour_monitor(&key, d) {
                    match self.focusable_on(&m.key).first() {
                        Some(&j) => win::focus(self.wins[j].hwnd),
                        None => win::set_cursor(m.work.x + m.work.w / 2, m.work.y + m.work.h / 2),
                    }
                }
            }
            Action::Retile => {
                self.rescan();
                self.retile();
                return Feedback::Osd("Retiled".into());
            }
        }
        Feedback::None
    }
}
