//! Data-driven animation state graphs with parameters, layers, sub-graphs, any-state, interruptions.
use crate::blend::{blend_additive, blend_masked, crossfade, BoneMask};
use crate::compress::CompressedClip;
use crate::inertial::InertialBlender;
use crate::skeleton::{AnimError, Pose, Skeleton};

mod compile;
use compile::{all_conditions, compile_inner, consume_triggers};

pub const ANY_STATE: usize = usize::MAX;
pub const MAX_GRAPH_DEPTH: usize = 8;

/// Parameter type enforced during graph compilation and condition checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    Bool,
    Int,
    Float,
    Trigger,
}

/// Runtime value stored for a graph parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamValue {
    Bool(bool),
    Int(i32),
    Float(f32),
    Trigger(bool),
}

impl ParamValue {
    pub fn kind(self) -> ParamKind {
        match self {
            Self::Bool(_) => ParamKind::Bool,
            Self::Int(_) => ParamKind::Int,
            Self::Float(_) => ParamKind::Float,
            Self::Trigger(_) => ParamKind::Trigger,
        }
    }
}

/// Comparison operator used in state transition conditions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
}

/// Predicate gating a transition; all conditions on a transition must hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Condition {
    Param { index: usize, op: CompareOp, value: ParamValue },
    ExitTime(f32),
}

/// Rule controlling whether an active transition can be preempted by another transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterruptionRule {
    None,
    CurrentState,
    NextState,
    Both,
}

/// Source pose driven by a state node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateKind {
    Clip(usize),
    SubGraph(usize),
}

/// Plain-data description of one state inside a layer.
#[derive(Clone, Debug)]
pub struct StateDesc {
    pub name: String,
    pub kind: StateKind,
    pub speed: f32,
    pub looping: bool,
}

/// Plain-data description of a transition between states (or from `ANY_STATE`).
#[derive(Clone, Debug)]
pub struct TransitionDesc {
    pub from: usize,
    pub to: usize,
    pub duration: f32,
    pub inertial: bool,
    pub priority: i32,
    pub interruption: InterruptionRule,
    pub can_transition_to_self: bool,
    pub conditions: Vec<Condition>,
}

/// Plain-data description of a blended layer (base, masked override, or additive).
#[derive(Clone, Debug)]
pub struct LayerDesc {
    pub name: String,
    pub default_state: usize,
    pub weight: f32,
    pub additive: bool,
    pub mask_root: Option<u32>,
    pub states: Vec<StateDesc>,
    pub transitions: Vec<TransitionDesc>,
}

/// Plain-data parameter definition.
#[derive(Clone, Debug)]
pub struct ParamDesc {
    pub name: String,
    pub default: ParamValue,
}

/// Complete serializable state-graph asset.
#[derive(Clone, Debug)]
pub struct GraphDesc {
    pub params: Vec<ParamDesc>,
    pub layers: Vec<LayerDesc>,
    pub sub_graphs: Vec<GraphDesc>,
}

/// Validated state graph ready for runtime evaluation.
#[derive(Clone, Debug)]
pub struct CompiledGraph {
    pub desc: GraphDesc,
    pub layer_masks: Vec<Option<BoneMask>>,
    pub sub_graphs: Vec<CompiledGraph>,
}

impl CompiledGraph {
    /// Validates every parameter, state, transition, mask root, clip ref, and sub-graph cycle.
    pub fn compile(desc: &GraphDesc, clip_count: usize, skeleton: &Skeleton) -> Result<Self, AnimError> {
        compile_inner(desc, clip_count, skeleton, 0)
    }

    pub fn find_param(&self, name: &str) -> Option<usize> {
        self.desc.params.iter().position(|p| p.name == name)
    }
}

#[derive(Clone, Debug)]
struct LayerRuntime {
    state: usize,
    time: f32,
    next_state: Option<usize>,
    next_time: f32,
    trans_elapsed: f32,
    trans_dur: f32,
    interruption: InterruptionRule,
    inertial: InertialBlender,
    prev_pose: Pose,
    curr_pose: Pose,
    layer_pose: Pose,
    blend_pose: Pose,
}

