//! Validation and transition-condition evaluation for `CompiledGraph` and `GraphInstance`.
use super::{
    CompareOp, CompiledGraph, Condition, GraphDesc, ParamKind, ParamValue, StateKind, ANY_STATE,
    MAX_GRAPH_DEPTH,
};
use crate::blend::BoneMask;
use crate::skeleton::{AnimError, Skeleton};

pub(super) fn compile_inner(
    desc: &GraphDesc,
    clip_count: usize,
    skel: &Skeleton,
    depth: usize,
) -> Result<CompiledGraph, AnimError> {
    if depth > MAX_GRAPH_DEPTH {
        return Err(AnimError::new(format!("sub-graph nesting exceeds {MAX_GRAPH_DEPTH}")));
    }
    if desc.layers.is_empty() {
        return Err(AnimError::new("state graph requires at least one layer"));
    }
    for i in 0..desc.params.len() {
        if let ParamValue::Float(v) = desc.params[i].default {
            if !v.is_finite() {
                return Err(AnimError::new(format!("param '{}' default not finite", desc.params[i].name)));
            }
        }
        for j in (i + 1)..desc.params.len() {
            if desc.params[i].name == desc.params[j].name {
                return Err(AnimError::new(format!("duplicate param '{}'", desc.params[i].name)));
            }
        }
    }
    let mut sub_graphs = Vec::with_capacity(desc.sub_graphs.len());
    for sg in &desc.sub_graphs {
        sub_graphs.push(compile_inner(sg, clip_count, skel, depth + 1)?);
    }
    let mut layer_masks = Vec::with_capacity(desc.layers.len());
    for (li, layer) in desc.layers.iter().enumerate() {
        if layer.states.is_empty() {
            return Err(AnimError::new(format!("layer '{li}' ('{}') has no states", layer.name)));
        }
        if layer.default_state >= layer.states.len() {
            return Err(AnimError::new(format!("layer '{}' default state out of range", layer.name)));
        }
        if !layer.weight.is_finite() || layer.weight < 0.0 || layer.weight > 1.0 {
            return Err(AnimError::new(format!("layer '{}' weight out of [0, 1]", layer.name)));
        }
        for s in 0..layer.states.len() {
            let st = &layer.states[s];
            if !st.speed.is_finite() {
                return Err(AnimError::new(format!("state '{}' speed not finite", st.name)));
            }
            match st.kind {
                StateKind::Clip(ci) if ci >= clip_count => {
                    return Err(AnimError::new(format!("state '{}' clip {ci} >= {clip_count}", st.name)));
                }
                StateKind::SubGraph(si) if si >= desc.sub_graphs.len() => {
                    return Err(AnimError::new(format!("state '{}' sub-graph {si} invalid", st.name)));
                }
                _ => {}
            }
            for o in (s + 1)..layer.states.len() {
                if st.name == layer.states[o].name {
                    return Err(AnimError::new(format!("duplicate state '{}'", st.name)));
                }
            }
        }
        for tr in &layer.transitions {
            if tr.from != ANY_STATE && tr.from >= layer.states.len() {
                return Err(AnimError::new(format!("transition from {} invalid", tr.from)));
            }
            if tr.to >= layer.states.len() {
                return Err(AnimError::new(format!("transition to {} invalid", tr.to)));
            }
            if !tr.duration.is_finite() || tr.duration < 0.0 {
                return Err(AnimError::new(format!("transition duration {} invalid", tr.duration)));
            }
            for c in &tr.conditions {
                match *c {
                    Condition::Param { index, op, value } => {
                        let Some(pd) = desc.params.get(index) else {
                            return Err(AnimError::new(format!("condition param {index} out of range")));
                        };
                        if pd.default.kind() != value.kind() {
                            return Err(AnimError::new(format!(
                                "param '{}' type mismatch in transition condition",
                                pd.name
                            )));
                        }
                        if matches!(value.kind(), ParamKind::Bool | ParamKind::Trigger)
                            && !matches!(op, CompareOp::Eq | CompareOp::Ne)
                        {
                            return Err(AnimError::new(format!(
                                "param '{}' only supports Eq/Ne comparison",
                                pd.name
                            )));
                        }
                        if let ParamValue::Float(v) = value {
                            if !v.is_finite() {
                                return Err(AnimError::new(format!(
                                    "param '{}' condition value not finite",
                                    pd.name
                                )));
                            }
                        }
                    }
                    Condition::ExitTime(et) if !et.is_finite() || !(0.0..=1.0).contains(&et) => {
                        return Err(AnimError::new(format!("exit time {et} outside [0, 1]")));
                    }
                    _ => {}
                }
            }
        }
        let mask = match layer.mask_root {
            Some(root) => Some(BoneMask::from_subtree(skel, root, 1.0)?),
            None => None,
        };
        layer_masks.push(mask);
    }
    Ok(CompiledGraph { desc: desc.clone(), layer_masks, sub_graphs })
}

pub(super) fn all_conditions(conds: &[Condition], params: &[ParamValue], norm_time: f32) -> bool {
    for c in conds {
        match *c {
            Condition::ExitTime(t) => {
                if norm_time < t { return false; }
            }
            Condition::Param { index, op, value } => {
                let Some(&cur) = params.get(index) else { return false };
                if !eval_compare(cur, op, value) { return false; }
            }
        }
    }
    true
}

fn eval_compare(cur: ParamValue, op: CompareOp, target: ParamValue) -> bool {
    match (cur, target) {
        (ParamValue::Bool(a), ParamValue::Bool(b))
        | (ParamValue::Trigger(a), ParamValue::Trigger(b)) => match op {
            CompareOp::Eq => a == b, CompareOp::Ne => a != b, _ => false,
        },
        (ParamValue::Int(a), ParamValue::Int(b)) => match op {
            CompareOp::Eq => a == b, CompareOp::Ne => a != b,
            CompareOp::Gt => a > b, CompareOp::Ge => a >= b,
            CompareOp::Lt => a < b, CompareOp::Le => a <= b,
        },
        (ParamValue::Float(a), ParamValue::Float(b)) => match op {
            CompareOp::Eq => (a - b).abs() < 1e-5, CompareOp::Ne => (a - b).abs() >= 1e-5,
            CompareOp::Gt => a > b, CompareOp::Ge => a >= b,
            CompareOp::Lt => a < b, CompareOp::Le => a <= b,
        },
        _ => false,
    }
}

pub(super) fn consume_triggers(conds: &[Condition], params: &mut [ParamValue]) {
    for c in conds {
        if let Condition::Param { index, op, value: ParamValue::Trigger(target) } = *c {
            let clears = matches!((op, target), (CompareOp::Eq, true) | (CompareOp::Ne, false));
            if clears {
                if let Some(ParamValue::Trigger(flag)) = params.get_mut(index) {
                    *flag = false;
                }
            }
        }
    }
}
