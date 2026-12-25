//! Incremental bounded subtree rebuilds for `DynamicTree`.

use crate::tree::{DynamicTree, NULL_NODE};
use aero_math::Aabb;

impl DynamicTree {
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
