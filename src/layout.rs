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
    Tile,
    Monocle,
    ThreeColumn,
    Spiral,
    Spread,
    Stair,
    Quarter,
    Floating,
}

pub const ALL: [Layout; 8] = [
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
        ALL.iter().copied().find(|l| l.id() == s || (s == "threecolumn" && *l == Layout::ThreeColumn))
    }
}

pub struct Params {
    pub ratio: f32,
    pub masters: usize,
    pub stair_step: i32,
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
        Layout::Floating => vec![],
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
    fn every_layout_returns_n() {
        let a = Rect::new(0, 0, 1920, 1080);
        for l in ALL {
            for n in 1..9 {
                let v = arrange(l, a, n, &p());
                if l == Layout::Floating {
                    assert!(v.is_empty());
                } else {
                    assert_eq!(v.len(), n, "{l:?} n={n}");
                    assert!(v.iter().all(|r| r.w > 0 && r.h > 0), "{l:?} n={n}");
                }
            }
        }
    }
}
