//! Small deterministic GOAP-style goal planner over 64-bit boolean world-state bitmasks.
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

/// Up to 64 boolean world facts packed into a single `u64`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorldState(pub u64);

impl WorldState {
    pub fn satisfies(self, req_mask: u64, req_val: u64) -> bool {
        (self.0 & req_mask) == (req_val & req_mask)
    }

    pub fn apply(self, eff_mask: u64, eff_val: u64) -> Self {
        Self((self.0 & !eff_mask) | (eff_val & eff_mask))
    }

    pub fn mismatched_bits(self, goal_mask: u64, goal_val: u64) -> u32 {
        ((self.0 ^ goal_val) & goal_mask).count_ones()
    }
}

/// Plain-data planning action with bitmask preconditions and effects.
#[derive(Clone, Debug)]
pub struct PlanAction {
    pub name: String,
    pub cost: f32,
    pub req_mask: u64,
    pub req_val: u64,
    pub eff_mask: u64,
    pub eff_val: u64,
}

#[derive(Clone, Copy, Debug)]
struct Item {
    f: f32,
    g: f32,
    state: WorldState,
}
impl PartialEq for Item { fn eq(&self, o: &Self) -> bool { self.f == o.f && self.state == o.state } }
impl Eq for Item {}
impl PartialOrd for Item { fn partial_cmp(&self, o: &Self) -> Option<Ordering> { Some(self.cmp(o)) } }
impl Ord for Item {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal).then_with(|| o.state.cmp(&self.state))
    }
}

/// Finds a minimal-cost sequence of action indices transforming `start` to satisfy `(goal_mask, goal_val)`.
pub fn plan_goal(
    start: WorldState,
    goal_mask: u64,
    goal_val: u64,
    actions: &[PlanAction],
    max_expansions: usize,
) -> Option<Vec<usize>> {
    if start.satisfies(goal_mask, goal_val) { return Some(Vec::new()); }
    let mut best_g: BTreeMap<WorldState, f32> = BTreeMap::new();
    let mut came_from: BTreeMap<WorldState, (WorldState, usize)> = BTreeMap::new();
    let mut open = BinaryHeap::new();
    best_g.insert(start, 0.0);
    open.push(Item { f: start.mismatched_bits(goal_mask, goal_val) as f32, g: 0.0, state: start });

    let mut expansions = 0usize;
    let limit = max_expansions.clamp(1, 20_000);
    while let Some(cur) = open.pop() {
        if let Some(&known) = best_g.get(&cur.state) {
            if cur.g > known + 1e-6 { continue; }
        }
        if cur.state.satisfies(goal_mask, goal_val) {
            let mut plan = Vec::new();
            let mut s = cur.state;
            while let Some(&(prev, act_i)) = came_from.get(&s) {
                plan.push(act_i);
                s = prev;
            }
            plan.reverse();
            return Some(plan);
        }
        expansions += 1;
        if expansions > limit { return None; }
        for (ai, act) in actions.iter().enumerate() {
            if !cur.state.satisfies(act.req_mask, act.req_val) { continue; }
            let next = cur.state.apply(act.eff_mask, act.eff_val);
            let ng = cur.g + act.cost.max(0.01);
            let better = best_g.get(&next).map_or(true, |&prev_g| ng < prev_g - 1e-6);
            if better {
                best_g.insert(next, ng);
                came_from.insert(next, (cur.state, ai));
                let h = next.mismatched_bits(goal_mask, goal_val) as f32 * 0.5;
                open.push(Item { f: ng + h, g: ng, state: next });
            }
        }
    }
    None
}
