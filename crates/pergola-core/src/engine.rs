//! Pure layout geometry and tree mutations. No X11, no global state: every
//! operation returns a new tree, which is what makes the model testable.

use crate::geom::{Axis, Direction, Rect};
use crate::node::{LayoutError, LayoutNode, Panel, Split};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutEngine {
    /// Space between sibling tiles, in pixels.
    pub gap: f64,
    /// Smallest share a tile may be squeezed to when dragging a gap.
    pub minimum_share: f64,
    /// Share of the space the desktop leaf keeps when a window is docked
    /// beside it. 0 means the docked window takes the whole space and the
    /// desktop becomes a zero-width floating layer, which is what a tiling
    /// desktop expects; raise it to keep a visible desktop strip.
    pub desktop_share: f64,
}

impl Default for LayoutEngine {
    fn default() -> Self {
        Self {
            gap: 8.0,
            minimum_share: 0.05,
            desktop_share: 0.0,
        }
    }
}

/// Smallest frame a panel can be drawn at, keyed by panel id: the client's
/// `WM_NORMAL_HINTS` minimum plus its decorations, in pixels.
///
/// See [`LayoutEngine::rects_with`] for why the tiler has to know: a tile below
/// this is one the WM silently grows the window out of.
pub type Minimums = std::collections::HashMap<String, (f64, f64)>;

/// A split boundary the pointer can drag: the gap rectangle plus what a pixel
/// delta means in weight units.
#[derive(Debug, Clone, PartialEq)]
pub struct GapHandle {
    pub split: String,
    pub first: String,
    pub second: String,
    pub axis: Axis,
    /// Hit area covering the whole gap between the two children.
    pub band: Rect,
    /// Length of the split along `axis` — divide a pixel delta by this.
    pub extent: f64,
}

impl LayoutEngine {
    pub fn new(gap: f64, minimum_share: f64) -> Self {
        Self {
            gap: gap.max(0.0),
            minimum_share: minimum_share.clamp(0.001, 0.49),
            desktop_share: 0.0,
        }
    }

    /// Keep `share` of the space for the desktop leaf when docking beside it.
    pub fn with_desktop_share(mut self, share: f64) -> Self {
        self.desktop_share = share.clamp(0.0, 0.9);
        self
    }

    // MARK: geometry

    /// Map every node id to its rectangle inside `frame`. Split weights consume
    /// the space left after `(children - 1) * gap` has been removed.
    pub fn rects(&self, root: &LayoutNode, frame: Rect) -> Vec<(String, Rect)> {
        self.rects_with(root, frame, &Minimums::new())
    }

    /// The draggable boundaries of the tree: one [`GapHandle`] per gap between
    /// two adjacent siblings that both have space.
    ///
    /// This is the pointer-facing view of a layout, so the daemon does not have
    /// to re-derive geometry for the mouse: a handle is a hit rectangle in the
    /// same coordinates as [`Self::rects`], plus the denominator a pixel delta
    /// is divided by to become a weight delta.
    pub fn gap_handles(&self, root: &LayoutNode, frame: Rect) -> Vec<GapHandle> {
        self.gap_handles_with(root, frame, &Minimums::new())
    }

    /// [`Self::gap_handles`] over a layout that honours panel minimums, so the
    /// grab areas sit on the boundaries the user can actually see.
    pub fn gap_handles_with(
        &self,
        root: &LayoutNode,
        frame: Rect,
        minimums: &Minimums,
    ) -> Vec<GapHandle> {
        let rects = self.rects_with(root, frame, minimums);
        let find = |id: &str| {
            rects
                .iter()
                .find(|(nid, _)| nid == id)
                .map(|(_, r)| *r)
        };
        let mut out = Vec::new();
        for node in root.flatten() {
            let LayoutNode::Split(split) = node else {
                continue;
            };
            let Some(parent) = find(&split.id) else {
                continue;
            };
            for i in 0..split.children.len().saturating_sub(1) {
                let first = &split.children[i];
                let second = &split.children[i + 1];
                // A zero-weight child is collapsed and has no gap to drag.
                let wa = split.weights.get(i).copied().unwrap_or(0.0);
                let wb = split.weights.get(i + 1).copied().unwrap_or(0.0);
                if wa <= 0.0 || wb <= 0.0 {
                    continue;
                }
                let (Some(a), Some(b)) = (find(first.id()), find(second.id())) else {
                    continue;
                };
                let (band, extent) = match split.axis {
                    Axis::X => (
                        Rect::new(
                            a.max_x(),
                            parent.y,
                            (b.x - a.max_x()).max(0.0),
                            parent.h,
                        ),
                        parent.w,
                    ),
                    Axis::Y => (
                        Rect::new(
                            parent.x,
                            a.max_y(),
                            parent.w,
                            (b.y - a.max_y()).max(0.0),
                        ),
                        parent.h,
                    ),
                };
                // With gap 0 there is no band to hit; the user can still resize
                // by setting a gap first.
                if band.w < 1.0 || band.h < 1.0 {
                    continue;
                }
                out.push(GapHandle {
                    split: split.id.clone(),
                    first: first.id().to_string(),
                    second: second.id().to_string(),
                    axis: split.axis,
                    band,
                    extent,
                });
            }
        }
        out
    }

    /// Convenience lookup over [`Self::rects`].
    pub fn rect_of(&self, root: &LayoutNode, frame: Rect, id: &str) -> Option<Rect> {
        self.rects(root, frame)
            .into_iter()
            .find(|(nid, _)| nid == id)
            .map(|(_, r)| r)
    }

    /// [`Self::rects`] with a floor under every panel: no tile is laid out
    /// narrower or shorter than the window in it can be drawn.
    ///
    /// A tile smaller than `WM_NORMAL_HINTS` allows is not a layout but a
    /// promise the WM breaks: it clamps the window to its minimum, so the window
    /// lands wider than its tile, covers its neighbour and can run past the
    /// screen edge (measured 2026-11-29: two Firefox windows at a 395 px tile
    /// with a 552 px minimum — the second one sat 157 px off the right edge and
    /// over the terminal beside it). `minimums` is keyed by panel id and given
    /// in *frame* pixels, decorations included; a pane missing from the map
    /// behaves exactly as it does in [`Self::rects`].
    ///
    /// When the floors together need more room than the frame offers, nothing
    /// can honour them: the weights decide as before and the WM clamps, which
    /// is the honest report of a screen that cannot hold these windows side by
    /// side.
    pub fn rects_with(
        &self,
        root: &LayoutNode,
        frame: Rect,
        minimums: &Minimums,
    ) -> Vec<(String, Rect)> {
        let mut out = Vec::new();
        self.place(root, frame, minimums, &mut out);
        out
    }