/// Live runtime instance of a `CompiledGraph` with pre-allocated scratch poses (zero alloc per tick).
#[derive(Clone, Debug)]
pub struct GraphInstance {
    pub params: Vec<ParamValue>,
    layers: Vec<LayerRuntime>,
    sub_instances: Vec<GraphInstance>,
}

impl GraphInstance {
    pub fn new(graph: &CompiledGraph, skeleton: &Skeleton) -> Self {
        let params: Vec<ParamValue> = graph.desc.params.iter().map(|p| p.default).collect();
        let (j, m) = (skeleton.joint_count(), skeleton.morph_count());
        let layers = graph
            .desc
            .layers
            .iter()
            .map(|l| LayerRuntime {
                state: l.default_state,
                time: 0.0,
                next_state: None,
                next_time: 0.0,
                trans_elapsed: 0.0,
                trans_dur: 0.0,
                interruption: InterruptionRule::None,
                inertial: InertialBlender::new(j, m, 0.08),
                prev_pose: skeleton.rest_soa.clone(),
                curr_pose: skeleton.rest_soa.clone(),
                layer_pose: skeleton.rest_soa.clone(),
                blend_pose: skeleton.rest_soa.clone(),
            })
            .collect();
        let sub_instances = graph.sub_graphs.iter().map(|sg| Self::new(sg, skeleton)).collect();
        Self { params, layers, sub_instances }
    }

    pub fn set_param(&mut self, index: usize, value: ParamValue) {
        if let Some(slot) = self.params.get_mut(index) {
            if slot.kind() == value.kind() {
                *slot = value;
            }
        }
    }

    pub fn fire_trigger(&mut self, index: usize) {
        if let Some(ParamValue::Trigger(flag)) = self.params.get_mut(index) {
            *flag = true;
        }
    }

    pub fn current_state(&self, layer: usize) -> Option<usize> {
        self.layers.get(layer).map(|l| l.state)
    }

