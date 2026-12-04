//! BTree layout: a binary "dwindle" tree, following Krohnkite's BinaryTreeLayout.
//!
//! - A new window splits the most recently focused one, side by side if that tile is
//!   wider than tall, otherwise top and bottom.
//! - Splits stay "automatic" (re-pick their direction from the tile's shape) until you
//!   rotate them, which locks the direction.
//! - Resizing nudges the ratio of the nearest enclosing split along that axis.

use crate::layout::Rect;

pub type Id = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    H, // children side by side
    V, // children stacked
}

impl Axis {
    fn flip(self) -> Axis {
        if self == Axis::H { Axis::V } else { Axis::H }
    }
    fn of(r: Rect) -> Axis {
        if r.w >= r.h { Axis::H } else { Axis::V }
    }
}

#[derive(Clone, Debug)]
enum Node {
    Leaf(Id),
    Split {
        locked: Option<Axis>,
        /// Direction used at the last layout pass (what the user sees).
        eff: Axis,
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct Dwindle {
    root: Option<Node>,
}

enum Found {
    No,
    Yes,
    Done,
}

impl Node {
    fn contains(&self, id: Id) -> bool {
        match self {
            Node::Leaf(x) => *x == id,
            Node::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }
    fn ids(&self, out: &mut Vec<Id>) {
        match self {
            Node::Leaf(x) => out.push(*x),
            Node::Split { a, b, .. } => {
                a.ids(out);
                b.ids(out);
            }
        }
    }
    fn remove(self, id: Id) -> Option<Node> {
        match self {
            Node::Leaf(x) if x == id => None,
            Node::Leaf(_) => Some(self),
            Node::Split { locked, eff, ratio, a, b } => match (a.remove(id), b.remove(id)) {
                (None, Some(n)) | (Some(n), None) => Some(n),
                (Some(a), Some(b)) => Some(Node::Split { locked, eff, ratio, a: Box::new(a), b: Box::new(b) }),
                (None, None) => None,
            },
        }
    }
    fn insert_at(self, anchor: Id, new: Id, before: bool, locked: Option<Axis>) -> Node {
        match self {
            Node::Leaf(x) if x == anchor => {
                let (a, b) = if before { (Node::Leaf(new), Node::Leaf(x)) } else { (Node::Leaf(x), Node::Leaf(new)) };
                Node::Split { locked, eff: locked.unwrap_or(Axis::H), ratio: 0.5, a: Box::new(a), b: Box::new(b) }
            }
            Node::Leaf(_) => self,
            Node::Split { locked: l, eff, ratio, a, b } => Node::Split {
                locked: l,
                eff,
                ratio,
                a: Box::new(a.insert_at(anchor, new, before, locked)),
                b: Box::new(b.insert_at(anchor, new, before, locked)),
            },
        }
    }
    fn layout(&mut self, r: Rect, out: &mut Vec<(Id, Rect)>) {
        match self {
            Node::Leaf(x) => out.push((*x, r)),
            Node::Split { locked, eff, ratio, a, b } => {
                *eff = locked.unwrap_or(Axis::of(r));
                let (ra, rb) = if *eff == Axis::H {
                    let w = (r.w as f32 * *ratio).round() as i32;
                    (Rect::new(r.x, r.y, w, r.h), Rect::new(r.x + w, r.y, r.w - w, r.h))
                } else {
                    let h = (r.h as f32 * *ratio).round() as i32;
                    (Rect::new(r.x, r.y, r.w, h), Rect::new(r.x, r.y + h, r.w, r.h - h))
                };
                a.layout(ra, out);
                b.layout(rb, out);
            }
        }
    }
    /// Flip the split that directly holds `id`.
    fn toggle_parent(&mut self, id: Id) -> bool {
        if let Node::Split { locked, eff, a, b, .. } = self {
            let direct = matches!(**a, Node::Leaf(x) if x == id) || matches!(**b, Node::Leaf(x) if x == id);
            if direct {
                *locked = Some(eff.flip());
                *eff = eff.flip();
                return true;
            }
            return a.toggle_parent(id) || b.toggle_parent(id);
        }
        false
    }
    fn rotate_all(&mut self) {
        if let Node::Split { locked, eff, a, b, .. } = self {
            *locked = Some(eff.flip());
            *eff = eff.flip();
            a.rotate_all();
            b.rotate_all();
        }
    }
    fn adjust(&mut self, id: Id, axis: Axis, dr: f32) -> Found {
        match self {
            Node::Leaf(x) => {
                if *x == id { Found::Yes } else { Found::No }
            }
            Node::Split { eff, ratio, a, b, .. } => {
                for (child, sign) in [(a, 1.0f32), (b, -1.0f32)] {
                    match child.adjust(id, axis, dr) {
                        Found::Done => return Found::Done,
                        Found::Yes if *eff == axis => {
                            *ratio = (*ratio + sign * dr).clamp(0.1, 0.9);
                            return Found::Done;
                        }
                        Found::Yes => return Found::Yes,
                        Found::No => {}
                    }
                }
                Found::No
            }
        }
    }
    fn swap_ids(&mut self, x: Id, y: Id) {
        match self {
            Node::Leaf(v) => {
                if *v == x {
                    *v = y
                } else if *v == y {
                    *v = x
                }
            }
            Node::Split { a, b, .. } => {
                a.swap_ids(x, y);
                b.swap_ids(x, y);
            }
        }
    }
}

impl Dwindle {
    pub fn contains(&self, id: Id) -> bool {
        self.root.as_ref().is_some_and(|r| r.contains(id))
    }
    pub fn ids(&self) -> Vec<Id> {
        let mut v = vec![];
        if let Some(r) = &self.root {
            r.ids(&mut v);
        }
        v
    }
    pub fn remove(&mut self, id: Id) {
        self.root = self.root.take().and_then(|r| r.remove(id));
    }
    /// Insert `new` beside `anchor` (or as the root if the tree is empty / anchor missing).
    pub fn insert(&mut self, new: Id, anchor: Option<Id>, before: bool, locked: Option<Axis>) {
        if self.contains(new) {
            return;
        }
        self.root = Some(match (self.root.take(), anchor) {
            (None, _) => Node::Leaf(new),
            (Some(r), Some(a)) if r.contains(a) => r.insert_at(a, new, before, locked),
            (Some(r), _) => {
                // No usable anchor: split the whole tree.
                Node::Split { locked, eff: Axis::H, ratio: 0.5, a: Box::new(r), b: Box::new(Node::Leaf(new)) }
            }
        });
    }
    /// Keep the tree in step with the windows actually tiled now. New windows split the
    /// most recently focused window (`focus_rank`: higher = more recent), like Krohnkite.
    pub fn sync(&mut self, tiled: &[Id], focus_rank: impl Fn(Id) -> u64, first: bool) {
        for id in self.ids() {
            if !tiled.contains(&id) {
                self.remove(id);
            }
        }
        let mut last: Option<Id> = None;
        for &id in tiled {
            if self.contains(id) {
                continue;
            }
            let anchor = last.or_else(|| self.ids().into_iter().max_by_key(|&x| focus_rank(x)));
            self.insert(id, anchor, first, None);
            last = Some(id);
        }
    }
    pub fn geometry(&mut self, area: Rect) -> Vec<(Id, Rect)> {
        let mut out = vec![];
        if let Some(r) = &mut self.root {
            r.layout(area, &mut out);
        }
        out
    }
    pub fn toggle_split(&mut self, id: Id) -> bool {
        self.root.as_mut().is_some_and(|r| r.toggle_parent(id))
    }
    pub fn rotate_all(&mut self) {
        if let Some(r) = &mut self.root {
            r.rotate_all();
        }
    }
    /// Grow (dr > 0) or shrink the window along `axis`.
    pub fn adjust(&mut self, id: Id, axis: Axis, dr: f32) -> bool {
        self.root.as_mut().is_some_and(|r| matches!(r.adjust(id, axis, dr), Found::Done))
    }
    /// Move `id` next to `target`, on the given side, with a locked split.
    pub fn move_beside(&mut self, id: Id, target: Id, before: bool, axis: Axis) -> bool {
        if id == target || !self.contains(id) || !self.contains(target) {
            return false;
        }
        self.remove(id);
        self.insert(id, Some(target), before, Some(axis));
        true
    }
    pub fn swap(&mut self, x: Id, y: Id) {
        if let Some(r) = &mut self.root {
            r.swap_ids(x, y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn area() -> Rect {
        Rect::new(0, 0, 1600, 900)
    }
    fn geo(t: &mut Dwindle) -> std::collections::HashMap<Id, Rect> {
        t.geometry(area()).into_iter().collect()
    }

    #[test]
    fn splits_longer_side_like_krohnkite() {
        let mut t = Dwindle::default();
        // Windows opened one by one, each focused as it opens.
        t.sync(&[1], |_| 0, false);
        t.sync(&[1, 2], |x| x as u64, false);
        t.sync(&[1, 2, 3], |x| x as u64, false);
        let g = geo(&mut t);
        assert_eq!(g[&1], Rect::new(0, 0, 800, 900)); // first split: side by side
        assert_eq!(g[&2], Rect::new(800, 0, 800, 450)); // 2 was focused and taller → stacked
        assert_eq!(g[&3], Rect::new(800, 450, 800, 450));
    }

    #[test]
    fn remove_collapses_and_rotate_part_flips() {
        let mut t = Dwindle::default();
        t.sync(&[1, 2, 3], |x| x as u64, false);
        t.sync(&[1, 3], |x| x as u64, false);
        let g = geo(&mut t);
        assert_eq!(g.len(), 2);
        assert_eq!(g[&3].w, 800);
        assert!(t.toggle_split(3));
        let g = geo(&mut t);
        assert_eq!(g[&1], Rect::new(0, 0, 1600, 450));
    }

    #[test]
    fn resize_moves_the_right_split() {
        let mut t = Dwindle::default();
        t.sync(&[1, 2], |x| x as u64, false);
        geo(&mut t);
        assert!(t.adjust(1, Axis::H, 0.1));
        assert_eq!(geo(&mut t)[&1].w, 960);
        assert!(t.adjust(2, Axis::H, 0.1)); // growing the right one shrinks the left
        assert_eq!(geo(&mut t)[&1].w, 800);
        assert!(!t.adjust(1, Axis::V, 0.1)); // no vertical split to move
    }

    #[test]
    fn move_beside_relocates() {
        let mut t = Dwindle::default();
        t.sync(&[1, 2, 3], |x| x as u64, false);
        geo(&mut t);
        assert!(t.move_beside(3, 1, true, Axis::H)); // put 3 left of 1
        let g = geo(&mut t);
        assert!(g[&3].x < g[&1].x);
        assert_eq!(t.ids().len(), 3);
    }
}