    fn place(
        &self,
        node: &LayoutNode,
        frame: Rect,
        minimums: &Minimums,
        out: &mut Vec<(String, Rect)>,
    ) {
        out.push((node.id().to_string(), frame));
        let LayoutNode::Split(s) = node else { return };
        if s.children.is_empty() {
            return;
        }
        // A zero-weight child (a collapsed desktop leaf) takes no space and no
        // gap: otherwise docking beside the desktop would leave a black strip.
        let weights: Vec<f64> = (0..s.children.len())
            .map(|i| s.weights.get(i).copied().unwrap_or(0.0))
            .collect();
        let visible = weights.iter().filter(|w| **w > 0.0).count();
        let axis = self.fitting_axis(s, frame, visible, minimums);
        let total = match axis {
            Axis::X => frame.w,
            Axis::Y => frame.h,
        };
        let usable = (total - self.gap * (visible.saturating_sub(1)) as f64).max(0.0);
        let floors: Vec<f64> = s
            .children
            .iter()
            .map(|child| self.minimum_along(child, axis, minimums))
            .collect();
        let lengths = self.lengths(&weights, &floors, usable);
        let mut cursor = match axis {
            Axis::X => frame.x,
            Axis::Y => frame.y,
        };
        let mut placed = 0;
        for (i, child) in s.children.iter().enumerate() {
            let length = lengths[i];
            let child_frame = match axis {
                Axis::X => Rect::new(cursor, frame.y, length, frame.h),
                Axis::Y => Rect::new(frame.x, cursor, frame.w, length),
            };
            self.place(child, child_frame, minimums, out);
            if weights[i] > 0.0 {
                placed += 1;
                cursor += length;
                if placed < visible {
                    cursor += self.gap;
                }
            }
        }
    }

    /// The smallest length a subtree can take on `axis`, in pixels.
    ///
    /// Along a split's own axis its children stand end to end, so their floors
    /// add up (gaps included); across it they share one length, so the largest
    /// floor wins. This is what lets a floor be honoured three levels down: the
    /// parent reserves the whole subtree's minimum before dividing the rest.
    /// The axis this split can actually place its floors on: the declared one
    /// when its floors fit there, the other one when only that fits, and the
    /// declared one when neither does (the floors then come out of the weights).
    ///
    /// The balanced tree alternates X/Y by depth, so a group can be handed a
    /// axis it cannot honour: two tall-minimum windows split side by side in a
    /// short frame squeeze both below their floors, while stacked they fit.
    fn fitting_axis(&self, s: &Split, frame: Rect, visible: usize, minimums: &Minimums) -> Axis {
        let length = |axis: Axis| match axis {
            Axis::X => frame.w,
            Axis::Y => frame.h,
        };
        let usable = |axis: Axis| {
            (length(axis) - self.gap * (visible.saturating_sub(1)) as f64).max(0.0)
        };
        let needed = |axis: Axis| -> f64 {
            s.children
                .iter()
                .enumerate()
                .filter(|(i, _)| s.weights.get(*i).copied().unwrap_or(0.0) > 0.0)
                .map(|(_, child)| self.minimum_along(child, axis, minimums))
                .sum()
        };
        // No floor on the declared axis is a fit: nothing binds, so the weights
        // decide exactly as they did before the floors were known.
        let here = needed(s.axis);
        if here <= usable(s.axis) {
            return s.axis;
        }
        let other = match s.axis {
            Axis::X => Axis::Y,
            Axis::Y => Axis::X,
        };
        let there = needed(other);
        // A flip onto an axis with no floors buys nothing: it would only move the
        // arithmetic away from the shape the tree asked for.
        if there > 0.0 && there <= usable(other) {
            other
        } else {
            s.axis
        }
    }

    fn minimum_along(&self, node: &LayoutNode, axis: Axis, minimums: &Minimums) -> f64 {
        match node {
            LayoutNode::Panel(p) => minimums
                .get(&p.id)
                .map(|(w, h)| if axis == Axis::X { *w } else { *h })
                .unwrap_or(0.0),
            LayoutNode::Split(s) => {
                let mut sum = 0.0;
                let mut most: f64 = 0.0;
                let mut count = 0usize;
                for (i, child) in s.children.iter().enumerate() {
                    if s.weights.get(i).copied().unwrap_or(0.0) <= 0.0 {
                        continue;
                    }
                    count += 1;
                    let floor = self.minimum_along(child, axis, minimums);
                    sum += floor;
                    most = most.max(floor);
                }
                if s.axis == axis {
                    // A subtree with no floor needs no space reserved for its
                    // gaps either: a bare gap sum would read as a requirement in
                    // `fitting_axis` and flip a split that has nothing to place.
                    if sum > 0.0 {
                        sum + self.gap * (count.saturating_sub(1)) as f64
                    } else {
                        0.0
                    }
                } else {
                    most
                }
            }
            LayoutNode::Desktop(_) => 0.0,
        }
    }

    /// Lengths along one split: proportional to the weights, but no child under
    /// its floor while the space can hold the floors.
    ///
    /// Water-filling: share the space by weight, pin every child that comes up
    /// short at its floor, and give the space the pins freed back to the rest —
    /// repeating until nothing is short. Each round pins at least one child, so
    /// it terminates; the last round leaves at most a sub-pixel tail unspent.
    fn lengths(&self, weights: &[f64], floors: &[f64], usable: f64) -> Vec<f64> {
        let mut out = vec![0.0; weights.len()];
        let visible: Vec<usize> = (0..weights.len()).filter(|i| weights[*i] > 0.0).collect();
        if visible.is_empty() || usable <= 0.0 {
            return out;
        }
        let total_weight: f64 = visible.iter().map(|i| weights[*i]).sum();
        let need: f64 = visible.iter().map(|i| floors[*i].max(0.0)).sum();
        // No floors, or no room for them: the weights decide, exactly as before
        // this method existed.
        if need <= 0.0 || need > usable {
            for &i in &visible {
                out[i] = usable * weights[i] / total_weight;
            }
            return out;
        }
        let mut pinned = vec![false; weights.len()];
        loop {
            let fixed: f64 = visible.iter().filter(|i| pinned[**i]).map(|i| floors[*i]).sum();
            let free_weight: f64 = visible
                .iter()
                .filter(|i| !pinned[**i])
                .map(|i| weights[*i])
                .sum();
            let room = (usable - fixed).max(0.0);
            let mut pinned_any = false;
            for &i in &visible {
                if pinned[i] {
                    out[i] = floors[i];
                    continue;
                }
                let share = if free_weight > 0.0 {
                    room * weights[i] / free_weight
                } else {
                    0.0
                };
                if share < floors[i] {
                    pinned[i] = true;
                    out[i] = floors[i];
                    pinned_any = true;
                } else {
                    out[i] = share;
                }
            }
            if pinned_any {
                continue;
            }
            // Every child pinned at its floor still leaves room: spread the
            // remainder by weight, so the split fills its frame.
            let spent: f64 = visible.iter().map(|i| out[*i]).sum();
            let leftover = usable - spent;
            if leftover > 0.5 {
                for &i in &visible {
                    out[i] += leftover * weights[i] / total_weight;
                }
            }
            return out;
        }
    }