    /// Advances all layers by `dt` and writes the final blended pose into `out_pose`.
    pub fn update(
        &mut self,
        graph: &CompiledGraph,
        clips: &[CompressedClip],
        rest: &Pose,
        dt: f32,
        out_pose: &mut Pose,
    ) {
        let dt = if dt.is_finite() && dt >= 0.0 { dt } else { 0.0 };
        out_pose.reset_from(rest);
        for li in 0..self.layers.len() {
            let ldesc = &graph.desc.layers[li];
            let lr = &mut self.layers[li];
            let cur_dur = state_duration(&ldesc.states[lr.state], clips);
            let norm_t = if cur_dur > 1e-5 { (lr.time / cur_dur).clamp(0.0, 1.0) } else { 1.0 };

            // Check transitions respecting interruption rules and descending priority.
            let mut best_ti: Option<usize> = None;
            let mut best_prio = i32::MIN;
            for (ti, tr) in ldesc.transitions.iter().enumerate() {
                let allowed_from = if lr.next_state.is_none() {
                    tr.from == ANY_STATE || tr.from == lr.state
                } else {
                    match lr.interruption {
                        InterruptionRule::None => false,
                        InterruptionRule::CurrentState => tr.from == ANY_STATE || tr.from == lr.state,
                        InterruptionRule::NextState => Some(tr.from) == lr.next_state,
                        InterruptionRule::Both => {
                            tr.from == ANY_STATE || tr.from == lr.state || Some(tr.from) == lr.next_state
                        }
                    }
                };
                if !allowed_from { continue; }
                let same_target = match lr.next_state {
                    Some(ns) => tr.to == ns,
                    None => tr.to == lr.state,
                };
                if !tr.can_transition_to_self && same_target {
                    continue;
                }
                if tr.priority >= best_prio && all_conditions(&tr.conditions, &self.params, norm_t) {
                    best_prio = tr.priority;
                    best_ti = Some(ti);
                }
            }
            if let Some(ti) = best_ti {
                let tr = &ldesc.transitions[ti];
                consume_triggers(&tr.conditions, &mut self.params);
                // Snapshot the displayed pose so interrupted fades and inertial blends do not pop.
                lr.prev_pose.reset_from(&lr.layer_pose);
                if tr.inertial || tr.duration <= 1e-5 {
                    lr.state = tr.to;
                    lr.time = 0.0;
                    lr.next_state = None;
                    eval_state(&ldesc.states[lr.state], 0.0, clips, rest, &mut self.sub_instances,
                        &graph.sub_graphs, &mut lr.curr_pose, 0.0);
                    if tr.inertial {
                        lr.inertial.half_life = (tr.duration * 0.5).max(0.01);
                        lr.inertial.transition(&lr.prev_pose, &lr.curr_pose);
                    } else {
                        lr.inertial.clear();
                    }
                } else {
                    let interrupted = lr.next_state.is_some();
                    if let Some(ns) = lr.next_state {
                        if tr.from == ns {
                            lr.state = ns;
                            lr.time = lr.next_time;
                        }
                    }
                    lr.next_state = Some(tr.to);
                    lr.next_time = 0.0;
                    lr.trans_elapsed = 0.0;
                    lr.trans_dur = tr.duration;
                    lr.interruption = tr.interruption;
                    if interrupted {
                        eval_state(&ldesc.states[lr.state], lr.time, clips, rest, &mut self.sub_instances,
                            &graph.sub_graphs, &mut lr.curr_pose, 0.0);
                        lr.inertial.half_life = (tr.duration * 0.2).max(0.01);
                        lr.inertial.transition(&lr.prev_pose, &lr.curr_pose);
                    }
                }
            }

            let st_cur = &ldesc.states[lr.state];
            lr.time += dt * st_cur.speed;
            eval_state(
                st_cur, lr.time, clips, rest, &mut self.sub_instances,
                &graph.sub_graphs, &mut lr.curr_pose, dt,
            );

            if let Some(ns) = lr.next_state {
                let st_next = &ldesc.states[ns];
                lr.next_time += dt * st_next.speed;
                lr.trans_elapsed += dt;
                eval_state(
                    st_next, lr.next_time, clips, rest, &mut self.sub_instances,
                    &graph.sub_graphs, &mut lr.blend_pose, dt,
                );
                let alpha = (lr.trans_elapsed / lr.trans_dur.max(1e-5)).clamp(0.0, 1.0);
                crossfade(&lr.curr_pose, &lr.blend_pose, alpha, &mut lr.layer_pose);
                if alpha >= 1.0 {
                    lr.state = ns;
                    lr.time = lr.next_time;
                    lr.next_state = None;
                    lr.curr_pose.reset_from(&lr.layer_pose);
                }
            } else {
                lr.layer_pose.reset_from(&lr.curr_pose);
            }
            lr.inertial.update_and_apply(dt, &mut lr.layer_pose);

            if li == 0 && !ldesc.additive {
                out_pose.reset_from(&lr.layer_pose);
            } else if ldesc.additive {
                lr.blend_pose.reset_from(out_pose);
                blend_additive(
                    &lr.blend_pose, &lr.layer_pose, rest,
                    graph.layer_masks[li].as_ref(), ldesc.weight, out_pose,
                );
            } else if let Some(mask) = &graph.layer_masks[li] {
                lr.blend_pose.reset_from(out_pose);
                blend_masked(&lr.blend_pose, &lr.layer_pose, mask, ldesc.weight, out_pose);
            } else {
                lr.blend_pose.reset_from(out_pose);
                crossfade(&lr.blend_pose, &lr.layer_pose, ldesc.weight, out_pose);
            }
        }
    }
}

fn state_duration(st: &StateDesc, clips: &[CompressedClip]) -> f32 {
    match st.kind {
        StateKind::Clip(ci) => clips.get(ci).map_or(0.0, |c| c.duration),
        StateKind::SubGraph(_) => 0.0,
    }
}

fn eval_state(
    st: &StateDesc,
    time: f32,
    clips: &[CompressedClip],
    rest: &Pose,
    subs: &mut [GraphInstance],
    sub_graphs: &[CompiledGraph],
    out: &mut Pose,
    dt: f32,
) {
    match st.kind {
        StateKind::Clip(ci) => {
            if let Some(c) = clips.get(ci) {
                c.sample_into(time, st.looping, out);
            } else {
                out.reset_from(rest);
            }
        }
        StateKind::SubGraph(si) => {
            if let (Some(inst), Some(sg)) = (subs.get_mut(si), sub_graphs.get(si)) {
                inst.update(sg, clips, rest, dt, out);
            } else {
                out.reset_from(rest);
            }
        }
    }
}
