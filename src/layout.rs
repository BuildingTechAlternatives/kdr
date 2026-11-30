//! Split layout per workspace: a binary tree of panes (tab ids) with ratios.

use ratatui::layout::Rect;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    /// side by side
    Row,
    /// stacked
    Col,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

#[derive(Clone, Debug)]
pub enum Node {
    Leaf(u64),
    Split { dir: Dir, ratio: f32, a: Box<Node>, b: Box<Node> },
}

/// A divider between two subtrees: where it is and which split it belongs to.
pub struct Divider {
    pub path: Vec<bool>,
    pub dir: Dir,
    pub rect: Rect,
    pub parent: Rect,
}

impl Node {
    pub fn leaves(&self) -> Vec<u64> {
        match self {
            Node::Leaf(id) => vec![*id],
            Node::Split { a, b, .. } => { let mut v = a.leaves(); v.extend(b.leaves()); v }
        }
    }

    pub fn contains(&self, id: u64) -> bool {
        match self {
            Node::Leaf(x) => *x == id,
            Node::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }

    /// Remove a pane; its sibling takes the parent's place. None when the tree is now empty.
    pub fn remove(self, id: u64) -> Option<Node> {
        match self {
            Node::Leaf(x) => (x != id).then_some(Node::Leaf(x)),
            Node::Split { dir, ratio, a, b } => match (a.remove(id), b.remove(id)) {
                (Some(a), Some(b)) => Some(Node::Split { dir, ratio, a: Box::new(a), b: Box::new(b) }),
                (Some(n), None) | (None, Some(n)) => Some(n),
                (None, None) => None,
            },
        }
    }

    /// Put `new` next to pane `target` on `side` (Center swaps the two).
    pub fn insert(self, target: u64, new: u64, side: Side) -> Node {
        match self {
            Node::Leaf(x) if x == target => {
                let (dir, first) = match side {
                    Side::Left => (Dir::Row, true),
                    Side::Right => (Dir::Row, false),
                    Side::Top => (Dir::Col, true),
                    Side::Bottom => (Dir::Col, false),
                    Side::Center => return Node::Leaf(new),
                };
                let (a, b) = if first { (new, x) } else { (x, new) };
                Node::Split { dir, ratio: 0.5, a: Box::new(Node::Leaf(a)), b: Box::new(Node::Leaf(b)) }
            }
            Node::Leaf(x) => Node::Leaf(x),
            Node::Split { dir, ratio, a, b } => Node::Split {
                dir, ratio,
                a: Box::new(a.insert(target, new, side)),
                b: Box::new(b.insert(target, new, side)),
            },
        }
    }

    /// Exchange two panes.
    pub fn swap(self, x: u64, y: u64) -> Node {
        match self {
            Node::Leaf(id) if id == x => Node::Leaf(y),
            Node::Leaf(id) if id == y => Node::Leaf(x),
            Node::Leaf(id) => Node::Leaf(id),
            Node::Split { dir, ratio, a, b } => Node::Split { dir, ratio, a: Box::new(a.swap(x, y)), b: Box::new(b.swap(x, y)) },
        }
    }

    /// Turn the split that directly holds pane `id`: side by side ↔ stacked.
    pub fn rotate(&mut self, id: u64) -> bool {
        if let Node::Split { dir, a, b, .. } = self {
            let holds = matches!(**a, Node::Leaf(x) if x == id) || matches!(**b, Node::Leaf(x) if x == id);
            if holds {
                *dir = if *dir == Dir::Row { Dir::Col } else { Dir::Row };
                return true;
            }
            return a.rotate(id) || b.rotate(id);
        }
        false
    }

    /// Direction of the split directly holding pane `id` (None when it fills the stage).
    pub fn parent_dir(&self, id: u64) -> Option<Dir> {
        if let Node::Split { dir, a, b, .. } = self {
            if matches!(**a, Node::Leaf(x) if x == id) || matches!(**b, Node::Leaf(x) if x == id) {
                return Some(*dir);
            }
            return a.parent_dir(id).or_else(|| b.parent_dir(id));
        }
        None
    }

    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        if let Node::Split { ratio: r, a, b, .. } = self {
            match path.split_first() {
                None => *r = ratio.clamp(0.12, 0.88),
                Some((false, rest)) => a.set_ratio(rest, ratio),
                Some((true, rest)) => b.set_ratio(rest, ratio),
            }
        }
    }

