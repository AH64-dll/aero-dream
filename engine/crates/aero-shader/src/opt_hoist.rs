//! Hoist identical pure computations and immutable loads shared by both sides of an `if`/`else`.
use crate::ir::{Func, Inst, Module};
use crate::opt_cse::find_immutable_ptrs;
use crate::opt_mem2reg::Cfg;
use crate::spirv;
use std::collections::{BTreeMap, BTreeSet};

/// Move common pure instructions (and immutable loads) above `OpSelectionMerge` diamonds.
pub fn hoist_branch_common(func: &mut Func, module: &Module) -> bool {
    if func.blocks.len() < 3 {
        return false;
    }
    let cfg = Cfg::build(func);
    let immut = find_immutable_ptrs(func, module);
    let mut preds = vec![Vec::new(); func.blocks.len()];
    for (i, s) in cfg.succs.iter().enumerate() {
        for &t in s {
            preds[t].push(i);
        }
    }
    let mut global_remap: BTreeMap<u32, u32> = BTreeMap::new();
    let mut changed = false;

    for ci in 0..func.blocks.len() {
        if cfg.idom[ci].is_none() {
            continue;
        }
        let clen = func.blocks[ci].insts.len();
        if clen < 2 {
            continue;
        }
        let sm = &func.blocks[ci].insts[clen - 2];
        let br = &func.blocks[ci].insts[clen - 1];
        if sm.op != spirv::OP_SELECTION_MERGE || br.op != spirv::OP_BRANCH_CONDITIONAL {
            continue;
        }
        let merge_id = sm.ops[0];
        let then_id = br.ops[1];
        let else_id = br.ops[2];
        if then_id == else_id || then_id == merge_id || else_id == merge_id {
            continue;
        }
        let (Some(&ti), Some(&ei)) = (cfg.id_to_idx.get(&then_id), cfg.id_to_idx.get(&else_id)) else {
            continue;
        };
        if preds[ti].len() != 1 || preds[ti][0] != ci || preds[ei].len() != 1 || preds[ei][0] != ci {
            continue;
        }
        if hoist_diamond(func, module, ci, ti, ei, &immut, &mut global_remap) {
            changed = true;
        }
    }

    if changed && !global_remap.is_empty() {
        crate::opt::apply_value_remap(func, &global_remap);
    }
    changed
}

fn hoist_diamond(
    func: &mut Func,
    module: &Module,
    ci: usize,
    ti: usize,
    ei: usize,
    immut: &BTreeSet<u32>,
    global_remap: &mut BTreeMap<u32, u32>,
) -> bool {
    let mut moved = Vec::new();
    let mut t_remap: BTreeMap<u32, u32> = BTreeMap::new();
    let mut e_remap: BTreeMap<u32, u32> = BTreeMap::new();
    let mut t_drop = BTreeSet::new();
    let mut e_drop = BTreeSet::new();
    let mut progress = true;
    while progress {
        progress = false;
        let t_defs: BTreeSet<u32> = func.blocks[ti]
            .insts
            .iter()
            .enumerate()
            .filter(|(idx, i)| !t_drop.contains(idx) && i.id != 0)
            .map(|(_, i)| i.id)
            .collect();
        let e_defs: BTreeSet<u32> = func.blocks[ei]
            .insts
            .iter()
            .enumerate()
            .filter(|(idx, i)| !e_drop.contains(idx) && i.id != 0)
            .map(|(_, i)| i.id)
            .collect();

        let mut e_keys: BTreeMap<(u16, u32, Vec<u32>), usize> = BTreeMap::new();
        for (e_idx, inst) in func.blocks[ei].insts.iter().enumerate() {
            if e_drop.contains(&e_idx) || !is_hoistable(inst, module, immut) {
                continue;
            }
            if !all_deps_ready(inst, &e_remap, &e_defs) {
                continue;
            }
            let key = canon_key(inst, &e_remap);
            e_keys.entry(key).or_insert(e_idx);
        }
        if e_keys.is_empty() {
            break;
        }
        for (t_idx, inst) in func.blocks[ti].insts.iter().enumerate() {
            if t_drop.contains(&t_idx) || !is_hoistable(inst, module, immut) {
                continue;
            }
            if !all_deps_ready(inst, &t_remap, &t_defs) {
                continue;
            }
            let key = canon_key(inst, &t_remap);
            if let Some(&e_idx) = e_keys.get(&key) {
                let mut hoisted = inst.clone();
                for (oi, op) in hoisted.ops.iter_mut().enumerate() {
                    if !crate::opt::is_lit_operand(hoisted.op, oi) {
                        *op = resolve(*op, &t_remap);
                    }
                }
                let e_id = func.blocks[ei].insts[e_idx].id;
                t_remap.insert(inst.id, inst.id);
                e_remap.insert(e_id, inst.id);
                global_remap.insert(e_id, inst.id);
                t_drop.insert(t_idx);
                e_drop.insert(e_idx);
                moved.push(hoisted);
                progress = true;
                break;
            }
        }
    }
    if moved.is_empty() {
        return false;
    }
    let mut keep_t = Vec::with_capacity(func.blocks[ti].insts.len());
    for (idx, inst) in func.blocks[ti].insts.drain(..).enumerate() {
        if !t_drop.contains(&idx) {
            keep_t.push(inst);
        }
    }
    func.blocks[ti].insts = keep_t;
    let mut keep_e = Vec::with_capacity(func.blocks[ei].insts.len());
    for (idx, inst) in func.blocks[ei].insts.drain(..).enumerate() {
        if !e_drop.contains(&idx) {
            keep_e.push(inst);
        }
    }
    func.blocks[ei].insts = keep_e;
    let insert_at = func.blocks[ci].insts.len() - 2;
    func.blocks[ci].insts.splice(insert_at..insert_at, moved);
    true
}

