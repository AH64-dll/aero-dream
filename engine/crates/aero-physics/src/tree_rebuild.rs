//! Incremental bounded subtree rebuilds for `DynamicTree`.

use crate::tree::{DynamicTree, NULL_NODE};
use aero_math::{Aabb, Vec3};

/// Spreads ten bits, with two free ones after each.
fn spread(mut x: u32) -> u32 {
    x = (x | x << 16) & 0x0300_00ff;
    x = (x | x << 8) & 0x0300_f00f;
    x = (x | x << 4) & 0x030c_30c3;
    (x | x << 2) & 0x0924_9249
}

/// Fits all boxes anew this often before the whole tree is built again.
const FITS: u32 = 48;

impl DynamicTree {
    /// Many proxies at once, each with its box and how far it is going to move. When most things fly around, moving them
    /// in the tree one by one costs more than everything else.
    pub fn update_many(&mut self, all: impl Iterator<Item = (u32, Aabb, Vec3)>) {
        self.update_many_inner(all, true);
    }

    /// Like `update_many`, skipping box-shrink churn when thousands of debris pieces move at once.
    pub fn update_many_no_shrink(&mut self, all: impl Iterator<Item = (u32, Aabb, Vec3)>) {
        self.update_many_inner(all, false);
    }

    fn update_many_inner(&mut self, all: impl Iterator<Item = (u32, Aabb, Vec3)>, shrink: bool) {
        let mut changed = std::mem::take(&mut self.changed);
        changed.clear();
        if shrink {
            changed.extend(all.filter_map(|(proxy, tight, way)| Some((proxy, self.outgrown(proxy, tight, way)?))));
        } else {
            let holds = |a: &Aabb, b: &Aabb| a.min.min(b.min) == a.min && a.max.max(b.max) == a.max;
            for (proxy, tight, way) in all {
                if proxy as usize >= self.nodes.len() || self.meta[proxy as usize].height != 0 {
                    continue;
                }
                let now = self.nodes[proxy as usize].bounds();
                if !holds(&now, &tight) {
                    let fat = Aabb {
                        min: tight.min.min(tight.min + way) - Vec3::splat(0.35),
                        max: tight.max.max(tight.max + way) + Vec3::splat(0.35),
                    };
                    changed.push((proxy, fat));
                }
            }
        }
        if changed.is_empty() {
            self.changed = changed;
            return;
        }
        if changed.len() < 256 || changed.len() * 12 < self.len() {
            self.topo_valid = false;
            changed.iter().for_each(|(proxy, fat)| self.put(*proxy, *fat));
        } else {
            self.stale += 1;
            if self.stale > FITS {
                changed.iter().for_each(|(proxy, fat)| self.nodes[*proxy as usize].set_bounds(*fat));
                self.build_whole();
            } else if !shrink {
                // Grow only dirty ancestors until reaching one that already encloses `fat`.
                for &(proxy, fat) in &changed {
                    self.nodes[proxy as usize].set_bounds(fat);
                    let mut p = self.meta[proxy as usize].parent;
                    while p != NULL_NODE {
                        let n = &mut self.nodes[p as usize];
                        let old = n.bounds();
                        let next = old.join(fat);
                        if old.min == next.min && old.max == next.max {
                            break;
                        }
                        n.set_bounds(next);
                        p = self.meta[p as usize].parent;
                    }
                }
            } else {
                // Refit only ancestors of changed leaves, deepest-first by height.
                self.rebuild_stack.clear();
                for &(proxy, fat) in &changed {
                    self.nodes[proxy as usize].set_bounds(fat);
                    let mut p = self.meta[proxy as usize].parent;
                    while p != NULL_NODE {
                        if self.meta[p as usize].moved {
                            break;
                        }
                        self.meta[p as usize].moved = true;
                        self.rebuild_stack.push(p);
                        p = self.meta[p as usize].parent;
                    }
                }
                let meta = &self.meta;
                self.rebuild_stack.sort_unstable_by_key(|&id| meta[id as usize].height);
                for i in 0..self.rebuild_stack.len() {
                    let id = self.rebuild_stack[i];
                    self.meta[id as usize].moved = false;
                    let n = self.nodes[id as usize];
                    let both = self.nodes[n.c1 as usize].bounds().join(self.nodes[n.c2 as usize].bounds());
                    self.nodes[id as usize].set_bounds(both);
                }
            }
        }
        self.changed = changed;
    }

