//! Columns layout, following Krohnkite's ColumnsLayout.
//!
//! Windows live in columns. New windows join the column you last focused (or, with a
//! fixed column count, fill new columns first and then the shortest one). Moving a window
//! sideways takes it to the next column, or makes a new column at the edge.
//! Rotate turns columns into rows and back; resizing changes column or row weights.

use crate::config::Dir;
use crate::dwindle::Id;
use crate::layout::{split_weighted, Rect};

#[derive(Clone, Debug)]
struct Column {
    ids: Vec<Id>,
    weight: f32,
    rows: Vec<f32>,
}

impl Column {
    fn new(id: Id) -> Column {
        Column { ids: vec![id], weight: 1.0, rows: vec![1.0] }
    }
    fn push(&mut self, id: Id, at: usize) {
        let at = at.min(self.ids.len());
        self.ids.insert(at, id);
        self.rows.insert(at, 1.0);
    }
    fn remove_at(&mut self, i: usize) -> Id {
        self.rows.remove(i);
        self.ids.remove(i)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Columns {
    cols: Vec<Column>,
    /// 0 = columns left→right, 1 = rows top→bottom, 2 = columns right→left, 3 = rows bottom→top.
    pub direction: u8,
}

impl Columns {
    fn find(&self, id: Id) -> Option<(usize, usize)> {
        self.cols.iter().enumerate().find_map(|(c, col)| col.ids.iter().position(|&x| x == id).map(|r| (c, r)))
    }

    pub fn ids(&self) -> Vec<Id> {
        self.cols.iter().flat_map(|c| c.ids.iter().copied()).collect()
    }

    /// Bring the structure in line with what's tiled now.
    pub fn sync(&mut self, tiled: &[Id], focus_rank: impl Fn(Id) -> u64, fixed_cols: usize) {
        for col in &mut self.cols {
            let mut i = 0;
            while i < col.ids.len() {
                if tiled.contains(&col.ids[i]) {
                    i += 1;
                } else {
                    col.remove_at(i);
                }
            }
        }
        self.cols.retain(|c| !c.ids.is_empty());
        for &id in tiled {
            if self.find(id).is_some() {
                continue;
            }
            if self.cols.is_empty() || (fixed_cols > 0 && self.cols.len() < fixed_cols) {
                self.cols.push(Column::new(id));
                continue;
            }
            let target = if fixed_cols > 0 {
                (0..self.cols.len()).min_by_key(|&c| self.cols[c].ids.len()).unwrap_or(0)
            } else {
                // The column holding the most recently focused window.
                (0..self.cols.len())
                    .max_by_key(|&c| self.cols[c].ids.iter().map(|&x| focus_rank(x)).max().unwrap_or(0))
                    .unwrap_or(0)
            };
            let len = self.cols[target].ids.len();
            self.cols[target].push(id, len);
        }
    }

    fn horizontal(&self) -> bool {
        self.direction % 2 == 0
    }

    fn ordered(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.cols.len()).collect();
        if self.direction >= 2 {
            v.reverse();
        }
        v
    }

    pub fn geometry(&self, area: Rect) -> Vec<(Id, Rect)> {
        let order = self.ordered();
        let weights: Vec<f32> = order.iter().map(|&c| self.cols[c].weight).collect();
        let col_rects = split_weighted(area, &weights, self.horizontal());
        let mut out = vec![];
        for (k, &c) in order.iter().enumerate() {
            let col = &self.cols[c];
            let mut rows = split_weighted(col_rects[k], &col.rows, !self.horizontal());
            if self.direction >= 2 {
                rows.reverse();
            }
            out.extend(col.ids.iter().copied().zip(rows));
        }
        out
    }

    /// Which way is "across columns" vs "along a column" for this direction, and whether
    /// moving in `dir` goes to a higher column index.
    fn classify(&self, dir: Dir) -> (bool, bool) {
        let across = match dir {
            Dir::Left | Dir::Right => self.horizontal(),
            Dir::Up | Dir::Down => !self.horizontal(),
        };
        let forward = matches!(dir, Dir::Right | Dir::Down);
        let forward = if self.direction >= 2 { !forward } else { forward };
        (across, forward)
    }

    /// Krohnkite's Move Left/Right/Up/Down. Returns false if nothing could move
    /// (the caller may then send the window to the next monitor).
    pub fn move_window(&mut self, id: Id, dir: Dir) -> bool {
        let Some((c, r)) = self.find(id) else { return false };
        let (across, forward) = self.classify(dir);
        if !across {
            let len = self.cols[c].ids.len();
            let nr = if forward { r + 1 } else { r.wrapping_sub(1) };
            if nr >= len {
                return false;
            }
            self.cols[c].ids.swap(r, nr);
            self.cols[c].rows.swap(r, nr);
            return true;
        }
        let last = self.cols.len() - 1;
        let at_edge = if forward { c == last } else { c == 0 };
        if at_edge && self.cols[c].ids.len() < 2 {
            return false;
        }
        self.cols[c].remove_at(r);
        if at_edge {
            let col = Column::new(id);
            if forward {
                self.cols.push(col);
            } else {
                self.cols.insert(0, col);
            }
        } else {
            let t = if forward { c + 1 } else { c - 1 };
            self.cols[t].push(id, r);
        }
        self.cols.retain(|c| !c.ids.is_empty());
        true
    }

    /// Resize along the column axis (`across` = true) or within the column.
    pub fn resize(&mut self, id: Id, across: bool, grow: bool) -> bool {
        let Some((c, r)) = self.find(id) else { return false };
        let f = if grow { 1.15 } else { 1.0 / 1.15 };
        if across {
            if self.cols.len() < 2 {
                return false;
            }
            self.cols[c].weight = (self.cols[c].weight * f).clamp(0.15, 8.0);
        } else {
            if self.cols[c].ids.len() < 2 {
                return false;
            }
            self.cols[c].rows[r] = (self.cols[c].rows[r] * f).clamp(0.15, 8.0);
        }
        true
    }

    /// Is a width change "across columns" for the current direction?
    pub fn width_is_across(&self) -> bool {
        self.horizontal()
    }

    pub fn rotate(&mut self, clockwise: bool) {
        self.direction = if clockwise { (self.direction + 1) % 4 } else { (self.direction + 3) % 4 };
    }

    pub fn direction_name(&self) -> &'static str {
        ["Columns →", "Rows ↓", "Columns ←", "Rows ↑"][self.direction as usize % 4]
    }

