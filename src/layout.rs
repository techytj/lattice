//! Pure layout maths: given an area and a window count, return one rectangle per window.
//! No Win32 here, so it's easy to reason about (and unit-test on any OS).

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
    pub fn inset(&self, d: i32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2 * d).max(1), (self.h - 2 * d).max(1))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    BTree,
    Columns,
    Tile,
    Monocle,
    ThreeColumn,
    Spiral,
    Spread,
    Stair,
    Quarter,
    Floating,
}

pub const ALL: [Layout; 10] = [
    Layout::BTree,
    Layout::Columns,
    Layout::Tile,
    Layout::Monocle,
    Layout::ThreeColumn,
    Layout::Spiral,
    Layout::Spread,
    Layout::Stair,
    Layout::Quarter,
    Layout::Floating,
];

impl Layout {
    pub fn name(self) -> &'static str {
        match self {
            Layout::BTree => "BTree",
            Layout::Columns => "Columns",
            Layout::Tile => "Tile",
            Layout::Monocle => "Monocle",
            Layout::ThreeColumn => "Three Column",
            Layout::Spiral => "Spiral",
            Layout::Spread => "Spread",
            Layout::Stair => "Stair",
            Layout::Quarter => "Quarter",
            Layout::Floating => "Floating",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Layout::BTree => "btree",
            Layout::Columns => "columns",
            Layout::Tile => "tile",
            Layout::Monocle => "monocle",
            Layout::ThreeColumn => "three_column",
            Layout::Spiral => "spiral",
            Layout::Spread => "spread",
            Layout::Stair => "stair",
            Layout::Quarter => "quarter",
            Layout::Floating => "floating",
        }
    }
    pub fn from_id(s: &str) -> Option<Layout> {
        let s = s.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        ALL.iter().copied().find(|l| {
            l.id() == s
                || (s == "threecolumn" && *l == Layout::ThreeColumn)
                || ((s == "binary_tree" || s == "binarytree") && *l == Layout::BTree)
        })
    }
    /// BTree and Columns keep their own per-monitor structure (see dwindle.rs / columns.rs).
    pub fn stateful(self) -> bool {
        matches!(self, Layout::BTree | Layout::Columns)
    }
    pub fn blurb(self) -> &'static str {
        match self {
            Layout::BTree => "Each new window splits the focused one along its longer side.",
            Layout::Columns => "Windows stack in columns; move them left or right to make new columns.",
            Layout::Tile => "One big master window, the rest stacked beside it.",
            Layout::Monocle => "Every window full size; switch between them.",
            Layout::ThreeColumn => "Master in the middle, stacks on both sides.",
            Layout::Spiral => "Each window takes half of the space that's left, spiralling in.",
            Layout::Spread => "Full-height windows fanned out across the screen.",
            Layout::Stair => "Overlapping windows cascading down and across.",
            Layout::Quarter => "Up to four windows in quarters.",
            Layout::Floating => "No tiling; windows stay where you put them.",
        }
    }
}

pub struct Params {
    pub ratio: f32,
    pub masters: usize,
    pub stair_step: i32,
}

/// Rotate a stateless layout's result: 0 = as designed (master left), 1 = master on top,
/// 2 = master right, 3 = master at the bottom.
pub fn arrange_oriented(layout: Layout, area: Rect, n: usize, p: &Params, orient: u8) -> Vec<Rect> {
    let o = orient % 4;
    let transposed = o == 1 || o == 3;
    let work = if transposed { Rect::new(0, 0, area.h, area.w) } else { Rect::new(0, 0, area.w, area.h) };
    arrange(layout, work, n, p)
        .into_iter()
        .map(|r| {
            let r = if transposed { Rect::new(r.y, r.x, r.h, r.w) } else { r };
            let r = match o {
                2 => Rect::new(area.w - r.right(), r.y, r.w, r.h),
                3 => Rect::new(r.x, area.h - r.bottom(), r.w, r.h),
                _ => r,
            };
            Rect::new(r.x + area.x, r.y + area.y, r.w, r.h)
        })
        .collect()
}

/// Split `r` along one axis by weights (gap-free; gaps are applied per tile later).
pub fn split_weighted(r: Rect, weights: &[f32], horizontal: bool) -> Vec<Rect> {
    let total: f32 = weights.iter().map(|w| w.max(0.01)).sum();
    let len = if horizontal { r.w } else { r.h };
    let mut out = Vec::with_capacity(weights.len());
    let mut acc = 0.0f32;
    let mut pos = 0;
    for (i, w) in weights.iter().enumerate() {
        acc += w.max(0.01);
        let end = if i == weights.len() - 1 { len } else { (len as f32 * acc / total).round() as i32 };
        out.push(if horizontal {
            Rect::new(r.x + pos, r.y, end - pos, r.h)
        } else {
            Rect::new(r.x, r.y + pos, r.w, end - pos)
        });
        pos = end;
    }
    out
}