    // MARK: docking

    /// Dock `panel` against `target_id` on `edge`.
    ///
    /// * parent split on the same axis → insert as a sibling, taking half of the
    ///   target's weight;
    /// * parent split on the other axis → wrap the target in a new split on the
    ///   edge's axis, so nesting grows one level;
    /// * target is a root leaf → create a new root split, keeping `desktop` intact.
    pub fn inserting(
        &self,
        panel: LayoutNode,
        target_id: &str,
        edge: Direction,
        root: &LayoutNode,
    ) -> Result<LayoutNode, LayoutError> {
        if root.node(target_id).is_none() {
            return Err(LayoutError::NotFound(format!("target '{target_id}'")));
        }
        // The desktop leaf is a floating layer with its own share, never a
        // tile. "Dock beside the desktop" therefore means "join the tiles":
        // retarget to the body beside it, so the new panel takes tile space
        // and the desktop keeps its share. Splitting the desktop instead gives
        // a zero-weight leaf a zero-width panel (a window that never appears)
        // or, on the other axis, hands the desktop half the screen.
        let target: String = if root.node(target_id).is_some_and(LayoutNode::is_desktop) {
            self.body_tile(root).unwrap_or_else(|| target_id.to_string())
        } else {
            target_id.to_string()
        };
        let target_id = target.as_str();
        // Docking beside the whole tree wraps the root in a new split.
        if target_id == root.id() && !root.is_leaf() {
            let pair = if edge.is_negative() {
                vec![panel, root.clone()]
            } else {
                vec![root.clone(), panel]
            };
            let out = LayoutNode::Split(Split::with_weights(
                self.fresh_split_id(root),
                edge.axis(),
                pair,
                vec![0.5, 0.5],
            ));
            out.validate()?;
            return Ok(out);
        }
        let (result, inserted) = self.insert(panel, target_id, edge, root, root);
        if !inserted {
            return Err(LayoutError::NotFound(format!(
                "target '{target_id}' is not dockable"
            )));
        }
        result.validate()?;
        Ok(result)
    }

    fn insert(
        &self,
        new: LayoutNode,
        target_id: &str,
        edge: Direction,
        node: &LayoutNode,
        root: &LayoutNode,
    ) -> (LayoutNode, bool) {
        if let LayoutNode::Split(s) = node {
            if let Some(idx) = s.children.iter().position(|c| c.id() == target_id) {
                if s.axis == edge.axis() {
                    let mut kids = s.children.clone();
                    let mut weights = s.weights.clone();
                    let share = weights[idx] / 2.0;
                    weights[idx] -= share;
                    let at = if edge.is_negative() { idx } else { idx + 1 };
                    kids.insert(at, new);
                    weights.insert(at, share);
                    let updated = Split::with_weights(s.id.clone(), s.axis, kids, weights);
                    return (LayoutNode::Split(updated), true);
                }
                let mut kids = s.children.clone();
                let pair = if edge.is_negative() {
                    vec![new, kids[idx].clone()]
                } else {
                    vec![kids[idx].clone(), new]
                };
                kids[idx] = LayoutNode::Split(Split::with_weights(
                    self.fresh_split_id(root),
                    edge.axis(),
                    pair,
                    vec![0.5, 0.5],
                ));
                let updated = Split::with_weights(s.id.clone(), s.axis, kids, s.weights.clone());
                return (LayoutNode::Split(updated), true);
            }
            let mut kids = s.children.clone();
            for i in 0..kids.len() {
                let (child, done) = self.insert(new.clone(), target_id, edge, &kids[i], root);
                if done {
                    kids[i] = child;
                    let updated =
                        Split::with_weights(s.id.clone(), s.axis, kids, s.weights.clone());
                    return (LayoutNode::Split(updated), true);
                }
            }
            return (node.clone(), false);
        }

        if node.id() == target_id {
            // Never dock *into* the desktop; put the panel beside it. The
            // desktop keeps `desktop_share` of the space (0 by default, so the
            // docked window takes it all and no black strip appears).
            let share = self.desktop_share;
            let pair = if edge.is_negative() {
                vec![new, node.clone()]
            } else {
                vec![node.clone(), new]
            };
            let weights = if edge.is_negative() {
                vec![1.0 - share, share]
            } else {
                vec![share, 1.0 - share]
            };
            return (
                LayoutNode::Split(Split::with_weights(
                    self.fresh_split_id(root),
                    edge.axis(),
                    pair,
                    weights,
                )),
                true,
            );
        }
        (node.clone(), false)
    }