    pub fn swap(&mut self, x: Id, y: Id) {
        if let (Some((cx, rx)), Some((cy, ry))) = (self.find(x), self.find(y)) {
            self.cols[cx].ids[rx] = y;
            self.cols[cy].ids[ry] = x;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn area() -> Rect {
        Rect::new(0, 0, 1200, 900)
    }
    #[test]
    fn new_windows_join_focused_column_then_split_out() {
        let mut c = Columns::default();
        c.sync(&[1, 2, 3], |x| x as u64, 0);
        let g = c.geometry(area());
        assert!(g.iter().all(|(_, r)| r.w == 1200)); // one column, stacked
        assert!(c.move_window(3, Dir::Right)); // new column on the right
        let g: std::collections::HashMap<_, _> = c.geometry(area()).into_iter().collect();
        assert_eq!(g[&3], Rect::new(600, 0, 600, 900));
        assert_eq!(g[&1], Rect::new(0, 0, 600, 450));
        assert!(!c.move_window(3, Dir::Right)); // alone at the edge: nothing to do
        assert!(c.move_window(3, Dir::Left)); // back into the first column
        assert_eq!(c.cols.len(), 1);
    }
    #[test]
    fn fixed_column_count_fills_then_balances() {
        let mut c = Columns::default();
        c.sync(&[1, 2, 3, 4, 5], |_| 0, 3);
        assert_eq!(c.cols.len(), 3);
        assert_eq!(c.cols.iter().map(|k| k.ids.len()).collect::<Vec<_>>(), vec![2, 2, 1]);
    }
    #[test]
    fn rotate_to_rows() {
        let mut c = Columns::default();
        c.sync(&[1, 2], |_| 0, 2);
        c.rotate(true);
        let g: std::collections::HashMap<_, _> = c.geometry(area()).into_iter().collect();
        assert_eq!(g[&1], Rect::new(0, 0, 1200, 450));
        assert_eq!(g[&2], Rect::new(0, 450, 1200, 450));
    }
}