    /// Pane rectangles (one-cell gap between panes) and the dividers between them.
    pub fn layout(&self, area: Rect) -> (Vec<(u64, Rect)>, Vec<Divider>) {
        let mut panes = Vec::new();
        let mut dividers = Vec::new();
        self.walk(area, &mut Vec::new(), &mut panes, &mut dividers);
        (panes, dividers)
    }

    fn walk(&self, area: Rect, path: &mut Vec<bool>, panes: &mut Vec<(u64, Rect)>, dividers: &mut Vec<Divider>) {
        match self {
            Node::Leaf(id) => panes.push((*id, area)),
            Node::Split { dir, ratio, a, b } => {
                let (ra, gap, rb) = match dir {
                    Dir::Row => {
                        let w = area.width.saturating_sub(1);
                        let aw = ((w as f32 * ratio).round() as u16).clamp(1.min(w), w.saturating_sub(1).max(1));
                        (Rect { width: aw, ..area },
                         Rect { x: area.x + aw, width: 1.min(area.width), ..area },
                         Rect { x: area.x + aw + 1, width: w.saturating_sub(aw), ..area })
                    }
                    Dir::Col => {
                        let h = area.height.saturating_sub(1);
                        let ah = ((h as f32 * ratio).round() as u16).clamp(1.min(h), h.saturating_sub(1).max(1));
                        (Rect { height: ah, ..area },
                         Rect { y: area.y + ah, height: 1.min(area.height), ..area },
                         Rect { y: area.y + ah + 1, height: h.saturating_sub(ah), ..area })
                    }
                };
                dividers.push(Divider { path: path.clone(), dir: *dir, rect: gap, parent: area });
                path.push(false);
                a.walk(ra, path, panes, dividers);
                path.pop();
                path.push(true);
                b.walk(rb, path, panes, dividers);
                path.pop();
            }
        }
    }
}

/// Panes side by side with equal widths (or stacked with `Dir::Col`).
fn chain(nodes: Vec<Node>, dir: Dir) -> Option<Node> {
    let n = nodes.len();
    let mut it = nodes.into_iter();
    let first = it.next()?;
    let rest: Vec<Node> = it.collect();
    match chain(rest, dir) {
        None => Some(first),
        Some(tail) => Some(Node::Split { dir, ratio: 1.0 / n as f32, a: Box::new(first), b: Box::new(tail) }),
    }
}

/// The automatic arrangement: columns side by side while each stays at least
/// ~34 characters wide, otherwise an even grid of rows.
pub fn tiled(ids: &[u64], area: Rect) -> Option<Node> {
    let n = ids.len();
    if n == 0 {
        return None;
    }
    let max_cols = ((area.width as usize + 1) / 35).max(1);
    let rows = n.div_ceil(max_cols);
    let per_row = n.div_ceil(rows);
    let mut nodes = Vec::new();
    for chunk in ids.chunks(per_row) {
        nodes.push(chain(chunk.iter().map(|id| Node::Leaf(*id)).collect(), Dir::Row)?);
    }
    chain(nodes, Dir::Col)
}

/// Which part of a pane a drop at (x, y) targets: outer third of each side, else the centre.
pub fn drop_side(r: Rect, x: u16, y: u16) -> Side {
    let fx = (x.saturating_sub(r.x)) as f32 / r.width.max(1) as f32;
    let fy = (y.saturating_sub(r.y)) as f32 / r.height.max(1) as f32;
    let edges = [(fx, Side::Left), (1.0 - fx, Side::Right), (fy, Side::Top), (1.0 - fy, Side::Bottom)];
    let (d, side) = edges.iter().cloned().fold((f32::MAX, Side::Center), |best, e| if e.0 < best.0 { e } else { best });
    if d < 0.3 { side } else { Side::Center }
}