    /// All nodes in an order in which parents come before what is under them.
    fn collect_whole(&mut self) {
        self.rebuild_leaves.clear();
        self.rebuild_internals.clear();
        self.rebuild_stack.clear();
        if self.root != NULL_NODE {
            self.rebuild_stack.push(self.root);
        }
        while let Some(cur) = self.rebuild_stack.pop() {
            let n = &self.nodes[cur as usize];
            if n.is_leaf() {
                self.rebuild_leaves.push(cur);
            } else {
                self.rebuild_internals.push(cur);
                self.rebuild_stack.push(n.c1);
                self.rebuild_stack.push(n.c2);
            }
        }
    }

    #[allow(dead_code)]
    fn fit_whole(&mut self) {
        if !self.topo_valid {
            self.collect_whole();
            self.topo_valid = true;
        }
        for i in self.rebuild_internals.iter().rev() {
            let n = self.nodes[*i as usize];
            let both = self.nodes[n.c1 as usize].bounds().join(self.nodes[n.c2 as usize].bounds());
            self.nodes[*i as usize].set_bounds(both);
        }
    }

    /// Builds it from nothing: leaves in the order of a curve that keeps near things together.
    fn build_whole(&mut self) {
        self.stale = 0;
        self.collect_whole();
        if self.rebuild_leaves.len() < 2 {
            return;
        }
        let mut around = Aabb::EMPTY;
        for l in &self.rebuild_leaves {
            let c = self.nodes[*l as usize].bounds().center();
            around = Aabb { min: around.min.min(c), max: around.max.max(c) };
        }
        let whole = (around.max - around.min).max(Vec3::splat(1e-3));
        let mut keys = std::mem::take(&mut self.keys);
        keys.clear();
        keys.extend(self.rebuild_leaves.iter().map(|l| {
            let c = self.nodes[*l as usize].bounds().center() - around.min;
            let cell = |v: f32, w: f32| spread((v / w * 1023.0) as u32);
            (cell(c.x, whole.x) << 2 | cell(c.y, whole.y) << 1 | cell(c.z, whole.z), *l)
        }));
        keys.sort_unstable();
        let mut internals = std::mem::take(&mut self.rebuild_internals);
        self.root = self.build_range(&keys, &mut internals);
        self.meta[self.root as usize].parent = NULL_NODE;
        self.rebuild_internals = internals;
        self.keys = keys;
        self.topo_valid = false;
    }

    fn build_range(&mut self, keys: &[(u32, u32)], internals: &mut Vec<u32>) -> u32 {
        if let [one] = keys {
            return one.1;
        }
        let (first, last) = (keys[0].0, keys[keys.len() - 1].0);
        // Where the highest bit that differs changes, or in the middle if none does.
        let split = if first == last {
            keys.len() / 2
        } else {
            let bit = 31 - (first ^ last).leading_zeros();
            keys.partition_point(|k| k.0 >> bit == first >> bit)
        };
        let c1 = self.build_range(&keys[..split], internals);
        let c2 = self.build_range(&keys[split..], internals);
        let id = internals.pop().unwrap_or_else(|| self.alloc_node());
        let both = self.nodes[c1 as usize].bounds().join(self.nodes[c2 as usize].bounds());
        let n = &mut self.nodes[id as usize];
        n.set_bounds(both);
        (n.c1, n.c2) = (c1, c2);
        self.meta[id as usize].height = 1 + self.meta[c1 as usize].height.max(self.meta[c2 as usize].height);
        (self.meta[c1 as usize].parent, self.meta[c2 as usize].parent) = (id, id);
        id
    }

