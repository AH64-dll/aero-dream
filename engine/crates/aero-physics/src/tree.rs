//! Compact 32-byte dynamic AABB tree with cold metadata, fat boxes, and near-first rays.

use crate::types::fmax;
use aero_math::{Aabb, Ray, Vec3};

pub const NULL_NODE: u32 = u32::MAX;

/// Margin around proxies so small steps avoid remove/reinsert churn.
const FAT_MARGIN: f32 = 0.05;
const FAT_DISPLACEMENT_MULT: f32 = 2.0;

/// Cache-friendly 32-byte node storing only hot traversal data.
/// Leaves set `c2 == NULL_NODE` and store the user body index in `c1`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub(crate) struct TreeNode {
    pub(crate) min_x: f32,
    pub(crate) min_y: f32,
    pub(crate) min_z: f32,
    pub(crate) c1: u32,
    pub(crate) max_x: f32,
    pub(crate) max_y: f32,
    pub(crate) max_z: f32,
    pub(crate) c2: u32,
}

impl TreeNode {
    #[inline]
    fn empty() -> Self {
        Self {
            min_x: 0.0, min_y: 0.0, min_z: 0.0, c1: NULL_NODE,
            max_x: 0.0, max_y: 0.0, max_z: 0.0, c2: NULL_NODE,
        }
    }

    #[inline]
    pub(crate) fn bounds(&self) -> Aabb {
        Aabb {
            min: Vec3::new(self.min_x, self.min_y, self.min_z),
            max: Vec3::new(self.max_x, self.max_y, self.max_z),
        }
    }

    #[inline]
    pub(crate) fn set_bounds(&mut self, bb: Aabb) {
        self.min_x = bb.min.x; self.min_y = bb.min.y; self.min_z = bb.min.z;
        self.max_x = bb.max.x; self.max_y = bb.max.y; self.max_z = bb.max.z;
    }

    #[inline]
    pub(crate) fn is_leaf(&self) -> bool {
        self.c2 == NULL_NODE
    }

    #[inline]
    fn overlaps(&self, q: &Aabb) -> bool {
        self.min_x <= q.max.x && self.max_x >= q.min.x
            && self.min_y <= q.max.y && self.max_y >= q.min.y
            && self.min_z <= q.max.z && self.max_z >= q.min.z
    }

    /// Branchless slab hit test using precomputed inverse direction and `-origin * inv_dir`.
    #[inline(always)]
    fn hit_fma(&self, ix: f32, iy: f32, iz: f32, oox: f32, ooy: f32, ooz: f32, max_t: f32) -> f32 {
        let tx1 = self.min_x * ix + oox;
        let tx2 = self.max_x * ix + oox;
        let ty1 = self.min_y * iy + ooy;
        let ty2 = self.max_y * iy + ooy;
        let tz1 = self.min_z * iz + ooz;
        let tz2 = self.max_z * iz + ooz;
        let tmin = tx1.min(tx2).max(ty1.min(ty2)).max(tz1.min(tz2)).max(0.0);
        let tmax = tx1.max(tx2).min(ty1.max(ty2)).min(tz1.max(tz2)).min(max_t);
        if tmax >= tmin { tmin } else { f32::INFINITY }
    }
}

/// Cold topology fields separated from `TreeNode` so queries stay within L1/L2 cache.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NodeMeta {
    pub(crate) parent: u32,
    pub(crate) height: i32,
    pub(crate) moved: bool,
}

/// Computes a safe reciprocal avoiding `NaN` from `0.0 * inf` on axis-aligned rays.
#[inline(always)]
pub(crate) fn safe_inv_dir(d: f32) -> f32 {
    let denom = if d.abs() > 1e-20 { d } else { 1e-20_f32.copysign(d) };
    1.0 / denom
}