// ---------------------------------------------------------------- geometry helpers

use crate::config::Dir;

impl Rect {
    pub fn cx(&self) -> i32 {
        self.x + self.w / 2
    }
    pub fn cy(&self) -> i32 {
        self.y + self.h / 2
    }
}

/// The candidate nearest to `from` in direction `dir`, preferring ones that line up
/// with it (overlap on the other axis). Works for tiles and for monitors alike.
pub fn neighbor<T: Copy>(from: Rect, cands: &[(T, Rect)], dir: Dir) -> Option<T> {
    let mut best: Option<((i32, i64, i32), T)> = None;
    for (id, c) in cands {
        let (ahead, gap, overlap, off) = match dir {
            Dir::Left => (c.cx() < from.cx() && c.x < from.x, from.x - c.right(), span(c.y, c.bottom(), from.y, from.bottom()), (c.cy() - from.cy()).abs()),
            Dir::Right => (c.cx() > from.cx() && c.right() > from.right(), c.x - from.right(), span(c.y, c.bottom(), from.y, from.bottom()), (c.cy() - from.cy()).abs()),
            Dir::Up => (c.cy() < from.cy() && c.y < from.y, from.y - c.bottom(), span(c.x, c.right(), from.x, from.right()), (c.cx() - from.cx()).abs()),
            Dir::Down => (c.cy() > from.cy() && c.bottom() > from.bottom(), c.y - from.bottom(), span(c.x, c.right(), from.x, from.right()), (c.cx() - from.cx()).abs()),
        };
        if !ahead {
            continue;
        }
        let key = (if overlap > 0 { 0 } else { 1 }, gap.max(0) as i64, off);
        if best.as_ref().is_none_or(|(k, _)| key < *k) {
            best = Some((key, *id));
        }
    }
    best.map(|(_, id)| id)
}

fn span(a0: i32, a1: i32, b0: i32, b1: i32) -> i32 {
    a1.min(b1) - a0.max(b0)
}

/// Split `r` into `n` equal rows (vertical stack).
fn rows(r: Rect, n: usize) -> Vec<Rect> {
    if n == 0 {
        return vec![];
    }
    let mut out = Vec::with_capacity(n);
    let mut y = r.y;
    for i in 0..n {
        let next = r.y + (r.h as i64 * (i as i64 + 1) / n as i64) as i32;
        out.push(Rect::new(r.x, y, r.w, next - y));
        y = next;
    }
    out
}

fn split_w(r: Rect, ratio: f32) -> (Rect, Rect) {
    let lw = (r.w as f32 * ratio).round() as i32;
    (Rect::new(r.x, r.y, lw, r.h), Rect::new(r.x + lw, r.y, r.w - lw, r.h))
}

fn split_h(r: Rect, ratio: f32) -> (Rect, Rect) {
    let th = (r.h as f32 * ratio).round() as i32;
    (Rect::new(r.x, r.y, r.w, th), Rect::new(r.x, r.y + th, r.w, r.h - th))
}

