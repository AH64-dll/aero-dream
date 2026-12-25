//! 2D dynamic AABB tree with fat boxes and AVL balancing.

use crate::types::Aabb2;
use aero_math::Vec2;

pub const NULL_NODE: u32 = u32::MAX;
const FAT_MARGIN: f32 = 0.08;

#[derive(Clone, Debug)]
struct Node2 {
    bounds: Aabb2,
    user: u32,
    parent: u32,
    c1: u32,
    c2: u32,
    height: i32,
}

#[derive(Clone, Debug, Default)]
pub struct DynamicTree2D {
    nodes: Vec<Node2>,
    root: u32,
    free: u32,
}

impl DynamicTree2D {
    pub fn new() -> Self {
        Self { nodes: Vec::new(), root: NULL_NODE, free: NULL_NODE }
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.root = NULL_NODE;
        self.free = NULL_NODE;
    }

    fn alloc(&mut self) -> u32 {
        if self.free == NULL_NODE {
            let id = self.nodes.len() as u32;
            self.nodes.push(Node2 {
                bounds: Aabb2::EMPTY, user: NULL_NODE, parent: NULL_NODE,
                c1: NULL_NODE, c2: NULL_NODE, height: -1,
            });
            return id;
        }
        let id = self.free;
        self.free = self.nodes[id as usize].parent;
        self.nodes[id as usize].parent = NULL_NODE;
        self.nodes[id as usize].c1 = NULL_NODE;
        self.nodes[id as usize].c2 = NULL_NODE;
        self.nodes[id as usize].height = 0;
        id
    }

    fn release(&mut self, id: u32) {
        self.nodes[id as usize].parent = self.free;
        self.nodes[id as usize].height = -1;
        self.nodes[id as usize].user = NULL_NODE;
        self.free = id;
    }

    pub fn insert(&mut self, tight: Aabb2, user: u32) -> u32 {
        let id = self.alloc();
        self.nodes[id as usize].bounds = tight.grow(FAT_MARGIN);
        self.nodes[id as usize].user = user;
        self.nodes[id as usize].height = 0;
        self.insert_leaf(id);
        id
    }

    pub fn remove(&mut self, proxy: u32) {
        if (proxy as usize) >= self.nodes.len() || self.nodes[proxy as usize].height != 0 { return; }
        self.remove_leaf(proxy);
        self.release(proxy);
    }

    pub fn update(&mut self, proxy: u32, tight: Aabb2, disp: Vec2) -> bool {
        if (proxy as usize) >= self.nodes.len() || self.nodes[proxy as usize].height != 0 {
            return false;
        }
        let cur = self.nodes[proxy as usize].bounds;
        if cur.min.x <= tight.min.x && cur.min.y <= tight.min.y
            && cur.max.x >= tight.max.x && cur.max.y >= tight.max.y
        {
            return false;
        }
        let mut fat = tight.grow(FAT_MARGIN);
        if disp.x < 0.0 { fat.min.x += disp.x * 2.0; } else { fat.max.x += disp.x * 2.0; }
        if disp.y < 0.0 { fat.min.y += disp.y * 2.0; } else { fat.max.y += disp.y * 2.0; }
        self.remove_leaf(proxy);
        self.nodes[proxy as usize].bounds = fat;
        self.insert_leaf(proxy);
        true
    }

    pub fn fat_bounds(&self, proxy: u32) -> Aabb2 { self.nodes[proxy as usize].bounds }

    pub fn query_aabb(&self, q: &Aabb2, visit: &mut dyn FnMut(u32)) {
        if self.root == NULL_NODE { return; }
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = self.root;
        while sp > 0 {
            sp -= 1;
            let n = &self.nodes[stack[sp] as usize];
            if !n.bounds.overlaps(q) { continue; }
            if n.height == 0 {
                visit(n.user);
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.c1;
                stack[sp + 1] = n.c2;
                sp += 2;
            }
        }
    }

    pub fn query_ray(
        &self, origin: Vec2, dir: Vec2, mut max_t: f32, visit: &mut dyn FnMut(u32) -> f32,
    ) {
        if self.root == NULL_NODE { return; }
        let inv = Vec2::new(
            if dir.x.abs() < 1e-10 { 0.0 } else { 1.0 / dir.x },
            if dir.y.abs() < 1e-10 { 0.0 } else { 1.0 / dir.y },
        );
        let Some(root_t) = self.nodes[self.root as usize].bounds.ray_hit_inv(origin, inv, max_t)
        else { return };
        let mut stack = [(0u32, 0.0f32); 128];
        let mut sp = 1usize;
        stack[0] = (self.root, root_t);
        while sp > 0 {
            sp -= 1;
            let (nid, enter_t) = stack[sp];
            if enter_t > max_t { continue; }
            let n = &self.nodes[nid as usize];
            if n.height == 0 {
                let next = visit(n.user);
                if next < max_t { max_t = next; }
            } else if sp + 2 <= stack.len() {
                let (c1, c2) = (n.c1, n.c2);
                let t1 = self.nodes[c1 as usize].bounds.ray_hit_inv(origin, inv, max_t);
                let t2 = self.nodes[c2 as usize].bounds.ray_hit_inv(origin, inv, max_t);
                // Push farther child first so nearer child pops first and shrinks `max_t`.
                match (t1, t2) {
                    (Some(a), Some(b)) => {
                        if a <= b {
                            stack[sp] = (c2, b);
                            stack[sp + 1] = (c1, a);
                        } else {
                            stack[sp] = (c1, a);
                            stack[sp + 1] = (c2, b);
                        }
                        sp += 2;
                    }
                    (Some(a), None) => { stack[sp] = (c1, a); sp += 1; }
                    (None, Some(b)) => { stack[sp] = (c2, b); sp += 1; }
                    (None, None) => {}
                }
            }
        }
    }

