//! Data-driven behaviour trees with memory nodes, blackboard, validation, and deterministic tick.
use crate::navmesh::NavError;

/// Execution result returned by a behaviour tree node tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtStatus {
    Success,
    Failure,
    Running,
}

/// Scalar value stored inside a `Blackboard`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BtValue {
    Bool(bool),
    Int(i32),
    Float(f32),
}

/// Comparison operator for `BtNode::Condition`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtOp {
    Eq, Ne, Gt, Ge, Lt, Le,
}

/// Deterministic blackboard keyed by slot name (ordered vector, no HashMap).
#[derive(Clone, Debug, Default)]
pub struct Blackboard {
    entries: Vec<(String, BtValue)>,
}

impl Blackboard {
    pub fn set(&mut self, key: &str, value: BtValue) {
        if let Some((_, v)) = self.entries.iter_mut().find(|(k, _)| k == key) {
            *v = value;
        } else {
            self.entries.push((key.to_string(), value));
        }
    }

    pub fn get(&self, key: &str) -> Option<BtValue> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
    }

    pub fn entries(&self) -> &[(String, BtValue)] {
        &self.entries
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Plain-data node inside a `BtTree`.
#[derive(Clone, Debug)]
pub enum BtNode {
    Sequence(Vec<usize>),
    Selector(Vec<usize>),
    /// Sequence that resumes from the last `Running` child index.
    MemSequence(Vec<usize>),
    /// Selector that resumes from the last `Running` child index.
    MemSelector(Vec<usize>),
    Parallel { children: Vec<usize>, required: usize },
    Inverter(usize),
    Repeater { child: usize, count: u32 },
    UntilSuccess(usize),
    UntilFail(usize),
    Cooldown { child: usize, duration: f32 },
    Condition { key: String, op: BtOp, value: BtValue },
    Action(u32),
}

/// Validated behaviour tree asset.
#[derive(Clone, Debug)]
pub struct BtTree {
    pub root: usize,
    pub nodes: Vec<BtNode>,
}

impl BtTree {
    pub fn new(root: usize, nodes: Vec<BtNode>) -> Result<Self, NavError> {
        if nodes.is_empty() || root >= nodes.len() {
            return Err(NavError::new("behaviour tree root out of range"));
        }
        let mut visiting = vec![false; nodes.len()];
        let mut visited = vec![false; nodes.len()];
        validate_node(root, &nodes, &mut visiting, &mut visited)?;
        Ok(Self { root, nodes })
    }
}

fn validate_node(
    idx: usize, nodes: &[BtNode], visiting: &mut [bool], visited: &mut [bool],
) -> Result<(), NavError> {
    if idx >= nodes.len() {
        return Err(NavError::new(format!("behaviour tree child {idx} out of range")));
    }
    if visiting[idx] {
        return Err(NavError::new(format!("behaviour tree cycle at node {idx}")));
    }
    if visited[idx] { return Ok(()); }
    visiting[idx] = true;
    match &nodes[idx] {
        BtNode::Sequence(cs) | BtNode::Selector(cs) | BtNode::MemSequence(cs) | BtNode::MemSelector(cs) => {
            for &c in cs { validate_node(c, nodes, visiting, visited)?; }
        }
        BtNode::Parallel { children, required } => {
            if *required > children.len() {
                return Err(NavError::new(format!("parallel node {idx} required > children")));
            }
            for &c in children { validate_node(c, nodes, visiting, visited)?; }
        }
        BtNode::Inverter(c) | BtNode::UntilSuccess(c) | BtNode::UntilFail(c)
        | BtNode::Repeater { child: c, .. } => {
            validate_node(*c, nodes, visiting, visited)?;
        }
        BtNode::Cooldown { child, duration } => {
            if !duration.is_finite() || *duration < 0.0 {
                return Err(NavError::new(format!("cooldown node {idx} invalid duration")));
            }
            validate_node(*child, nodes, visiting, visited)?;
        }
        BtNode::Condition { .. } | BtNode::Action(_) => {}
    }
    visiting[idx] = false;
    visited[idx] = true;
    Ok(())
}

/// Per-agent execution memory for a `BtTree` (zero allocation per tick).
#[derive(Clone, Debug)]
pub struct BtInstance {
    memory: Vec<usize>,
    repeats: Vec<u32>,
    cooldowns: Vec<f32>,
}

impl BtInstance {
    pub fn new(tree: &BtTree) -> Self {
        let n = tree.nodes.len();
        Self { memory: vec![0; n], repeats: vec![0; n], cooldowns: vec![0.0; n] }
    }

    pub fn reset(&mut self) {
        self.memory.fill(0);
        self.repeats.fill(0);
        self.cooldowns.fill(0.0);
    }

    pub fn export_state(&self) -> (&[usize], &[u32], &[f32]) {
        (&self.memory, &self.repeats, &self.cooldowns)
    }

    pub fn import_state(&mut self, memory: &[usize], repeats: &[u32], cooldowns: &[f32]) {
        if memory.len() == self.memory.len()
            && repeats.len() == self.repeats.len()
            && cooldowns.len() == self.cooldowns.len()
        {
            self.memory.copy_from_slice(memory);
            self.repeats.copy_from_slice(repeats);
            self.cooldowns.copy_from_slice(cooldowns);
        }
    }

    /// Ticks the tree over `dt`, calling `action_fn(action_id, &mut blackboard)` on leaf actions.
    pub fn tick(
        &mut self,
        tree: &BtTree,
        bb: &mut Blackboard,
        dt: f32,
        action_fn: &mut impl FnMut(u32, &mut Blackboard) -> BtStatus,
    ) -> BtStatus {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        for c in &mut self.cooldowns {
            *c = (*c - dt).max(0.0);
        }
        self.exec(tree.root, tree, bb, dt, action_fn)
    }

    fn exec(
        &mut self,
        idx: usize,
        tree: &BtTree,
        bb: &mut Blackboard,
        dt: f32,
        action_fn: &mut impl FnMut(u32, &mut Blackboard) -> BtStatus,
    ) -> BtStatus {
        match &tree.nodes[idx] {
            BtNode::Sequence(cs) => {
                for &c in cs {
                    let s = self.exec(c, tree, bb, dt, action_fn);
                    if s != BtStatus::Success { return s; }
                }
                BtStatus::Success
            }
            BtNode::Selector(cs) => {
                for &c in cs {
                    let s = self.exec(c, tree, bb, dt, action_fn);
                    if s != BtStatus::Failure { return s; }
                }
                BtStatus::Failure
            }
            BtNode::MemSequence(cs) => {
                let start = self.memory[idx];
                for i in start..cs.len() {
                    match self.exec(cs[i], tree, bb, dt, action_fn) {
                        BtStatus::Running => { self.memory[idx] = i; return BtStatus::Running; }
                        BtStatus::Failure => { self.memory[idx] = 0; return BtStatus::Failure; }
                        BtStatus::Success => {}
                    }
                }
                self.memory[idx] = 0;
                BtStatus::Success
            }
            BtNode::MemSelector(cs) => {
                let start = self.memory[idx];
                for i in start..cs.len() {
                    match self.exec(cs[i], tree, bb, dt, action_fn) {
                        BtStatus::Running => { self.memory[idx] = i; return BtStatus::Running; }
                        BtStatus::Success => { self.memory[idx] = 0; return BtStatus::Success; }
                        BtStatus::Failure => {}
                    }
                }
                self.memory[idx] = 0;
                BtStatus::Failure
            }
            BtNode::Parallel { children, required } => {
                let (mut ok, mut fail) = (0usize, 0usize);
                for &c in children {
                    match self.exec(c, tree, bb, dt, action_fn) {
                        BtStatus::Success => ok += 1,
                        BtStatus::Failure => fail += 1,
                        BtStatus::Running => {}
                    }
                }
                if ok >= *required { BtStatus::Success }
                else if children.len() - fail < *required { BtStatus::Failure }
                else { BtStatus::Running }
            }
            BtNode::Inverter(c) => match self.exec(*c, tree, bb, dt, action_fn) {
                BtStatus::Success => BtStatus::Failure,
                BtStatus::Failure => BtStatus::Success,
                BtStatus::Running => BtStatus::Running,
            },
            BtNode::Repeater { child, count } => {
                if *count == 0 { return BtStatus::Success; }
                let s = self.exec(*child, tree, bb, dt, action_fn);
                if s == BtStatus::Running { return BtStatus::Running; }
                self.repeats[idx] += 1;
                if self.repeats[idx] >= *count {
                    self.repeats[idx] = 0;
                    s
                } else {
                    BtStatus::Running
                }
            }
            BtNode::UntilSuccess(c) => {
                if self.exec(*c, tree, bb, dt, action_fn) == BtStatus::Success {
                    BtStatus::Success
                } else {
                    BtStatus::Running
                }
            }
            BtNode::UntilFail(c) => {
                if self.exec(*c, tree, bb, dt, action_fn) == BtStatus::Failure {
                    BtStatus::Success
                } else {
                    BtStatus::Running
                }
            }
            BtNode::Cooldown { child, duration } => {
                if self.cooldowns[idx] > 0.0 { return BtStatus::Failure; }
                let s = self.exec(*child, tree, bb, dt, action_fn);
                if s != BtStatus::Running { self.cooldowns[idx] = *duration; }
                s
            }
            BtNode::Condition { key, op, value } => {
                let Some(cur) = bb.get(key) else { return BtStatus::Failure };
                if eval_bt_op(cur, *op, *value) { BtStatus::Success } else { BtStatus::Failure }
            }
            BtNode::Action(id) => action_fn(*id, bb),
        }
    }
}

fn eval_bt_op(cur: BtValue, op: BtOp, target: BtValue) -> bool {
    match (cur, target) {
        (BtValue::Bool(a), BtValue::Bool(b)) => match op {
            BtOp::Eq => a == b, BtOp::Ne => a != b, _ => false,
        },
        (BtValue::Int(a), BtValue::Int(b)) => match op {
            BtOp::Eq => a == b, BtOp::Ne => a != b,
            BtOp::Gt => a > b, BtOp::Ge => a >= b,
            BtOp::Lt => a < b, BtOp::Le => a <= b,
        },
        (BtValue::Float(a), BtValue::Float(b)) => match op {
            BtOp::Eq => (a - b).abs() < 1e-5, BtOp::Ne => (a - b).abs() >= 1e-5,
            BtOp::Gt => a > b, BtOp::Ge => a >= b,
            BtOp::Lt => a < b, BtOp::Le => a <= b,
        },
        _ => false,
    }
}