/// Returns one rect per window, in window order. `Floating` returns an empty vec.
pub fn arrange(layout: Layout, area: Rect, n: usize, p: &Params) -> Vec<Rect> {
    if n == 0 {
        return vec![];
    }
    let ratio = p.ratio.clamp(0.1, 0.9);
    match layout {
        Layout::Floating | Layout::BTree | Layout::Columns => vec![],
        Layout::Monocle => vec![area; n],
        Layout::Tile => {
            let m = p.masters.min(n);
            if m == 0 || m == n {
                return rows(area, n);
            }
            let (left, right) = split_w(area, ratio);
            let mut v = rows(left, m);
            v.extend(rows(right, n - m));
            v
        }
        Layout::ThreeColumn => {
            let m = p.masters.max(1).min(n);
            let stack = n - m;
            if stack == 0 {
                return rows(area, n);
            }
            if stack == 1 {
                let (left, right) = split_w(area, ratio);
                let mut v = rows(left, m);
                v.push(right);
                return v;
            }
            let cw = (area.w as f32 * ratio).round() as i32;
            let side = (area.w - cw) / 2;
            let left = Rect::new(area.x, area.y, side, area.h);
            let center = Rect::new(area.x + side, area.y, cw, area.h);
            let right = Rect::new(area.x + side + cw, area.y, area.w - side - cw, area.h);
            let n_right = stack.div_ceil(2);
            let mut v = rows(center, m);
            v.extend(rows(right, n_right));
            v.extend(rows(left, stack - n_right));
            v
        }
        Layout::Spiral => {
            let mut v = Vec::with_capacity(n);
            let mut rest = area;
            for i in 0..n {
                if i == n - 1 {
                    v.push(rest);
                    break;
                }
                let r = if i == 0 { ratio } else { 0.5 };
                let (take, remain) = match i % 4 {
                    0 => split_w(rest, r),
                    1 => split_h(rest, r),
                    2 => {
                        let (a, b) = split_w(rest, 1.0 - r);
                        (b, a)
                    }
                    _ => {
                        let (a, b) = split_h(rest, 1.0 - r);
                        (b, a)
                    }
                };
                v.push(take);
                rest = remain;
            }
            v
        }
        Layout::Spread => {
            if n == 1 {
                return vec![area];
            }
            let spread = area.w as f32 * 0.4;
            let step = (spread / (n - 1) as f32).min(area.w as f32 * 0.1).round() as i32;
            let w = area.w - step * (n as i32 - 1);
            (0..n).map(|i| Rect::new(area.x + step * i as i32, area.y, w, area.h)).collect()
        }
        Layout::Stair => {
            let max_step = (area.w.min(area.h) / 3) / (n as i32).max(1);
            let s = p.stair_step.min(max_step).max(4);
            let k = n as i32 - 1;
            (0..n)
                .map(|i| {
                    let i = i as i32;
                    Rect::new(area.x + i * s, area.y + i * s, area.w - k * s, area.h - k * s)
                })
                .collect()
        }
        Layout::Quarter => {
            let (left, right) = split_w(area, ratio);
            match n {
                1 => vec![area],
                2 => vec![left, right],
                3 => {
                    let (rt, rb) = split_h(right, 0.5);
                    vec![left, rt, rb]
                }
                _ => {
                    let (lt, lb) = split_h(left, 0.5);
                    let (rt, rb) = split_h(right, 0.5);
                    let mut v = vec![lt, rt, lb];
                    // Extra windows share the last quarter, like Krohnkite.
                    v.extend(std::iter::repeat(rb).take(n - 3));
                    v
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p() -> Params {
        Params { ratio: 0.5, masters: 1, stair_step: 32 }
    }
    #[test]
    fn tile_covers_area() {
        let a = Rect::new(0, 0, 1000, 600);
        let v = arrange(Layout::Tile, a, 3, &p());
        assert_eq!(v[0], Rect::new(0, 0, 500, 600));
        assert_eq!(v[1], Rect::new(500, 0, 500, 300));
        assert_eq!(v[2], Rect::new(500, 300, 500, 300));
    }
    #[test]
    fn neighbors_across_monitors() {
        // Three monitors: left, centre (primary), and one above the centre.
        let mons = [(0, Rect::new(-1920, 0, 1920, 1080)), (1, Rect::new(0, 0, 2560, 1440)), (2, Rect::new(0, -1080, 1920, 1080))];
        let centre = mons[1].1;
        assert_eq!(neighbor(centre, &mons, Dir::Left), Some(0));
        assert_eq!(neighbor(centre, &mons, Dir::Up), Some(2));
        assert_eq!(neighbor(centre, &mons, Dir::Right), None);
        assert_eq!(neighbor(mons[0].1, &mons, Dir::Right), Some(1));
        assert_eq!(neighbor(mons[2].1, &mons, Dir::Down), Some(1));
    }
    #[test]
    fn neighbors_prefer_aligned_tiles() {
        // Master left, two stacked right: from the bottom-right tile, Up is the top-right one.
        let t = [(0, Rect::new(0, 0, 500, 600)), (1, Rect::new(500, 0, 500, 300)), (2, Rect::new(500, 300, 500, 300))];
        assert_eq!(neighbor(t[2].1, &t, Dir::Up), Some(1));
        assert_eq!(neighbor(t[2].1, &t, Dir::Left), Some(0));
        assert_eq!(neighbor(t[0].1, &t, Dir::Right), Some(1));
        assert_eq!(neighbor(t[1].1, &t, Dir::Down), Some(2));
    }
    #[test]
    fn orientation_flips_master() {
        let a = Rect::new(100, 50, 1000, 600);
        let r = arrange_oriented(Layout::Tile, a, 2, &p(), 2);
        assert_eq!(r[0], Rect::new(600, 50, 500, 600)); // master on the right
        let r = arrange_oriented(Layout::Tile, a, 2, &p(), 1);
        assert_eq!(r[0], Rect::new(100, 50, 1000, 300)); // master on top
    }
    #[test]
    fn every_layout_returns_n() {
        let a = Rect::new(0, 0, 1920, 1080);
        for l in ALL {
            for n in 1..9 {
                let v = arrange(l, a, n, &p());
                if l == Layout::Floating || l.stateful() {
                    assert!(v.is_empty());
                } else {
                    assert_eq!(v.len(), n, "{l:?} n={n}");
                    assert!(v.iter().all(|r| r.w > 0 && r.h > 0), "{l:?} n={n}");
                }
            }
        }
    }
}