    fn insert_leaf(&mut self, leaf: u32) {
        if self.root == NULL_NODE {
            self.root = leaf;
            self.nodes[leaf as usize].parent = NULL_NODE;
            return;
        }
        let lb = self.nodes[leaf as usize].bounds;
        let mut idx = self.root;
        while self.nodes[idx as usize].height > 0 {
            let n = &self.nodes[idx as usize];
            let (c1, c2) = (n.c1, n.c2);
            let combined = n.bounds.join(lb).perimeter();
            let cost = 2.0 * combined;
            let inh = 2.0 * (combined - n.bounds.perimeter());
            let cn1 = &self.nodes[c1 as usize];
            let cn2 = &self.nodes[c2 as usize];
            let cost1 = lb.join(cn1.bounds).perimeter()
                - if cn1.height == 0 { 0.0 } else { cn1.bounds.perimeter() } + inh;
            let cost2 = lb.join(cn2.bounds).perimeter()
                - if cn2.height == 0 { 0.0 } else { cn2.bounds.perimeter() } + inh;
            if cost < cost1 && cost < cost2 { break; }
            idx = if cost1 < cost2 { c1 } else { c2 };
        }
        let sib = idx;
        let old_p = self.nodes[sib as usize].parent;
        let np = self.alloc();
        self.nodes[np as usize].parent = old_p;
        self.nodes[np as usize].bounds = lb.join(self.nodes[sib as usize].bounds);
        self.nodes[np as usize].height = self.nodes[sib as usize].height + 1;
        self.nodes[np as usize].c1 = sib;
        self.nodes[np as usize].c2 = leaf;
        self.nodes[sib as usize].parent = np;
        self.nodes[leaf as usize].parent = np;
        if old_p != NULL_NODE {
            if self.nodes[old_p as usize].c1 == sib {
                self.nodes[old_p as usize].c1 = np;
            } else {
                self.nodes[old_p as usize].c2 = np;
            }
        } else {
            self.root = np;
        }
        self.refit(np);
    }

    fn remove_leaf(&mut self, leaf: u32) {
        if leaf == self.root { self.root = NULL_NODE; return; }
        let p = self.nodes[leaf as usize].parent;
        let g = self.nodes[p as usize].parent;
        let sib = if self.nodes[p as usize].c1 == leaf {
            self.nodes[p as usize].c2
        } else {
            self.nodes[p as usize].c1
        };
        if g != NULL_NODE {
            if self.nodes[g as usize].c1 == p {
                self.nodes[g as usize].c1 = sib;
            } else {
                self.nodes[g as usize].c2 = sib;
            }
            self.nodes[sib as usize].parent = g;
            self.release(p);
            self.refit(g);
        } else {
            self.root = sib;
            self.nodes[sib as usize].parent = NULL_NODE;
            self.release(p);
        }
    }

    fn refit(&mut self, mut idx: u32) {
        while idx != NULL_NODE {
            let c1 = self.nodes[idx as usize].c1;
            let c2 = self.nodes[idx as usize].c2;
            let h1 = self.nodes[c1 as usize].height;
            let h2 = self.nodes[c2 as usize].height;
            let diff = h2 - h1;
            if diff > 1 { idx = self.rotate(idx, c2, true); }
            else if diff < -1 { idx = self.rotate(idx, c1, false); }
            let c1 = self.nodes[idx as usize].c1;
            let c2 = self.nodes[idx as usize].c2;
            let h1 = self.nodes[c1 as usize].height;
            let h2 = self.nodes[c2 as usize].height;
            self.nodes[idx as usize].height = 1 + if h1 > h2 { h1 } else { h2 };
            self.nodes[idx as usize].bounds =
                self.nodes[c1 as usize].bounds.join(self.nodes[c2 as usize].bounds);
            idx = self.nodes[idx as usize].parent;
        }
    }

    fn rotate(&mut self, ia: u32, high: u32, right_heavy: bool) -> u32 {
        let hf = self.nodes[high as usize].c1;
        let hg = self.nodes[high as usize].c2;
        let parent = self.nodes[ia as usize].parent;
        self.nodes[high as usize].c1 = ia;
        self.nodes[high as usize].parent = parent;
        self.nodes[ia as usize].parent = high;
        if parent != NULL_NODE {
            if self.nodes[parent as usize].c1 == ia { self.nodes[parent as usize].c1 = high; }
            else { self.nodes[parent as usize].c2 = high; }
        } else {
            self.root = high;
        }
        let (keep, down) = if self.nodes[hf as usize].height > self.nodes[hg as usize].height {
            (hf, hg)
        } else {
            (hg, hf)
        };
        self.nodes[high as usize].c2 = keep;
        self.nodes[keep as usize].parent = high;
        if right_heavy { self.nodes[ia as usize].c2 = down; } else { self.nodes[ia as usize].c1 = down; }
        self.nodes[down as usize].parent = ia;
        let (ac1, ac2) = (self.nodes[ia as usize].c1, self.nodes[ia as usize].c2);
        let (ah1, ah2) = (self.nodes[ac1 as usize].height, self.nodes[ac2 as usize].height);
        self.nodes[ia as usize].height = 1 + if ah1 > ah2 { ah1 } else { ah2 };
        self.nodes[ia as usize].bounds =
            self.nodes[ac1 as usize].bounds.join(self.nodes[ac2 as usize].bounds);
        high
    }
}
