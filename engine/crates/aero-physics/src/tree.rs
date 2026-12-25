//! Dynamic AABB tree with fat boxes, incremental rotation, and partial subtree rebuilds.

use crate::types::fmax;
use aero_math::{Aabb, Ray, Vec3};

pub const NULL_NODE: u32 = u32::MAX;

/// Margin added around moving objects so small steps avoid tree removal/reinsertion.
const FAT_MARGIN: f32 = 0.08;
const FAT_DISPLACEMENT_MULT: f32 = 2.0;

#[derive(Clone, Debug)]
struct TreeNode {
    bounds: Aabb,
    user: u32,
    parent: u32,
    child1: u32,
    child2: u32,
    height: i32,
    moved: bool,
}

/// SAH-guided dynamic BVH storing user `u32` body indices in its leaves.
#[derive(Clone, Debug)]
pub struct DynamicTree {
    nodes: Vec<TreeNode>,
    root: u32,
    free_list: u32,
    node_count: usize,
    pub rebuild_cursor: u32,
}

impl Default for DynamicTree {
    fn default() -> Self {
        Self::new()
    }
}

impl DynamicTree {
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            root: NULL_NODE,
            free_list: NULL_NODE,
            node_count: 0,
            rebuild_cursor: 0,
        }
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.root = NULL_NODE;
        self.free_list = NULL_NODE;
        self.node_count = 0;
        self.rebuild_cursor = 0;
    }

    pub fn len(&self) -> usize {
        self.node_count
    }

    pub fn is_empty(&self) -> bool {
        self.node_count == 0
    }

    fn alloc_node(&mut self) -> u32 {
        if self.free_list == NULL_NODE {
            let id = self.nodes.len() as u32;
            self.nodes.push(TreeNode {
                bounds: Aabb::EMPTY,
                user: NULL_NODE,
                parent: NULL_NODE,
                child1: NULL_NODE,
                child2: NULL_NODE,
                height: -1,
                moved: false,
            });
            return id;
        }
        let id = self.free_list;
        self.free_list = self.nodes[id as usize].parent;
        let n = &mut self.nodes[id as usize];
        n.parent = NULL_NODE;
        n.child1 = NULL_NODE;
        n.child2 = NULL_NODE;
        n.height = 0;
        n.moved = false;
        id
    }

    fn free_node(&mut self, id: u32) {
        let n = &mut self.nodes[id as usize];
        n.parent = self.free_list;
        n.height = -1;
        n.user = NULL_NODE;
        n.moved = false;
        self.free_list = id;
    }

    /// Inserts a leaf with fat margin around `tight` and returns its proxy handle.
    pub fn insert(&mut self, tight: Aabb, user: u32) -> u32 {
        let id = self.alloc_node();
        self.nodes[id as usize].bounds = tight.grow(FAT_MARGIN);
        self.nodes[id as usize].user = user;
        self.nodes[id as usize].height = 0;
        self.nodes[id as usize].moved = true;
        self.insert_leaf(id);
        self.node_count += 1;
        id
    }

    pub fn remove(&mut self, proxy: u32) {
        if proxy as usize >= self.nodes.len() || self.nodes[proxy as usize].height != 0 {
            return;
        }
        self.remove_leaf(proxy);
        self.free_node(proxy);
        self.node_count = self.node_count.saturating_sub(1);
    }

    /// Updates a proxy if `tight` leaves its fat box or shrank drastically. Returns true if moved.
    pub fn update(&mut self, proxy: u32, tight: Aabb, displacement: Vec3) -> bool {
        if proxy as usize >= self.nodes.len() || self.nodes[proxy as usize].height != 0 {
            return false;
        }
        let fat = expand_fat(tight, displacement);
        let cur = self.nodes[proxy as usize].bounds;
        if cur.min.x <= tight.min.x && cur.min.y <= tight.min.y && cur.min.z <= tight.min.z
            && cur.max.x >= tight.max.x && cur.max.y >= tight.max.y && cur.max.z >= tight.max.z
        {
            // Keep fat box unless it became excessively bloated (> 4x fat box).
            let huge = fat.grow(FAT_MARGIN * 4.0);
            if huge.min.x <= cur.min.x && huge.min.y <= cur.min.y && huge.min.z <= cur.min.z
                && huge.max.x >= cur.max.x && huge.max.y >= cur.max.y && huge.max.z >= cur.max.z
            {
                return false;
            }
        }
        self.remove_leaf(proxy);
        self.nodes[proxy as usize].bounds = fat;
        self.nodes[proxy as usize].moved = true;
        self.insert_leaf(proxy);
        true
    }

    /// Refits leaf bounds in place without changing topology (call before `repair_moved` if desired).
    pub fn fat_bounds(&self, proxy: u32) -> Aabb {
        self.nodes[proxy as usize].bounds
    }

    pub fn take_moved(&mut self, proxy: u32) -> bool {
        let m = self.nodes[proxy as usize].moved;
        self.nodes[proxy as usize].moved = false;
        m
    }

    pub fn mark_moved(&mut self, proxy: u32) {
        if (proxy as usize) < self.nodes.len() {
            self.nodes[proxy as usize].moved = true;
        }
    }

    /// Calls `visit(user)` for every leaf overlapping `query`.
    pub fn query_aabb(&self, query: &Aabb, visit: &mut dyn FnMut(u32)) {
        if self.root == NULL_NODE {
            return;
        }
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = self.root;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp] as usize];
            if !n.bounds.overlaps(query) {
                continue;
            }
            if n.height == 0 {
                visit(n.user);
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.child1;
                stack[sp + 1] = n.child2;
                sp += 2;
            }
        }
    }

    /// Calls `visit(user, enter_t)` for every leaf hit by `ray` within `max_t`.
    /// Returning a smaller `f32` narrows `max_t` for early pruning.
    pub fn query_ray(&self, ray: &Ray, mut max_t: f32, visit: &mut dyn FnMut(u32, f32) -> f32) {
        if self.root == NULL_NODE {
            return;
        }
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = self.root;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp] as usize];
            let Some(t) = n.bounds.hit(ray, max_t) else { continue };
            if n.height == 0 {
                let next_max = visit(n.user, t);
                if next_max < max_t {
                    max_t = next_max;
                }
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.child1;
                stack[sp + 1] = n.child2;
                sp += 2;
            }
        }
    }

    /// Incrementally rebuilds a bounded subtree slice to preserve SAH quality over time.
    pub fn rebuild_incremental(&mut self, budget: usize) {
        if self.root == NULL_NODE || self.nodes.len() < 8 || budget == 0 {
            return;
        }
        let len = self.nodes.len() as u32;
        let mut visited = 0usize;
        let mut leaves = Vec::new();
        while visited < budget {
            let idx = self.rebuild_cursor % len;
            self.rebuild_cursor = self.rebuild_cursor.wrapping_add(1);
            visited += 1;
            let n = &self.nodes[idx as usize];
            if n.height >= 2 && n.height <= 6 {
                leaves.clear();
                self.collect_subtree_leaves(idx, &mut leaves);
                if leaves.len() >= 4 && leaves.len() <= 64 {
                    self.rebuild_subtree(idx, &mut leaves);
                }
                break;
            }
        }
    }

    fn collect_subtree_leaves(&self, node: u32, out: &mut Vec<u32>) {
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = node;
        while sp > 0 {
            sp -= 1;
            let cur = stack[sp];
            let n = &self.nodes[cur as usize];
            if n.height == 0 {
                out.push(cur);
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.child1;
                stack[sp + 1] = n.child2;
                sp += 2;
            }
        }
    }

    fn rebuild_subtree(&mut self, root_sub: u32, leaves: &mut [u32]) {
        let parent = self.nodes[root_sub as usize].parent;
        let was_c1 = if parent != NULL_NODE {
            self.nodes[parent as usize].child1 == root_sub
        } else {
            false
        };
        // Detach and collect internal nodes belonging to this subtree.
        let mut internals = Vec::new();
        let mut stack = vec![root_sub];
        while let Some(cur) = stack.pop() {
            if self.nodes[cur as usize].height > 0 {
                internals.push(cur);
                stack.push(self.nodes[cur as usize].child1);
                stack.push(self.nodes[cur as usize].child2);
            }
        }
        // Sort deterministically by centroid on longest axis for quick median SAH split.
        let new_sub = self.build_from_leaves(leaves, &mut internals);
        self.nodes[new_sub as usize].parent = parent;
        if parent == NULL_NODE {
            self.root = new_sub;
        } else if was_c1 {
            self.nodes[parent as usize].child1 = new_sub;
        } else {
            self.nodes[parent as usize].child2 = new_sub;
        }
        for unused in internals {
            self.free_node(unused);
        }
        self.refit_ancestors(parent);
    }

    fn build_from_leaves(&mut self, leaves: &mut [u32], internals: &mut Vec<u32>) -> u32 {
        if leaves.len() == 1 {
            return leaves[0];
        }
        let mut bb = Aabb::EMPTY;
        for &l in leaves.iter() {
            bb = bb.join(self.nodes[l as usize].bounds);
        }
        let ext = bb.max - bb.min;
        let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
        let nodes = &self.nodes;
        leaves.sort_unstable_by(|&a, &b| {
            let ca = nodes[a as usize].bounds.center()[axis];
            let cb = nodes[b as usize].bounds.center()[axis];
            ca.total_cmp(&cb).then_with(|| a.cmp(&b))
        });
        let mid = leaves.len() / 2;
        let (left_slice, right_slice) = leaves.split_at_mut(mid);
        let c1 = self.build_from_leaves(left_slice, internals);
        let c2 = self.build_from_leaves(right_slice, internals);
        let id = internals.pop().unwrap_or_else(|| self.alloc_node());
        let b1 = self.nodes[c1 as usize].bounds;
        let b2 = self.nodes[c2 as usize].bounds;
        let h1 = self.nodes[c1 as usize].height;
        let h2 = self.nodes[c2 as usize].height;
        self.nodes[id as usize].bounds = b1.join(b2);
        self.nodes[id as usize].child1 = c1;
        self.nodes[id as usize].child2 = c2;
        self.nodes[id as usize].height = 1 + if h1 > h2 { h1 } else { h2 };
        self.nodes[id as usize].user = NULL_NODE;
        self.nodes[c1 as usize].parent = id;
        self.nodes[c2 as usize].parent = id;
        id
    }

    fn insert_leaf(&mut self, leaf: u32) {
        if self.root == NULL_NODE {
            self.root = leaf;
            self.nodes[leaf as usize].parent = NULL_NODE;
            return;
        }
        let leaf_bb = self.nodes[leaf as usize].bounds;
        let mut idx = self.root;
        while self.nodes[idx as usize].height > 0 {
            let n = &self.nodes[idx as usize];
            let c1 = n.child1;
            let c2 = n.child2;
            let area = n.bounds.area();
            let combined_area = n.bounds.join(leaf_bb).area();
            let cost = 2.0 * combined_area;
            let inherit_cost = 2.0 * (combined_area - area);

            let cost1 = self.child_insert_cost(c1, leaf_bb, inherit_cost);
            let cost2 = self.child_insert_cost(c2, leaf_bb, inherit_cost);
            if cost < cost1 && cost < cost2 {
                break;
            }
            idx = if cost1 < cost2 { c1 } else { c2 };
        }
        let sibling = idx;
        let old_parent = self.nodes[sibling as usize].parent;
        let new_parent = self.alloc_node();
        self.nodes[new_parent as usize].parent = old_parent;
        self.nodes[new_parent as usize].bounds = leaf_bb.join(self.nodes[sibling as usize].bounds);
        self.nodes[new_parent as usize].height = self.nodes[sibling as usize].height + 1;
        self.nodes[new_parent as usize].child1 = sibling;
        self.nodes[new_parent as usize].child2 = leaf;
        self.nodes[sibling as usize].parent = new_parent;
        self.nodes[leaf as usize].parent = new_parent;

        if old_parent != NULL_NODE {
            if self.nodes[old_parent as usize].child1 == sibling {
                self.nodes[old_parent as usize].child1 = new_parent;
            } else {
                self.nodes[old_parent as usize].child2 = new_parent;
            }
        } else {
            self.root = new_parent;
        }
        self.refit_ancestors(new_parent);
    }

    fn child_insert_cost(&self, child: u32, leaf_bb: Aabb, inherit_cost: f32) -> f32 {
        let cn = &self.nodes[child as usize];
        let joined = leaf_bb.join(cn.bounds).area();
        if cn.height == 0 {
            joined + inherit_cost
        } else {
            (joined - cn.bounds.area()) + inherit_cost
        }
    }

    fn remove_leaf(&mut self, leaf: u32) {
        if leaf == self.root {
            self.root = NULL_NODE;
            return;
        }
        let parent = self.nodes[leaf as usize].parent;
        let grand = self.nodes[parent as usize].parent;
        let sibling = if self.nodes[parent as usize].child1 == leaf {
            self.nodes[parent as usize].child2
        } else {
            self.nodes[parent as usize].child1
        };
        if grand != NULL_NODE {
            if self.nodes[grand as usize].child1 == parent {
                self.nodes[grand as usize].child1 = sibling;
            } else {
                self.nodes[grand as usize].child2 = sibling;
            }
            self.nodes[sibling as usize].parent = grand;
            self.free_node(parent);
            self.refit_ancestors(grand);
        } else {
            self.root = sibling;
            self.nodes[sibling as usize].parent = NULL_NODE;
            self.free_node(parent);
        }
    }

    fn refit_ancestors(&mut self, mut idx: u32) {
        while idx != NULL_NODE {
            idx = self.balance(idx);
            let c1 = self.nodes[idx as usize].child1;
            let c2 = self.nodes[idx as usize].child2;
            let h1 = self.nodes[c1 as usize].height;
            let h2 = self.nodes[c2 as usize].height;
            self.nodes[idx as usize].height = 1 + if h1 > h2 { h1 } else { h2 };
            self.nodes[idx as usize].bounds = self.nodes[c1 as usize].bounds
                .join(self.nodes[c2 as usize].bounds);
            idx = self.nodes[idx as usize].parent;
        }
    }

    /// AVL tree rotation to keep tree height logarithmic.
    fn balance(&mut self, ia: u32) -> u32 {
        if self.nodes[ia as usize].height < 2 {
            return ia;
        }
        let ib = self.nodes[ia as usize].child1;
        let ic = self.nodes[ia as usize].child2;
        let diff = self.nodes[ic as usize].height - self.nodes[ib as usize].height;
        if diff > 1 {
            return self.rotate(ia, ib, ic, true);
        }
        if diff < -1 {
            return self.rotate(ia, ic, ib, false);
        }
        ia
    }

    fn rotate(&mut self, ia: u32, _low: u32, high: u32, right_heavy: bool) -> u32 {
        let hf = self.nodes[high as usize].child1;
        let hg = self.nodes[high as usize].child2;
        let parent = self.nodes[ia as usize].parent;
        self.nodes[high as usize].child1 = ia;
        self.nodes[high as usize].parent = parent;
        self.nodes[ia as usize].parent = high;
        if parent != NULL_NODE {
            if self.nodes[parent as usize].child1 == ia {
                self.nodes[parent as usize].child1 = high;
            } else {
                self.nodes[parent as usize].child2 = high;
            }
        } else {
            self.root = high;
        }
        let (keep, move_down) = if self.nodes[hf as usize].height > self.nodes[hg as usize].height {
            (hf, hg)
        } else {
            (hg, hf)
        };
        self.nodes[high as usize].child2 = keep;
        self.nodes[keep as usize].parent = high;
        if right_heavy {
            self.nodes[ia as usize].child2 = move_down;
        } else {
            self.nodes[ia as usize].child1 = move_down;
        }
        self.nodes[move_down as usize].parent = ia;
        let ac1 = self.nodes[ia as usize].child1;
        let ac2 = self.nodes[ia as usize].child2;
        self.nodes[ia as usize].bounds = self.nodes[ac1 as usize].bounds
            .join(self.nodes[ac2 as usize].bounds);
        let ah1 = self.nodes[ac1 as usize].height;
        let ah2 = self.nodes[ac2 as usize].height;
        self.nodes[ia as usize].height = 1 + if ah1 > ah2 { ah1 } else { ah2 };
        let hc1 = self.nodes[high as usize].child1;
        let hc2 = self.nodes[high as usize].child2;
        self.nodes[high as usize].bounds = self.nodes[hc1 as usize].bounds
            .join(self.nodes[hc2 as usize].bounds);
        let hh1 = self.nodes[hc1 as usize].height;
        let hh2 = self.nodes[hc2 as usize].height;
        self.nodes[high as usize].height = 1 + if hh1 > hh2 { hh1 } else { hh2 };
        high
    }

    /// Parallel-friendly pair collection for a single moved leaf against the tree.
    pub fn collect_overlaps(&self, query: &Aabb, self_user: u32, out: &mut Vec<u32>) {
        if self.root == NULL_NODE {
            return;
        }
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = self.root;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp] as usize];
            if !n.bounds.overlaps(query) {
                continue;
            }
            if n.height == 0 {
                if n.user != self_user {
                    out.push(n.user);
                }
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.child1;
                stack[sp + 1] = n.child2;
                sp += 2;
            }
        }
    }

    /// Computes tree height for tests and diagnostics.
    pub fn height(&self) -> i32 {
        if self.root == NULL_NODE { 0 } else { self.nodes[self.root as usize].height }
    }
}

fn expand_fat(tight: Aabb, disp: Vec3) -> Aabb {
    let mut b = tight.grow(FAT_MARGIN);
    let dx = disp.x * FAT_DISPLACEMENT_MULT;
    let dy = disp.y * FAT_DISPLACEMENT_MULT;
    let dz = disp.z * FAT_DISPLACEMENT_MULT;
    if dx < 0.0 { b.min.x += dx; } else { b.max.x += dx; }
    if dy < 0.0 { b.min.y += dy; } else { b.max.y += dy; }
    if dz < 0.0 { b.min.z += dz; } else { b.max.z += dz; }
    // Avoid NaN growth corrupting the tree.
    b.min.x = fmax(b.min.x, -1e9);
    b.min.y = fmax(b.min.y, -1e9);
    b.min.z = fmax(b.min.z, -1e9);
    b
}