    /// The largest non-desktop child of the root: the tile area a desktop leaf
    /// is docked beside, and therefore what "dock beside the desktop" splits.
    /// `None` when the root is a bare desktop leaf (an empty screen).
    fn body_tile(&self, root: &LayoutNode) -> Option<String> {
        let LayoutNode::Split(s) = root else {
            return None;
        };
        s.children
            .iter()
            .zip(&s.weights)
            .filter(|(c, _)| !c.is_desktop())
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(c, _)| c.id().to_string())
    }

    fn fresh_split_id(&self, root: &LayoutNode) -> String {
        let existing: Vec<&str> = root.flatten().iter().map(|n| n.id()).collect();
        let mut n = existing.len();
        loop {
            let candidate = format!("split-gen{n}");
            if !existing.contains(&candidate.as_str()) {
                return candidate;
            }
            n += 1;
        }
    }

    // MARK: removal

    /// Remove a docked panel (or an entire sub-split). A split left with one
    /// child collapses into that child. The `desktop` leaf is protected.
    pub fn removing(&self, node_id: &str, root: &LayoutNode) -> Result<LayoutNode, LayoutError> {
        if root.node(node_id).is_none() {
            return Err(LayoutError::NotFound(format!("node '{node_id}'")));
        }
        if node_id == "desktop" {
            return Err(LayoutError::Invariant(
                "the desktop leaf cannot be removed".into(),
            ));
        }
        let (result, removed) = self.remove(node_id, root);
        if !removed {
            return Err(LayoutError::NotFound(format!(
                "node '{node_id}' is not removable"
            )));
        }
        result.validate()?;
        Ok(result)
    }

    /// Remove one seat from its panel without disturbing the panel's other
    /// views. A panel whose last view goes is removed like any other node, so
    /// the collapse rules stay in one place; a panel left with one view stops
    /// being a tab group. Unlike [`Self::removing`], the sibling views survive.
    pub fn removing_view(
        &self,
        seat_id: &str,
        root: &LayoutNode,
    ) -> Result<LayoutNode, LayoutError> {
        let panel = root.panel_containing(seat_id).ok_or_else(|| {
            LayoutError::NotFound(format!("panel containing '{seat_id}'"))
        })?;
        let mut panel = panel.clone();
        let panel_id = panel.id.clone();
        if panel.remove_view(seat_id) {
            let next = replace_node(root, &panel_id, &LayoutNode::Panel(panel));
            next.validate()?;
            return Ok(next);
        }
        self.removing(&panel_id, root)
    }

    fn remove(&self, id: &str, node: &LayoutNode) -> (LayoutNode, bool) {
        let LayoutNode::Split(s) = node else {
            return (node.clone(), false);
        };
        if let Some(idx) = s.children.iter().position(|c| c.id() == id) {
            if s.children[idx].is_desktop() {
                return (node.clone(), false);
            }
            let mut kids = s.children.clone();
            kids.remove(idx);
            let mut weights = s.weights.clone();
            weights.remove(idx);
            if kids.len() == 1 {
                return (kids.remove(0), true); // collapse
            }
            return (
                LayoutNode::Split(Split::with_weights(s.id.clone(), s.axis, kids, weights)),
                true,
            );
        }
        let mut kids = s.children.clone();
        for i in 0..kids.len() {
            let (child, done) = self.remove(id, &kids[i]);
            if done {
                kids[i] = child;
                let updated = Split::with_weights(s.id.clone(), s.axis, kids, s.weights.clone());
                return (LayoutNode::Split(updated), true);
            }
        }
        (node.clone(), false)
    }

    // MARK: gap resize

    /// Drag the gap between two adjacent siblings. `delta` is a fraction of the
    /// parent's usable length; positive moves the gap toward `second_id`.
    pub fn resizing_gap(
        &self,
        first_id: &str,
        second_id: &str,
        delta: f64,
        root: &LayoutNode,
    ) -> Result<LayoutNode, LayoutError> {
        let parent = root
            .parent(first_id)
            .ok_or_else(|| LayoutError::NotFound(format!("parent of '{first_id}'")))?;
        if !parent.children.iter().any(|c| c.id() == second_id) {
            return Err(LayoutError::NotFound(format!(
                "'{first_id}' and '{second_id}' are not siblings"
            )));
        }
        let a = parent
            .children
            .iter()
            .position(|c| c.id() == first_id)
            .unwrap();
        let b = parent
            .children
            .iter()
            .position(|c| c.id() == second_id)
            .unwrap();
        if a.abs_diff(b) != 1 {
            return Err(LayoutError::Invariant(
                "gap drag requires adjacent siblings".into(),
            ));
        }
        let result = self.resize(
            &parent.id,
            a.min(b),
            a.max(b),
            delta,
            root,
        );
        result.validate()?;
        Ok(result)
    }

    /// Set `id`'s share of its parent split to `ratio` (0..1).
    ///
    /// The siblings keep their relative proportions, scaled to fill the
    /// remainder, so a two-child split with the first child named moves the
    /// boundary to exactly `ratio` — the same result as a gap drag of
    /// `ratio - weight[0]`. The ratio is clamped so no child falls below
    /// `minimum_share`, matching the gap drag's clamp.
    pub fn set_ratio(
        &self,
        id: &str,
        ratio: f64,
        root: &LayoutNode,
    ) -> Result<LayoutNode, LayoutError> {
        if !ratio.is_finite() {
            return Err(LayoutError::InvalidCommand(format!(
                "ratio {ratio} is not a finite number"
            )));
        }
        let s = root
            .parent(id)
            .ok_or_else(|| LayoutError::NotFound(format!("parent of '{id}'")))?;
        let idx = s
            .children
            .iter()
            .position(|c| c.id() == id)
            .ok_or_else(|| LayoutError::NotFound(format!("'{id}' is not a child of '{}'", s.id)))?;
        let n = s.children.len();
        if n < 2 {
            return Err(LayoutError::InvalidCommand(format!(
                "split '{}' has only one child; nothing to rebalance",
                s.id
            )));
        }
        let min = self.minimum_share;
        let max = (1.0 - min * (n - 1) as f64).max(min);
        let ratio = ratio.clamp(min, max);
        let others: f64 = s
            .weights
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != idx)
            .map(|(_, w)| *w)
            .sum();
        let mut weights = s.weights.clone();
        for (i, w) in weights.iter_mut().enumerate() {
            if i == idx {
                *w = ratio;
            } else if others > 0.0 {
                *w = *w / others * (1.0 - ratio);
            } else {
                *w = (1.0 - ratio) / (n - 1) as f64;
            }
        }
        let out = Self::replace_split(root, &s.id, &weights);
        out.validate()?;
        Ok(out)
    }

    /// Rebuild `node` with `split_id`'s weights replaced, leaving every other
    /// node untouched.
    fn replace_split(node: &LayoutNode, split_id: &str, weights: &[f64]) -> LayoutNode {
        match node {
            LayoutNode::Split(s) if s.id == split_id => LayoutNode::Split(Split::with_weights(
                s.id.clone(),
                s.axis,
                s.children.clone(),
                weights.to_vec(),
            )),
            LayoutNode::Split(s) => LayoutNode::Split(Split::with_weights(
                s.id.clone(),
                s.axis,
                s.children
                    .iter()
                    .map(|c| Self::replace_split(c, split_id, weights))
                    .collect(),
                s.weights.clone(),
            )),
            other => other.clone(),
        }
    }

    fn resize(&self, parent_id: &str, a: usize, b: usize, delta: f64, node: &LayoutNode) -> LayoutNode {
        let LayoutNode::Split(s) = node else {
            return node.clone();
        };
        if s.id == parent_id {
            let mut weights = s.weights.clone();
            let upper = (weights[b] - self.minimum_share).max(0.0);
            let lower = (self.minimum_share - weights[a]).min(0.0);
            let clamped = if delta >= 0.0 {
                delta.min(upper)
            } else {
                delta.max(lower)
            };
            weights[a] += clamped;
            weights[b] -= clamped;
            return LayoutNode::Split(Split::with_weights(
                s.id.clone(),
                s.axis,
                s.children.clone(),
                weights,
            ));
        }
        let kids: Vec<LayoutNode> = s
            .children
            .iter()
            .map(|c| self.resize(parent_id, a, b, delta, c))
            .collect();
        LayoutNode::Split(Split::with_weights(
            s.id.clone(),
            s.axis,
            kids,
            s.weights.clone(),
        ))
    }

    // MARK: neighbours and camera targets

    /// The nearest leaf in `direction` from `from_id`, measured in laid-out space.
    pub fn neighbour(
        &self,
        from_id: &str,
        direction: Direction,
        root: &LayoutNode,
        frame: Rect,
    ) -> Option<String> {
        let rects = self.rects(root, frame);
        let origin = rects.iter().find(|(id, _)| id == from_id)?.1;
        let leaves: Vec<&str> = root
            .leaves()
            .into_iter()
            .filter(|n| !n.is_desktop())
            .map(|n| n.id())
            .collect();
        let mut best: Option<(String, f64)> = None;
        for (id, c) in &rects {
            if id == from_id || !leaves.contains(&id.as_str()) {
                continue;
            }
            let (along, cross) = match direction {
                Direction::Left => (origin.mid_x() - c.mid_x(), (origin.mid_y() - c.mid_y()).abs()),
                Direction::Right => (c.mid_x() - origin.mid_x(), (origin.mid_y() - c.mid_y()).abs()),
                Direction::Up => (origin.mid_y() - c.mid_y(), (origin.mid_x() - c.mid_x()).abs()),
                Direction::Down => (c.mid_y() - origin.mid_y(), (origin.mid_x() - c.mid_x()).abs()),
            };
            if along <= 0.0 {
                continue;
            }
            let score = along + cross * 0.001;
            if best.as_ref().map(|(_, s)| score < *s).unwrap_or(true) {
                best = Some((id.clone(), score));
            }
        }
        best.map(|(id, _)| id)
    }

    /// Ancestor chain from root to `node_id`, used for step in/out.
    pub fn path(&self, node_id: &str, root: &LayoutNode) -> Vec<String> {
        fn walk(node: &LayoutNode, acc: &mut Vec<String>, target: &str) -> bool {
            acc.push(node.id().to_string());
            if node.id() == target {
                return true;
            }
            for child in node.children() {
                if walk(child, acc, target) {
                    return true;
                }
            }
            acc.pop();
            false
        }
        let mut acc = Vec::new();
        if walk(root, &mut acc, node_id) {
            acc
        } else {
            vec![root.id().to_string()]
        }
    }

    /// The deepest split containing `seat_id`, or the panel itself when it is a
    /// direct child of the root. Used by `zoom-in`.
    pub fn zoom_target(&self, seat_id: &str, root: &LayoutNode) -> Option<String> {
        fn walk<'a>(node: &'a LayoutNode, parent: Option<&'a str>, seat_id: &str, root: &'a LayoutNode) -> Option<String> {
            match node {
                LayoutNode::Desktop(_) => None,
                LayoutNode::Panel(p) => {
                    if p.views.iter().any(|v| v == seat_id) {
                        match parent {
                            // A panel that is a direct child of the root frames
                            // itself; anything deeper frames its parent split.
                            Some(pid) if pid != root.id() => Some(pid.to_string()),
                            _ => Some(p.id.clone()),
                        }
                    } else {
                        None
                    }
                }
                LayoutNode::Split(s) => {
                    for child in &s.children {
                        if let Some(hit) = walk(child, Some(&s.id), seat_id, root) {
                            return Some(hit);
                        }
                    }
                    None
                }
            }
        }
        walk(root, None, seat_id, root)
    }

    /// Build a balanced fractal tree from `panels`, keeping the desktop leaf.
    /// Alternates the split axis with depth so the result nests rather than
    /// producing one long row.
    pub fn arrange(&self, panels: Vec<LayoutNode>, desktop_share: f64) -> LayoutNode {
        if panels.is_empty() {
            return LayoutNode::desktop();
        }
        let desktop_share = desktop_share.clamp(0.0, 0.9);
        let body = self.balanced(panels, Axis::X, 0);
        // The desktop leaf is always kept, even at share 0 (a zero-width space)
        // so the one-desktop invariant holds.
        LayoutNode::Split(Split::with_weights(
            "root",
            Axis::X,
            vec![body, LayoutNode::desktop()],
            vec![1.0 - desktop_share, desktop_share],
        ))
    }

    fn balanced(&self, mut panels: Vec<LayoutNode>, axis: Axis, depth: usize) -> LayoutNode {
        if panels.len() == 1 {
            return panels.remove(0);
        }
        let mid = panels.len() / 2;
        let right = panels.split_off(mid);
        let left = panels;
        let next = if axis == Axis::X { Axis::Y } else { Axis::X };
        let a = self.balanced(left, next, depth + 1);
        let b = self.balanced(right, next, depth + 1);
        LayoutNode::Split(Split::with_weights(
            format!("split-arrange-{depth}-{}", a.id()),
            axis,
            vec![a, b],
            vec![0.5, 0.5],
        ))
    }

    /// Replace the panel holding `seat_id` with a tab group of `views`.
    pub fn tabbing(&self, seat_id: &str, views: Vec<String>, root: &LayoutNode) -> Option<LayoutNode> {
        let panel = root.panel_containing(seat_id)?;
        let id = panel.id.clone();
        let next = views;
        if next.is_empty() {
            return None;
        }
        let replacement = LayoutNode::Panel(Panel::tab_group(id, next));
        Some(replace_node(root, &panel.id.clone(), &replacement))
    }
}