/// The highlighted area a drop would fill.
pub fn zone(r: Rect, side: Side) -> Rect {
    match side {
        Side::Left => Rect { width: r.width / 2, ..r },
        Side::Right => Rect { x: r.x + r.width / 2, width: r.width - r.width / 2, ..r },
        Side::Top => Rect { height: r.height / 2, ..r },
        Side::Bottom => Rect { y: r.y + r.height / 2, height: r.height - r.height / 2, ..r },
        Side::Center => r,
    }
}

/// The best place for a new pane next to `r`: split the longer side (cells are ~2:1).
pub fn natural_side(r: Rect) -> Side {
    if r.width as f32 >= r.height as f32 * 2.2 { Side::Right } else { Side::Bottom }
}

/// Nearest pane in a direction from the focused one.
pub fn neighbor(panes: &[(u64, Rect)], from: u64, dx: i32, dy: i32) -> Option<u64> {
    let (_, f) = panes.iter().find(|(id, _)| *id == from)?;
    let (fx, fy) = (f.x as i32 + f.width as i32 / 2, f.y as i32 + f.height as i32 / 2);
    panes.iter()
        .filter(|(id, _)| *id != from)
        .filter_map(|(id, r)| {
            let (cx, cy) = (r.x as i32 + r.width as i32 / 2, r.y as i32 + r.height as i32 / 2);
            let (ddx, ddy) = (cx - fx, cy - fy);
            let along = ddx * dx + ddy * dy;
            (along > 0).then(|| (*id, along + 2 * (ddx * dy - ddy * dx).abs()))
        })
        .min_by_key(|(_, score)| *score)
        .map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_remove_and_layout() {
        let t = Node::Leaf(1).insert(1, 2, Side::Right).insert(2, 3, Side::Bottom);
        assert_eq!(t.leaves(), vec![1, 2, 3]);
        let (panes, dividers) = t.layout(Rect::new(0, 0, 81, 41));
        assert_eq!(panes.len(), 3);
        assert_eq!(dividers.len(), 2);
        let r1 = panes[0].1;
        assert_eq!((r1.width, r1.height), (40, 41));
        let t = t.remove(2).unwrap();
        assert_eq!(t.leaves(), vec![1, 3]);
        assert_eq!(drop_side(Rect::new(0, 0, 90, 30), 2, 15), Side::Left);
        assert_eq!(drop_side(Rect::new(0, 0, 90, 30), 45, 15), Side::Center);
        let (panes, _) = Node::Leaf(1).insert(1, 2, Side::Right).layout(Rect::new(0, 0, 80, 20));
        assert_eq!(neighbor(&panes, 1, 1, 0), Some(2));
        assert_eq!(neighbor(&panes, 1, -1, 0), None);
        let mut pair = Node::Leaf(1).insert(1, 2, Side::Right);
        assert_eq!(pair.parent_dir(2), Some(Dir::Row));
        assert!(pair.rotate(2));
        assert_eq!(pair.parent_dir(2), Some(Dir::Col));
        // three terminals on a wide screen: three equal columns side by side
        let (panes, _) = tiled(&[1, 2, 3], Rect::new(0, 0, 182, 40)).unwrap().layout(Rect::new(0, 0, 182, 40));
        assert!(panes.iter().all(|(_, r)| r.height == 40 && r.width >= 59));
        // four on a narrow screen: a 2 x 2 grid
        let (panes, _) = tiled(&[1, 2, 3, 4], Rect::new(0, 0, 100, 40)).unwrap().layout(Rect::new(0, 0, 100, 40));
        assert!(panes.iter().all(|(_, r)| r.width >= 49 && r.height < 40));
    }
}