fn is_hoistable(inst: &Inst, module: &Module, immut: &BTreeSet<u32>) -> bool {
    if inst.id == 0 || inst.op == spirv::OP_VARIABLE || inst.op == spirv::OP_PHI {
        return false;
    }
    if inst.op == spirv::OP_LOAD {
        return (inst.ops.len() == 1 || (inst.ops.len() == 3 && inst.ops[1] == 2))
            && inst.ops.first().is_some_and(|p| immut.contains(p));
    }
    if inst.op == spirv::OP_EXT_INST {
        return inst.ops.first() == Some(&module.glsl_ext_id)
            && inst.ops.get(1).is_some_and(|&ext| is_pure_glsl(ext));
    }
    crate::opt::is_pure_op(inst.op)
}

fn is_pure_glsl(ext: u32) -> bool {
    !matches!(
        ext,
        spirv::GLSL_MODF
            | spirv::GLSL_FREXP
            | spirv::GLSL_INTERPOLATE_AT_CENTROID
            | spirv::GLSL_INTERPOLATE_AT_SAMPLE
            | spirv::GLSL_INTERPOLATE_AT_OFFSET
    )
}

fn all_deps_ready(inst: &Inst, remap: &BTreeMap<u32, u32>, local_defs: &BTreeSet<u32>) -> bool {
    for (oi, &op) in inst.ops.iter().enumerate() {
        if crate::opt::is_lit_operand(inst.op, oi) {
            continue;
        }
        let r = resolve(op, remap);
        if local_defs.contains(&r) {
            return false;
        }
    }
    true
}

fn canon_key(inst: &Inst, remap: &BTreeMap<u32, u32>) -> (u16, u32, Vec<u32>) {
    let mut ops: Vec<u32> = inst
        .ops
        .iter()
        .enumerate()
        .map(|(oi, &op)| if crate::opt::is_lit_operand(inst.op, oi) { op } else { resolve(op, remap) })
        .collect();
    if ops.len() == 2 && is_commutative(inst.op) && ops[0] > ops[1] {
        ops.swap(0, 1);
    }
    (inst.op, inst.ty, ops)
}

fn is_commutative(op: u16) -> bool {
    matches!(
        op,
        spirv::OP_I_ADD
            | spirv::OP_F_ADD
            | spirv::OP_I_MUL
            | spirv::OP_F_MUL
            | spirv::OP_BITWISE_AND
            | spirv::OP_BITWISE_OR
            | spirv::OP_BITWISE_XOR
            | spirv::OP_LOGICAL_AND
            | spirv::OP_LOGICAL_OR
            | spirv::OP_I_EQUAL
            | spirv::OP_I_NOT_EQUAL
            | spirv::OP_F_ORD_EQUAL
            | spirv::OP_F_ORD_NOT_EQUAL
            | spirv::OP_DOT
    )
}

fn resolve(mut id: u32, remap: &BTreeMap<u32, u32>) -> u32 {
    for _ in 0..16 {
        match remap.get(&id) {
            Some(&n) if n != id => id = n,
            _ => break,
        }
    }
    id
}