/// Structural replacement by id, preserving weights.
pub fn replace_node(root: &LayoutNode, id: &str, replacement: &LayoutNode) -> LayoutNode {
    if root.id() == id {
        return replacement.clone();
    }
    match root {
        LayoutNode::Split(s) => {
            let kids: Vec<LayoutNode> = s
                .children
                .iter()
                .map(|c| replace_node(c, id, replacement))
                .collect();
            LayoutNode::Split(Split::with_weights(
                s.id.clone(),
                s.axis,
                kids,
                s.weights.clone(),
            ))
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Rect {
        Rect::new(0.0, 0.0, 1000.0, 600.0)
    }

    fn panel(id: &str) -> LayoutNode {
        LayoutNode::panel(format!("p-{id}"), vec![format!("s-{id}")])
    }

    #[test]
    fn rects_respect_gap_and_weights() {
        let e = LayoutEngine::new(10.0, 0.05);
        let tree = LayoutNode::Split(Split::with_weights(
            "root",
            Axis::X,
            vec![panel("a"), panel("b")],
            vec![0.25, 0.75],
        ));
        let r = e.rects(&tree, frame());
        let a = r.iter().find(|(id, _)| id == "p-a").unwrap().1;
        let b = r.iter().find(|(id, _)| id == "p-b").unwrap().1;
        assert!((a.w - 247.5).abs() < 1e-9);
        assert!((b.x - 257.5).abs() < 1e-9);
        assert!((b.w - 742.5).abs() < 1e-9);
        assert_eq!(a.h, 600.0);
    }

    #[test]
    fn gap_handles_describe_each_draggable_boundary() {
        let e = LayoutEngine::new(10.0, 0.05);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b")]);
        let handles = e.gap_handles(&tree, frame());
        assert_eq!(handles.len(), 1);
        let h = &handles[0];
        assert_eq!(h.split, "root");
        assert_eq!((h.first.as_str(), h.second.as_str()), ("p-a", "p-b"));
        assert_eq!(h.axis, Axis::X);
        assert_eq!(h.extent, 1000.0);
        // 1000 px split, 10 px gap: two 495 px tiles, the band is the gap.
        assert_eq!(h.band, Rect::new(495.0, 0.0, 10.0, 600.0));
    }

    #[test]
    fn gap_handles_skip_collapsed_children() {
        let e = LayoutEngine::new(6.0, 0.05);
        let tree = LayoutNode::Split(Split::with_weights(
            "root",
            Axis::X,
            vec![panel("a"), panel("b"), LayoutNode::desktop()],
            vec![0.5, 0.5, 0.0],
        ));
        let handles = e.gap_handles(&tree, frame());
        // a|b is draggable; b|desktop has no space on the desktop side.
        assert_eq!(handles.len(), 1);
        assert_eq!(handles[0].second, "p-b");
    }

    #[test]
    fn gap_handles_cover_nested_splits_and_both_axes() {
        let e = LayoutEngine::new(6.0, 0.05);
        let inner = LayoutNode::split("inner", Axis::Y, vec![panel("b"), panel("c")]);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), inner]);
        let handles = e.gap_handles(&tree, frame());
        assert_eq!(handles.len(), 2);
        let root = handles.iter().find(|h| h.split == "root").unwrap();
        let nested = handles.iter().find(|h| h.split == "inner").unwrap();
        assert_eq!(root.axis, Axis::X);
        assert_eq!(nested.axis, Axis::Y);
        // The nested handle spans the inner split's width and sits in its gap.
        assert!((nested.band.w - (1000.0 - 6.0) / 2.0).abs() < 1e-9);
        assert!(nested.band.h >= 6.0 - 1e-9);
    }

    #[test]
    fn a_single_panel_has_no_gap_to_drag() {
        let e = LayoutEngine::default();
        assert!(e.gap_handles(&panel("a"), frame()).is_empty());
    }

    #[test]
    fn nested_rects_are_contained() {
        let e = LayoutEngine::default();
        let inner = LayoutNode::split("inner", Axis::Y, vec![panel("b"), panel("c")]);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), inner, LayoutNode::desktop()]);
        let r = e.rects(&tree, frame());
        let a = r.iter().find(|(id, _)| id == "p-a").unwrap().1;
        let b = r.iter().find(|(id, _)| id == "p-b").unwrap().1;
        assert!(b.x >= a.max_x());
        assert!(b.max_y() <= 600.0 + 1e-9);
    }

    #[test]
    fn dock_same_axis_inserts_sibling() {
        let e = LayoutEngine::default();
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b"), LayoutNode::desktop()]);
        let out = e.inserting(panel("c"), "p-a", Direction::Right, &tree).unwrap();
        let LayoutNode::Split(s) = &out else { panic!() };
        assert_eq!(s.children.len(), 4);
        assert_eq!(s.children[1].id(), "p-c");
        assert!((s.weights.iter().sum::<f64>() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn dock_other_axis_nests() {
        let e = LayoutEngine::default();
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b"), LayoutNode::desktop()]);
        let out = e.inserting(panel("c"), "p-a", Direction::Down, &tree).unwrap();
        assert_eq!(out.nesting_depth(), 2);
        let LayoutNode::Split(s) = &out else { panic!() };
        let LayoutNode::Split(inner) = &s.children[0] else { panic!() };
        assert_eq!(inner.axis, Axis::Y);
        assert_eq!(inner.children[1].id(), "p-c");
    }

    #[test]
    fn dock_beside_desktop_takes_the_space_by_default() {
        let e = LayoutEngine::default();
        let out = e
            .inserting(panel("a"), "desktop", Direction::Left, &LayoutNode::desktop())
            .unwrap();
        let LayoutNode::Split(s) = &out else { panic!() };
        assert_eq!(s.weights, vec![1.0, 0.0]);
        let r = e.rects(&out, frame());
        let a = r.iter().find(|(id, _)| id == "p-a").unwrap().1;
        assert!((a.w - 1000.0).abs() < 1e-9, "the docked window takes the whole frame");
        // A configured share keeps a visible desktop strip.
        let e2 = LayoutEngine::default().with_desktop_share(0.25);
        let out2 = e2
            .inserting(panel("a"), "desktop", Direction::Left, &LayoutNode::desktop())
            .unwrap();
        let LayoutNode::Split(s2) = &out2 else { panic!() };
        assert!((s2.weights[1] - 0.25).abs() < 1e-9);
    }

    #[test]
    fn dock_beside_a_zero_weight_desktop_joins_the_tiles_instead() {
        // A pruned tag can show a split whose only visible tile is `a` and
        // whose desktop leaf carries no space (share 0). Docking beside the
        // desktop must not split the zero-weight leaf: the new window would be
        // zero pixels wide and never appear.
        let e = LayoutEngine::default();
        let root = LayoutNode::Split(Split::with_weights(
            "root",
            Axis::X,
            vec![panel("a"), LayoutNode::desktop()],
            vec![1.0, 0.0],
        ));
        let out = e
            .inserting(panel("b"), "desktop", Direction::Right, &root)
            .unwrap();
        out.validate().unwrap();
        let r = e.rects(&out, frame());
        let b = r.iter().find(|(id, _)| id == "p-b").unwrap().1;
        assert!(b.w > 0.0, "the window docked beside the desktop is invisible");
        let d = r.iter().find(|(id, _)| id == "desktop").unwrap().1;
        assert!(d.w.abs() < 1e-9, "the desktop took share it was not given");
    }

    #[test]
    fn docking_beside_desktop_keeps_its_configured_share() {
        let e = LayoutEngine::default().with_desktop_share(0.25);
        let root = LayoutNode::Split(Split::with_weights(
            "root",
            Axis::X,
            vec![panel("a"), LayoutNode::desktop()],
            vec![0.75, 0.25],
        ));
        let out = e
            .inserting(panel("b"), "desktop", Direction::Left, &root)
            .unwrap();
        out.validate().unwrap();
        let r = e.rects(&out, frame());
        let d = r.iter().find(|(id, _)| id == "desktop").unwrap().1;
        let b = r.iter().find(|(id, _)| id == "p-b").unwrap().1;
        let a = r.iter().find(|(id, _)| id == "p-a").unwrap().1;
        assert!(a.w > 0.0 && b.w > 0.0, "a tile lost all its space");
        // Three visible children leave two gaps of usable width to share.
        let usable = 1000.0 - 2.0 * 8.0;
        assert!((d.w - 0.25 * usable).abs() < 1e-9, "desktop share moved: {}", d.w);
        assert!((a.w + b.w + d.w - usable).abs() < 1e-6, "tiles do not fill the frame");
    }

    #[test]
    fn dock_beside_desktop_keeps_desktop_leaf() {
        let e = LayoutEngine::default();
        let out = e.inserting(panel("a"), "desktop", Direction::Left, &LayoutNode::desktop()).unwrap();
        out.validate().unwrap();
        assert_eq!(out.nesting_depth(), 1);
        let LayoutNode::Split(s) = &out else { panic!() };
        assert_eq!(s.children[0].id(), "p-a");
        assert!(s.children[1].is_desktop());
    }

    #[test]
    fn remove_collapses_single_child() {
        let e = LayoutEngine::default();
        let inner = LayoutNode::split("inner", Axis::Y, vec![panel("b"), LayoutNode::desktop()]);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), inner]);
        let out = e.removing("p-a", &tree).unwrap();
        assert_eq!(out.id(), "inner");
        assert!(e.removing("desktop", &tree).is_err());
        assert!(e.removing("nope", &tree).is_err());
    }

    #[test]
    fn gap_resize_is_clamped() {
        let e = LayoutEngine::new(0.0, 0.1);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b"), LayoutNode::desktop()]);
        let out = e.resizing_gap("p-a", "p-b", 0.9, &tree).unwrap();
        let LayoutNode::Split(s) = &out else { panic!() };
        assert!((s.weights[1] - 0.1).abs() < 1e-9);
        let out2 = e.resizing_gap("p-a", "p-b", -0.9, &tree).unwrap();
        let LayoutNode::Split(s2) = &out2 else { panic!() };
        assert!((s2.weights[0] - 0.1).abs() < 1e-9);
    }

    #[test]
    fn set_ratio_matches_a_gap_drag_and_is_clamped() {
        let e = LayoutEngine::new(0.0, 0.1);
        // Two children: a ratio of 0.3 is exactly a gap drag of -0.2 from the
        // even split. The desktop leaf sits beside the inner split so the tree
        // stays valid.
        let inner = LayoutNode::split("inner", Axis::X, vec![panel("a"), panel("b")]);
        let two = LayoutNode::split("root", Axis::X, vec![inner, LayoutNode::desktop()]);
        let ratio = e.set_ratio("p-a", 0.3, &two).unwrap();
        let drag = e.resizing_gap("p-a", "p-b", -0.2, &two).unwrap();
        let LayoutNode::Split(r) = ratio.node("inner").unwrap() else { panic!() };
        let LayoutNode::Split(d) = drag.node("inner").unwrap() else { panic!() };
        assert!((r.weights[0] - 0.3).abs() < 1e-9);
        assert!((r.weights[0] - d.weights[0]).abs() < 1e-9);
        assert!((r.weights[1] - d.weights[1]).abs() < 1e-9);
        // Below the minimum share, the clamp holds.
        let low = e.set_ratio("p-a", 0.0, &two).unwrap();
        let LayoutNode::Split(l) = low.node("inner").unwrap() else { panic!() };
        assert!((l.weights[0] - 0.1).abs() < 1e-9);
        // A three-child split gives the named child its share and keeps the
        // siblings' relative proportions.
        let inner3 = LayoutNode::split("inner", Axis::X, vec![panel("a"), panel("b"), panel("c")]);
        let three = LayoutNode::split("root", Axis::X, vec![inner3, LayoutNode::desktop()]);
        let set = e.set_ratio("p-a", 0.4, &three).unwrap();
        let LayoutNode::Split(t) = set.node("inner").unwrap() else { panic!() };
        assert!((t.weights[0] - 0.4).abs() < 1e-9);
        assert!((t.weights[1] - 0.3).abs() < 1e-9);
        assert!((t.weights[2] - 0.3).abs() < 1e-9);
        assert!(e.set_ratio("p-a", f64::NAN, &two).is_err());
    }

    #[test]
    fn neighbour_picks_the_adjacent_tile() {
        let e = LayoutEngine::default();
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b"), panel("c"), LayoutNode::desktop()]);
        assert_eq!(e.neighbour("p-a", Direction::Right, &tree, frame()).as_deref(), Some("p-b"));
        assert_eq!(e.neighbour("p-c", Direction::Left, &tree, frame()).as_deref(), Some("p-b"));
        assert_eq!(e.neighbour("p-a", Direction::Left, &tree, frame()), None);
    }

    #[test]
    fn path_and_zoom_target() {
        let e = LayoutEngine::default();
        let inner = LayoutNode::split("inner", Axis::Y, vec![panel("b"), panel("c")]);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), inner, LayoutNode::desktop()]);
        assert_eq!(e.path("p-c", &tree), vec!["root", "inner", "p-c"]);
        assert_eq!(e.zoom_target("s-c", &tree).as_deref(), Some("inner"));
        assert_eq!(e.zoom_target("s-a", &tree).as_deref(), Some("p-a"));
    }

    #[test]
    fn arrange_is_balanced_and_valid() {
        let e = LayoutEngine::default();
        let panels = vec![panel("a"), panel("b"), panel("c"), panel("d"), panel("e")];
        let tree = e.arrange(panels, 0.2);
        tree.validate().unwrap();
        assert!(tree.nesting_depth() >= 3);
        let r = e.rects(&tree, frame());
        assert_eq!(r.len(), 11); // 5 panels + 4 splits + desktop + root
    }

    #[test]
    fn tabbing_replaces_panel() {
        let e = LayoutEngine::default();
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b"), LayoutNode::desktop()]);
        let out = e
            .tabbing("s-a", vec!["s-a".into(), "s-x".into()], &tree)
            .unwrap();
        let p = out.panel_containing("s-x").unwrap();
        assert!(p.is_tab_group());
        assert_eq!(p.id, "p-a");
    }

    // MARK: minimum sizes

    fn floors(pairs: &[(&str, f64, f64)]) -> Minimums {
        pairs
            .iter()
            .map(|(id, w, h)| (format!("p-{id}"), (*w, *h)))
            .collect()
    }

    fn rect_of(rects: &[(String, Rect)], id: &str) -> Rect {
        rects.iter().find(|(nid, _)| nid == id).unwrap().1
    }

    /// The property the fix exists for: a frame narrower than the window's
    /// minimum is where the WM grows the window over its neighbour.
    #[test]
    fn a_tile_is_never_smaller_than_its_window_minimum() {
        let e = LayoutEngine::new(6.0, 0.05);
        // Two windows side by side, the left one unable to go below 552 px —
        // the Firefox-meets-terminal case that overlapped on 2026-11-29.
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b")]);
        let mins = floors(&[("a", 552.0, 0.0), ("b", 53.0, 0.0)]);
        let r = e.rects_with(&tree, frame(), &mins);
        let a = rect_of(&r, "p-a");
        let b = rect_of(&r, "p-b");
        assert!(a.w >= 552.0, "a got {}", a.w);
        assert!(b.w >= 53.0, "b got {}", b.w);
        // The floors are taken out of the space, not added on top of it: the
        // tiles stay inside the frame and do not overlap.
        assert!(b.max_x() <= frame().max_x() + 1e-9);
        assert!(a.max_x() <= b.x + 1e-9, "the tiles overlap");
        assert!((a.w + b.w + 6.0 - frame().w).abs() < 1e-6, "the split stopped filling its frame");
    }

    #[test]
    fn minimums_leave_a_layout_without_floors_alone() {
        let e = LayoutEngine::new(10.0, 0.05);
        let tree = LayoutNode::Split(Split::with_weights(
            "root",
            Axis::X,
            vec![panel("a"), panel("b")],
            vec![0.25, 0.75],
        ));
        assert_eq!(e.rects_with(&tree, frame(), &Minimums::new()), e.rects(&tree, frame()));
    }

    #[test]
    fn a_floor_that_already_fits_changes_nothing() {
        let e = LayoutEngine::new(10.0, 0.05);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b")]);
        let mins = floors(&[("a", 100.0, 0.0), ("b", 100.0, 0.0)]);
        let r = e.rects_with(&tree, frame(), &mins);
        // 50/50 of 990 px still beats both floors, so it is the layout.
        assert!((rect_of(&r, "p-a").w - 495.0).abs() < 1e-9);
    }

    /// A floor three levels down reaches the parent that divides the space: a
    /// split cannot hand its subtree less than the subtree's own minimum.
    #[test]
    fn a_nested_floor_reaches_the_split_that_divides_it() {
        let e = LayoutEngine::new(6.0, 0.05);
        // A lopsided column: the small child would get 118 px of the 600 px
        // frame, under the 150 px its window needs, and the sibling must give
        // the difference up.
        let inner = LayoutNode::Split(Split::with_weights(
            "inner",
            Axis::Y,
            vec![panel("b"), panel("c")],
            vec![0.8, 0.2],
        ));
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), inner]);
        let mins = floors(&[("a", 0.0, 0.0), ("b", 0.0, 150.0), ("c", 0.0, 150.0)]);
        let r = e.rects_with(&tree, frame(), &mins);
        let b = rect_of(&r, "p-b");
        let c = rect_of(&r, "p-c");
        assert!(b.h >= 150.0 - 1e-9, "b got {}", b.h);
        assert!(c.h >= 150.0 - 1e-9, "c got {}", c.h);
        assert!(b.max_y() <= c.y + 1e-9);
        assert!((b.h + c.h + 6.0 - frame().h).abs() < 1e-6, "the column stopped filling its frame");
    }

    /// A floor on the axis a split does *not* divide is shared, not added: all
    /// children get the parent's width, so the largest floor is the group's.
    #[test]
    fn a_cross_axis_floor_belongs_to_the_whole_group() {
        let e = LayoutEngine::new(6.0, 0.05);
        let inner = LayoutNode::split("inner", Axis::Y, vec![panel("b"), panel("c")]);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), inner]);
        let mins = floors(&[("a", 0.0, 0.0), ("b", 700.0, 0.0), ("c", 700.0, 0.0)]);
        let r = e.rects_with(&tree, frame(), &mins);
        let b = rect_of(&r, "p-b");
        let c = rect_of(&r, "p-c");
        let a = rect_of(&r, "p-a");
        assert!(b.w >= 700.0 && c.w >= 700.0, "{} / {}", b.w, c.w);
        assert!((b.w - c.w).abs() < 1e-9, "stacked siblings drifted apart");
        assert!((a.w + b.w + 6.0 - frame().w).abs() < 1e-6);
    }

    /// When the floors cannot all fit, no arrangement honours them. The weights
    /// must still fill the frame exactly: overflowing tiles would overlap *and*
    /// leave the screen, and the WM clamps one window either way.
    /// The alternating tree can hand a group an axis its floors do not fit: two
    /// tall-minimum windows side by side in a short frame come out under their
    /// floors and the WM grows one over the other. Stacked they fit, so the
    /// split takes the axis the frame and the floors allow.
    #[test]
    fn a_split_takes_the_axis_its_floors_fit() {
        let e = LayoutEngine::new(6.0, 0.05);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b")]);
        // 700 px wide each cannot stand side by side in 1000 px, but 250 px
        // tall each stacks inside 600 px.
        let mins = floors(&[("a", 700.0, 250.0), ("b", 700.0, 250.0)]);
        let x_only = e.rects(&tree, frame());
        assert!(rect_of(&x_only, "p-a").w < 700.0, "the alternating shape was not the crushed one");
        let r = e.rects_with(&tree, frame(), &mins);
        let a = rect_of(&r, "p-a");
        let b = rect_of(&r, "p-b");
        assert!(a.w >= 700.0 && b.w >= 700.0, "a split on the floorless axis: {} / {}", a.w, b.w);
        assert!(a.h >= 250.0 - 1e-9 && b.h >= 250.0 - 1e-9, "{} / {}", a.h, b.h);
        assert!((a.x - b.x).abs() < 1e-9, "the split did not stack");
        assert!(a.max_y() <= b.y + 1e-9, "the tiles overlap");
        assert!((a.h + b.h + 6.0 - frame().h).abs() < 1e-6, "the split stopped filling its frame");
    }

    #[test]
    fn floors_that_cannot_fit_fall_back_to_the_weights() {
        let e = LayoutEngine::new(6.0, 0.05);
        let tree = LayoutNode::split("root", Axis::X, vec![panel("a"), panel("b")]);
        let mins = floors(&[("a", 900.0, 0.0), ("b", 900.0, 0.0)]);
        let r = e.rects_with(&tree, frame(), &mins);
        let a = rect_of(&r, "p-a");
        let b = rect_of(&r, "p-b");
        assert!((a.w - b.w).abs() < 1e-9, "the weights were not respected");
        assert!(b.max_x() <= frame().max_x() + 1e-9, "the split left its frame");
    }

    #[test]
    fn a_collapsed_desktop_leaf_keeps_no_space_and_no_floor() {
        let e = LayoutEngine::new(6.0, 0.05);
        let tree = LayoutNode::Split(Split::with_weights(
            "root",
            Axis::X,
            vec![panel("a"), LayoutNode::desktop()],
            vec![1.0, 0.0],
        ));
        let r = e.rects_with(&tree, frame(), &Minimums::new());
        let d = rect_of(&r, "desktop");
        assert!(d.w.abs() < 1e-9);
        assert!((rect_of(&r, "p-a").w - frame().w).abs() < 1e-9);
    }
}