    /// Rebuilds a bounded subtree slice using reusable buffers (zero per-step allocations).
    pub fn rebuild_incremental(&mut self, budget: usize) {
        if self.root == NULL_NODE || self.nodes.len() < 8 || budget == 0 {
            return;
        }
        let len = self.nodes.len() as u32;
        let mut visited = 0usize;
        while visited < budget {
            let idx = self.rebuild_cursor % len;
            self.rebuild_cursor = self.rebuild_cursor.wrapping_add(1);
            visited += 1;
            let h = self.meta[idx as usize].height;
            if (2..=6).contains(&h) {
                self.rebuild_leaves.clear();
                self.collect_subtree_leaves(idx);
                if self.rebuild_leaves.len() >= 4 && self.rebuild_leaves.len() <= 64 {
                    self.rebuild_subtree(idx);
                }
                break;
            }
        }
    }

    fn collect_subtree_leaves(&mut self, node: u32) {
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = node;
        while sp > 0 {
            sp -= 1;
            let cur = stack[sp];
            let n = &self.nodes[cur as usize];
            if n.is_leaf() {
                self.rebuild_leaves.push(cur);
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.c1;
                stack[sp + 1] = n.c2;
                sp += 2;
            }
        }
    }

    fn rebuild_subtree(&mut self, root_sub: u32) {
        let parent = self.meta[root_sub as usize].parent;
        let was_c1 = parent != NULL_NODE && self.nodes[parent as usize].c1 == root_sub;
        self.rebuild_internals.clear();
        self.rebuild_stack.clear();
        self.rebuild_stack.push(root_sub);
        while let Some(cur) = self.rebuild_stack.pop() {
            if self.meta[cur as usize].height > 0 {
                self.rebuild_internals.push(cur);
                self.rebuild_stack.push(self.nodes[cur as usize].c1);
                self.rebuild_stack.push(self.nodes[cur as usize].c2);
            }
        }
        let mut leaves = std::mem::take(&mut self.rebuild_leaves);
        let mut internals = std::mem::take(&mut self.rebuild_internals);
        let new_sub = self.build_from_leaves(&mut leaves, &mut internals);
        self.meta[new_sub as usize].parent = parent;
        if parent == NULL_NODE {
            self.root = new_sub;
        } else if was_c1 {
            self.nodes[parent as usize].c1 = new_sub;
        } else {
            self.nodes[parent as usize].c2 = new_sub;
        }
        for unused in internals.drain(..) {
            self.free_node(unused);
        }
        self.rebuild_leaves = leaves;
        self.rebuild_internals = internals;
        self.topo_valid = false;
        self.refit_ancestors(parent);
    }

    fn build_from_leaves(&mut self, leaves: &mut [u32], internals: &mut Vec<u32>) -> u32 {
        if leaves.len() == 1 {
            return leaves[0];
        }
        let mut bb = Aabb::EMPTY;
        for &l in leaves.iter() {
            bb = bb.join(self.nodes[l as usize].bounds());
        }
        let ext = bb.max - bb.min;
        let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
        let nodes = &self.nodes;
        leaves.sort_unstable_by(|&a, &b| {
            let ca = nodes[a as usize].bounds().center()[axis];
            let cb = nodes[b as usize].bounds().center()[axis];
            ca.total_cmp(&cb).then_with(|| a.cmp(&b))
        });
        let mid = leaves.len() / 2;
        let (left_slice, right_slice) = leaves.split_at_mut(mid);
        let c1 = self.build_from_leaves(left_slice, internals);
        let c2 = self.build_from_leaves(right_slice, internals);
        let id = internals.pop().unwrap_or_else(|| self.alloc_node());
        let b1 = self.nodes[c1 as usize].bounds();
        let b2 = self.nodes[c2 as usize].bounds();
        let h1 = self.meta[c1 as usize].height;
        let h2 = self.meta[c2 as usize].height;
        self.nodes[id as usize].set_bounds(b1.join(b2));
        self.nodes[id as usize].c1 = c1;
        self.nodes[id as usize].c2 = c2;
        self.meta[id as usize].height = 1 + if h1 > h2 { h1 } else { h2 };
        self.meta[c1 as usize].parent = id;
        self.meta[c2 as usize].parent = id;
        id
    }

}