/// SAH-guided dynamic BVH storing user `u32` body indices in its leaves.
#[derive(Clone, Debug)]
pub struct DynamicTree {
    pub(crate) nodes: Vec<TreeNode>,
    pub(crate) meta: Vec<NodeMeta>,
    pub(crate) root: u32,
    free_list: u32,
    node_count: usize,
    pub rebuild_cursor: u32,
    // Reusable scratch buffers for zero-alloc incremental subtree rebuilds.
    pub(crate) rebuild_leaves: Vec<u32>,
    pub(crate) rebuild_internals: Vec<u32>,
    pub(crate) rebuild_stack: Vec<u32>,
    pub(crate) changed: Vec<(u32, Aabb)>,
    pub(crate) keys: Vec<(u32, u32)>,
    /// How often all boxes were changed since the whole tree was built.
    pub(crate) stale: u32,
    /// True while `rebuild_internals` still holds a valid topological order.
    pub(crate) topo_valid: bool,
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
            meta: Vec::new(),
            root: NULL_NODE,
            free_list: NULL_NODE,
            node_count: 0,
            rebuild_cursor: 0,
            rebuild_leaves: Vec::new(),
            rebuild_internals: Vec::new(),
            rebuild_stack: Vec::new(),
            changed: Vec::new(),
            keys: Vec::new(),
            stale: 0,
            topo_valid: false,
        }
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.meta.clear();
        self.root = NULL_NODE;
        self.free_list = NULL_NODE;
        self.node_count = 0;
        self.rebuild_cursor = 0;
        self.topo_valid = false;
    }

    pub fn len(&self) -> usize {
        self.node_count
    }

    pub fn is_empty(&self) -> bool {
        self.node_count == 0
    }

    pub(crate) fn alloc_node(&mut self) -> u32 {
        if self.free_list == NULL_NODE {
            let id = self.nodes.len() as u32;
            self.nodes.push(TreeNode::empty());
            self.meta.push(NodeMeta { parent: NULL_NODE, height: -1, moved: false });
            return id;
        }
        let id = self.free_list;
        self.free_list = self.meta[id as usize].parent;
        self.nodes[id as usize] = TreeNode::empty();
        self.meta[id as usize] = NodeMeta { parent: NULL_NODE, height: 0, moved: false };
        id
    }

    pub(crate) fn free_node(&mut self, id: u32) {
        self.meta[id as usize].parent = self.free_list;
        self.meta[id as usize].height = -1;
        self.meta[id as usize].moved = false;
        self.nodes[id as usize].c1 = NULL_NODE;
        self.nodes[id as usize].c2 = NULL_NODE;
        self.free_list = id;
    }

    /// Inserts a leaf with fat margin around `tight` and returns its proxy handle.
    pub fn insert(&mut self, tight: Aabb, user: u32) -> u32 {
        let id = self.alloc_node();
        self.nodes[id as usize].set_bounds(tight.grow(FAT_MARGIN));
        self.nodes[id as usize].c1 = user;
        self.nodes[id as usize].c2 = NULL_NODE;
        self.meta[id as usize].height = 0;
        self.meta[id as usize].moved = true;
        self.insert_leaf(id);
        self.node_count += 1;
        self.topo_valid = false;
        id
    }

    pub fn remove(&mut self, proxy: u32) {
        if proxy as usize >= self.nodes.len() || self.meta[proxy as usize].height != 0 {
            return;
        }
        self.remove_leaf(proxy);
        self.free_node(proxy);
        self.node_count = self.node_count.saturating_sub(1);
        self.topo_valid = false;
    }

    /// Updates a proxy only if `tight` leaves its fat box or bloated past 4x margin.
    pub fn update(&mut self, proxy: u32, tight: Aabb, displacement: Vec3) -> bool {
        let Some(fat) = self.outgrown(proxy, tight, displacement) else { return false };
        self.put(proxy, fat);
        true
    }

    pub(crate) fn put(&mut self, proxy: u32, fat: Aabb) {
        self.remove_leaf(proxy);
        self.nodes[proxy as usize].set_bounds(fat);
        self.meta[proxy as usize].moved = true;
        self.insert_leaf(proxy);
    }

    /// The new box of a proxy that no longer fits its old one, or fits it far too loosely.
    pub(crate) fn outgrown(&self, proxy: u32, tight: Aabb, displacement: Vec3) -> Option<Aabb> {
        if proxy as usize >= self.nodes.len() || self.meta[proxy as usize].height != 0 {
            return None;
        }
        let holds = |a: &Aabb, b: &Aabb| a.min.min(b.min) == a.min && a.max.max(b.max) == a.max;
        let (now, fat) = (self.nodes[proxy as usize].bounds(), expand_fat(tight, displacement));
        let is_good = holds(&now, &tight) && holds(&fat.grow(FAT_MARGIN * 4.0), &now);
        (!is_good).then_some(fat)
    }

    pub fn fat_bounds(&self, proxy: u32) -> Aabb {
        self.nodes[proxy as usize].bounds()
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
            if !n.overlaps(query) {
                continue;
            }
            if n.is_leaf() {
                visit(n.c1);
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.c1;
                stack[sp + 1] = n.c2;
                sp += 2;
            }
        }
    }

    /// Traverses the BVH near-child-first keeping the closer child in registers.
    #[inline]
    pub fn query_ray<F>(&self, ray: &Ray, mut max_t: f32, mut visit: F)
    where
        F: FnMut(u32, f32) -> f32,
    {
        if self.root == NULL_NODE {
            return;
        }
        let ix = safe_inv_dir(ray.direction.x);
        let iy = safe_inv_dir(ray.direction.y);
        let iz = safe_inv_dir(ray.direction.z);
        let oox = -ray.origin.x * ix;
        let ooy = -ray.origin.y * iy;
        let ooz = -ray.origin.z * iz;
        let nodes = &self.nodes;
        let mut idx = self.root;
        let mut enter_t = nodes[idx as usize].hit_fma(ix, iy, iz, oox, ooy, ooz, max_t);
        if enter_t > max_t {
            return;
        }
        let mut stack = [(0u32, 0.0f32); 128];
        let mut sp = 0usize;
        loop {
            if enter_t <= max_t {
                let n = &nodes[idx as usize];
                if n.is_leaf() {
                    let next_max = visit(n.c1, enter_t);
                    if next_max < max_t {
                        max_t = next_max;
                    }
                } else {
                    let (c1, c2) = (n.c1, n.c2);
                    let t1 = nodes[c1 as usize].hit_fma(ix, iy, iz, oox, ooy, ooz, max_t);
                    let t2 = nodes[c2 as usize].hit_fma(ix, iy, iz, oox, ooy, ooz, max_t);
                    if t1 <= max_t && t2 <= max_t {
                        if t1 < t2 {
                            if sp < stack.len() { stack[sp] = (c2, t2); sp += 1; }
                            idx = c1; enter_t = t1;
                            continue;
                        }
                        if sp < stack.len() { stack[sp] = (c1, t1); sp += 1; }
                        idx = c2; enter_t = t2;
                        continue;
                    } else if t1 <= max_t {
                        idx = c1; enter_t = t1;
                        continue;
                    } else if t2 <= max_t {
                        idx = c2; enter_t = t2;
                        continue;
                    }
                }
            }
            if sp == 0 { break; }
            sp -= 1;
            let next = stack[sp];
            idx = next.0;
            enter_t = next.1;
        }
    }


    fn insert_leaf(&mut self, leaf: u32) {
        if self.root == NULL_NODE {
            self.root = leaf;
            self.meta[leaf as usize].parent = NULL_NODE;
            return;
        }
        let leaf_bb = self.nodes[leaf as usize].bounds();
        let mut idx = self.root;
        while self.meta[idx as usize].height > 0 {
            let n = self.nodes[idx as usize];
            let bb = n.bounds();
            let area = bb.area();
            let combined_area = bb.join(leaf_bb).area();
            let cost = 2.0 * combined_area;
            let inherit_cost = 2.0 * (combined_area - area);
            let cost1 = self.child_insert_cost(n.c1, leaf_bb, inherit_cost);
            let cost2 = self.child_insert_cost(n.c2, leaf_bb, inherit_cost);
            if cost < cost1 && cost < cost2 {
                break;
            }
            idx = if cost1 < cost2 { n.c1 } else { n.c2 };
        }
        let sibling = idx;
        let old_parent = self.meta[sibling as usize].parent;
        let new_parent = self.alloc_node();
        self.meta[new_parent as usize].parent = old_parent;
        let sib_bb = self.nodes[sibling as usize].bounds();
        self.nodes[new_parent as usize].set_bounds(leaf_bb.join(sib_bb));
        self.meta[new_parent as usize].height = self.meta[sibling as usize].height + 1;
        self.nodes[new_parent as usize].c1 = sibling;
        self.nodes[new_parent as usize].c2 = leaf;
        self.meta[sibling as usize].parent = new_parent;
        self.meta[leaf as usize].parent = new_parent;
        if old_parent != NULL_NODE {
            if self.nodes[old_parent as usize].c1 == sibling {
                self.nodes[old_parent as usize].c1 = new_parent;
            } else {
                self.nodes[old_parent as usize].c2 = new_parent;
            }
        } else {
            self.root = new_parent;
        }
        self.refit_ancestors(new_parent);
    }

    fn child_insert_cost(&self, child: u32, leaf_bb: Aabb, inherit_cost: f32) -> f32 {
        let cb = self.nodes[child as usize].bounds();
        let joined = leaf_bb.join(cb).area();
        if self.meta[child as usize].height == 0 {
            joined + inherit_cost
        } else {
            (joined - cb.area()) + inherit_cost
        }
    }

    fn remove_leaf(&mut self, leaf: u32) {
        if leaf == self.root {
            self.root = NULL_NODE;
            return;
        }
        let parent = self.meta[leaf as usize].parent;
        let grand = self.meta[parent as usize].parent;
        let sibling = if self.nodes[parent as usize].c1 == leaf {
            self.nodes[parent as usize].c2
        } else {
            self.nodes[parent as usize].c1
        };
        if grand != NULL_NODE {
            if self.nodes[grand as usize].c1 == parent {
                self.nodes[grand as usize].c1 = sibling;
            } else {
                self.nodes[grand as usize].c2 = sibling;
            }
            self.meta[sibling as usize].parent = grand;
            self.free_node(parent);
            self.refit_ancestors(grand);
        } else {
            self.root = sibling;
            self.meta[sibling as usize].parent = NULL_NODE;
            self.free_node(parent);
        }
    }

    pub(crate) fn refit_ancestors(&mut self, mut idx: u32) {
        while idx != NULL_NODE {
            idx = self.balance(idx);
            let (c1, c2) = (self.nodes[idx as usize].c1, self.nodes[idx as usize].c2);
            let (h1, h2) = (self.meta[c1 as usize].height, self.meta[c2 as usize].height);
            self.meta[idx as usize].height = 1 + if h1 > h2 { h1 } else { h2 };
            let joined = self.nodes[c1 as usize].bounds().join(self.nodes[c2 as usize].bounds());
            self.nodes[idx as usize].set_bounds(joined);
            idx = self.meta[idx as usize].parent;
        }
    }

    fn balance(&mut self, ia: u32) -> u32 {
        if self.meta[ia as usize].height < 2 { return ia; }
        let (ib, ic) = (self.nodes[ia as usize].c1, self.nodes[ia as usize].c2);
        let diff = self.meta[ic as usize].height - self.meta[ib as usize].height;
        if diff > 1 { return self.rotate(ia, ic); }
        if diff < -1 { return self.rotate(ia, ib); }
        ia
    }

    fn rotate(&mut self, ia: u32, high: u32) -> u32 {
        let (hf, hg) = (self.nodes[high as usize].c1, self.nodes[high as usize].c2);
        let parent = self.meta[ia as usize].parent;
        let ib = if self.nodes[ia as usize].c1 == high {
            self.nodes[ia as usize].c2
        } else {
            self.nodes[ia as usize].c1
        };
        self.nodes[high as usize].c1 = ia;
        self.meta[high as usize].parent = parent;
        self.meta[ia as usize].parent = high;
        if parent != NULL_NODE {
            if self.nodes[parent as usize].c1 == ia {
                self.nodes[parent as usize].c1 = high;
            } else {
                self.nodes[parent as usize].c2 = high;
            }
        } else {
            self.root = high;
        }
        let (keep, move_child) = if self.meta[hf as usize].height > self.meta[hg as usize].height {
            (hf, hg)
        } else {
            (hg, hf)
        };
        self.nodes[high as usize].c2 = keep;
        self.meta[keep as usize].parent = high;
        self.nodes[ia as usize].c1 = ib;
        self.nodes[ia as usize].c2 = move_child;
        self.meta[move_child as usize].parent = ia;
        let b_ia = self.nodes[ib as usize].bounds().join(self.nodes[move_child as usize].bounds());
        self.nodes[ia as usize].set_bounds(b_ia);
        let h_ib = self.meta[ib as usize].height;
        let h_mc = self.meta[move_child as usize].height;
        self.meta[ia as usize].height = 1 + if h_ib > h_mc { h_ib } else { h_mc };
        let b_hi = b_ia.join(self.nodes[keep as usize].bounds());
        self.nodes[high as usize].set_bounds(b_hi);
        let h_ia = self.meta[ia as usize].height;
        let h_kp = self.meta[keep as usize].height;
        self.meta[high as usize].height = 1 + if h_ia > h_kp { h_ia } else { h_kp };
        high
    }
}

#[inline]
fn expand_fat(tight: Aabb, displacement: Vec3) -> Aabb {
    let mut bb = tight.grow(FAT_MARGIN);
    let dx = displacement.x * FAT_DISPLACEMENT_MULT;
    let dy = displacement.y * FAT_DISPLACEMENT_MULT;
    let dz = displacement.z * FAT_DISPLACEMENT_MULT;
    if dx < 0.0 { bb.min.x += dx; } else { bb.max.x += dx; }
    if dy < 0.0 { bb.min.y += dy; } else { bb.max.y += dy; }
    if dz < 0.0 { bb.min.z += dz; } else { bb.max.z += dz; }
    bb.min.x = fmax(bb.min.x, -1e9);
    bb.min.y = fmax(bb.min.y, -1e9);
    bb.min.z = fmax(bb.min.z, -1e9);
    bb
}
