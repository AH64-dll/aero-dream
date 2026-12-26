//! Scalar Replacement of Aggregates (SROA) for non-dynamically-indexed struct/array locals.
use crate::ir::{Func, Inst, Module, TypeDef};
use crate::spirv;
use std::collections::{BTreeMap, BTreeSet};

const MAX_STRUCT_MEMBERS: usize = 32;
const MAX_ARRAY_LEN: u32 = 16;

struct SplitAgg {
    agg_ty: u32,
    elems: Vec<u32>,
    elem_vars: Vec<u32>,
}

/// Split non-escaping local structs (and small fixed arrays) that are only constant-indexed.
pub fn scalarize_aggregates(func: &mut Func, module: &mut Module) -> bool {
    if func.blocks.is_empty() {
        return false;
    }
    let pinned: BTreeSet<u32> = module.decorations.iter().map(|d| d.target).collect();
    let block_tys: BTreeSet<u32> = module
        .decorations
        .iter()
        .filter(|d| d.dec == spirv::DEC_BLOCK)
        .map(|d| d.target)
        .collect();
    let const_i32: BTreeMap<u32, u32> = module
        .consts
        .iter()
        .filter_map(|&(id, ref def)| match def {
            crate::ir::ConstDef::Scalar { ty, lo, wide: false, .. } => {
                matches!(module.type_by_id.get(ty), Some(TypeDef::Int { width: 32, .. }))
                    .then_some((id, *lo))
            }
            _ => None,
        })
        .collect();

    let mut cands: BTreeMap<u32, (u32, Vec<u32>)> = BTreeMap::new();
    for inst in &func.blocks[0].insts {
        if inst.op != spirv::OP_VARIABLE || inst.ops.first() != Some(&spirv::SC_FUNCTION) {
            continue;
        }
        if pinned.contains(&inst.id) {
            continue;
        }
        let Some(pointee) = module.type_of_ptr_pointee(inst.ty) else { continue };
        if block_tys.contains(&pointee) {
            continue;
        }
        let elems = match module.type_by_id.get(&pointee) {
            Some(TypeDef::Struct { members, .. })
                if !members.is_empty() && members.len() <= MAX_STRUCT_MEMBERS =>
            {
                members.clone()
            }
            Some(TypeDef::Array { elem, len_id, .. }) => {
                let Some(&len) = const_i32.get(len_id) else { continue };
                if len == 0 || len > MAX_ARRAY_LEN {
                    continue;
                }
                vec![*elem; len as usize]
            }
            _ => continue,
        };
        cands.insert(inst.id, (pointee, elems));
    }
    if cands.is_empty() {
        return false;
    }

    let mut bad = BTreeSet::new();
    for b in &func.blocks {
        for inst in &b.insts {
            if inst.op == spirv::OP_VARIABLE {
                continue;
            }
            let used_ids: Vec<(usize, u32)> = inst
                .ops
                .iter()
                .enumerate()
                .filter(|&(oi, &op)| !crate::opt::is_lit_operand(inst.op, oi) && cands.contains_key(&op))
                .map(|(oi, &op)| (oi, op))
                .collect();
            if used_ids.is_empty() {
                continue;
            }
            match inst.op {
                spirv::OP_LOAD if inst.ops.len() == 1 => {}
                spirv::OP_STORE if inst.ops.len() == 2 => {
                    if cands.contains_key(&inst.ops[1]) {
                        bad.insert(inst.ops[1]);
                    }
                }
                spirv::OP_ACCESS_CHAIN | spirv::OP_IN_BOUNDS_ACCESS_CHAIN if inst.ops.len() >= 2 => {
                    let base = inst.ops[0];
                    if cands.contains_key(&base) {
                        let len = cands[&base].1.len() as u32;
                        let ok = const_i32.get(&inst.ops[1]).is_some_and(|&idx| idx < len);
                        if !ok {
                            bad.insert(base);
                        }
                    }
                    for &(oi, op) in &used_ids {
                        if oi != 0 {
                            bad.insert(op);
                        }
                    }
                }
                _ => {
                    for (_, op) in used_ids {
                        bad.insert(op);
                    }
                }
            }
        }
    }
    for id in bad {
        cands.remove(&id);
    }
    if cands.is_empty() {
        return false;
    }

    let mut splits: BTreeMap<u32, SplitAgg> = BTreeMap::new();
    let mut new_vars: Vec<Inst> = Vec::new();
    for (var_id, (agg_ty, elems)) in cands {
        let mut elem_vars = Vec::with_capacity(elems.len());
        for &ety in &elems {
            let ptr_ty = module.ty_ptr(spirv::SC_FUNCTION, ety);
            let vid = module.alloc_id();
            new_vars.push(Inst {
                op: spirv::OP_VARIABLE,
                ty: ptr_ty,
                id: vid,
                ops: vec![spirv::SC_FUNCTION],
            });
            elem_vars.push(vid);
        }
        splits.insert(var_id, SplitAgg { agg_ty, elems, elem_vars });
    }

    let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
    for (bi, b) in func.blocks.iter_mut().enumerate() {
        let mut out = Vec::with_capacity(b.insts.len());
        for inst in b.insts.drain(..) {
            if bi == 0 && inst.op == spirv::OP_VARIABLE && splits.contains_key(&inst.id) {
                continue;
            }
            if inst.op == spirv::OP_LOAD && inst.ops.len() == 1 {
                if let Some(sp) = splits.get(&inst.ops[0]) {
                    let mut load_ids = Vec::with_capacity(sp.elems.len());
                    for (&ety, &vid) in sp.elems.iter().zip(&sp.elem_vars) {
                        let lid = module.alloc_id();
                        out.push(Inst { op: spirv::OP_LOAD, ty: ety, id: lid, ops: vec![vid] });
                        load_ids.push(lid);
                    }
                    out.push(Inst {
                        op: spirv::OP_COMPOSITE_CONSTRUCT,
                        ty: sp.agg_ty,
                        id: inst.id,
                        ops: load_ids,
                    });
                    continue;
                }
            }
            if inst.op == spirv::OP_STORE && inst.ops.len() == 2 {
                if let Some(sp) = splits.get(&inst.ops[0]) {
                    let val = inst.ops[1];
                    for (mi, (&ety, &vid)) in sp.elems.iter().zip(&sp.elem_vars).enumerate() {
                        let eid = module.alloc_id();
                        out.push(Inst {
                            op: spirv::OP_COMPOSITE_EXTRACT,
                            ty: ety,
                            id: eid,
                            ops: vec![val, mi as u32],
                        });
                        out.push(Inst {
                            op: spirv::OP_STORE,
                            ty: 0,
                            id: 0,
                            ops: vec![vid, eid],
                        });
                    }
                    continue;
                }
            }
            if matches!(inst.op, spirv::OP_ACCESS_CHAIN | spirv::OP_IN_BOUNDS_ACCESS_CHAIN)
                && inst.ops.len() >= 2
            {
                if let Some(sp) = splits.get(&inst.ops[0]) {
                    let idx = const_i32[&inst.ops[1]] as usize;
                    let member_var = sp.elem_vars[idx];
                    if inst.ops.len() == 2 {
                        remap.insert(inst.id, member_var);
                        continue;
                    }
                    let mut ops = Vec::with_capacity(inst.ops.len() - 1);
                    ops.push(member_var);
                    ops.extend_from_slice(&inst.ops[2..]);
                    out.push(Inst { op: inst.op, ty: inst.ty, id: inst.id, ops });
                    continue;
                }
            }
            out.push(inst);
        }
        b.insts = out;
    }

    if !new_vars.is_empty() {
        let entry = &mut func.blocks[0].insts;
        let pos = entry.iter().take_while(|i| i.op == spirv::OP_VARIABLE).count();
        let tail = entry.split_off(pos);
        entry.append(&mut new_vars);
        entry.extend(tail);
    }
    if !remap.is_empty() {
        crate::opt::apply_value_remap(func, &remap);
    }
    true
}
