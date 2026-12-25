//! SPIR-V IR optimizer: inlining, mem2reg SSA promotion, constant folding, CSE, and DCE.
use crate::ir::{ConstDef, Func, Module, TypeDef};
use crate::opt_inline::inline_functions;
use crate::opt_mem2reg::{block_successors, promote_mem2reg, Cfg};
use crate::spirv;
use std::collections::{BTreeMap, BTreeSet};

/// Run up to 4 fixpoint optimization rounds on a SPIR-V IR `Module`.
pub fn optimize(module: &mut Module) {
    for _ in 0..4 {
        let mut changed = false;
        if inline_functions(module) {
            changed = true;
        }
        let funcs = std::mem::take(&mut module.functions);
        let mut out = Vec::with_capacity(funcs.len());
        for mut f in funcs {
            if promote_mem2reg(&mut f, module) {
                changed = true;
            }
            if fold_constants(&mut f, module) {
                changed = true;
            }
            if eliminate_trivial_phis(&mut f) {
                changed = true;
            }
            if local_cse(&mut f) {
                changed = true;
            }
            if dead_code_elim(&mut f, module) {
                changed = true;
            }
            out.push(f);
        }
        module.functions = out;
        if remove_dead_functions(module) {
            changed = true;
        }
        if !changed {
            break;
        }
    }
}

fn fold_constants(func: &mut Func, module: &mut Module) -> bool {
    let bound = module.next_id as usize;
    let mut scalar_lo: Vec<Option<u32>> = vec![None; bound];
    let mut bool_val: Vec<Option<bool>> = vec![None; bound];
    for &(id, ref def) in &module.consts {
        let idx = id as usize;
        if idx >= bound {
            continue;
        }
        match def {
            ConstDef::Scalar { lo, wide: false, .. } => scalar_lo[idx] = Some(*lo),
            ConstDef::Bool { val, .. } => bool_val[idx] = Some(*val),
            _ => {}
        }
    }
    let mut replacements: Vec<u32> = vec![0; bound];
    let mut changed = false;
    for b in &mut func.blocks {
        for inst in &mut b.insts {
            if let Some(cid) = try_fold_fast(inst, &scalar_lo, &bool_val, module) {
                if (inst.id as usize) < bound {
                    replacements[inst.id as usize] = cid;
                }
                if (cid as usize) < scalar_lo.len() {
                    if let Some((_, def)) = module.consts.last().filter(|(i, _)| *i == cid) {
                        match def {
                            ConstDef::Scalar { lo, wide: false, .. } => scalar_lo[cid as usize] = Some(*lo),
                            ConstDef::Bool { val, .. } => bool_val[cid as usize] = Some(*val),
                            _ => {}
                        }
                    }
                }
                changed = true;
            }
        }
    }
    if !changed {
        return false;
    }
    for b in &mut func.blocks {
        b.insts.retain(|i| i.id == 0 || (i.id as usize) >= bound || replacements[i.id as usize] == 0);
        for inst in &mut b.insts {
            for (oi, op) in inst.ops.iter_mut().enumerate() {
                if !is_lit_operand(inst.op, oi) && (*op as usize) < bound {
                    let r = replacements[*op as usize];
                    if r != 0 {
                        *op = r;
                    }
                }
            }
        }
    }
    true
}

fn try_fold_fast(
    inst: &crate::ir::Inst,
    scalar_lo: &[Option<u32>],
    bool_val: &[Option<bool>],
    module: &mut Module,
) -> Option<u32> {
    if inst.id == 0 {
        return None;
    }
    let get_s = |id: u32| scalar_lo.get(id as usize).copied().flatten();
    let get_b = |id: u32| bool_val.get(id as usize).copied().flatten();
    match inst.op {
        spirv::OP_I_ADD | spirv::OP_I_SUB | spirv::OP_I_MUL
        | spirv::OP_BITWISE_AND | spirv::OP_BITWISE_OR | spirv::OP_BITWISE_XOR
        | spirv::OP_SHIFT_LEFT_LOGICAL | spirv::OP_SHIFT_RIGHT_LOGICAL => {
            if !matches!(module.type_by_id.get(&inst.ty), Some(TypeDef::Int { width: 32, .. })) {
                return None;
            }
            let (Some(a), Some(b)) = (get_s(inst.ops[0]), get_s(inst.ops[1])) else { return None };
            let res = match inst.op {
                spirv::OP_I_ADD => a.wrapping_add(b),
                spirv::OP_I_SUB => a.wrapping_sub(b),
                spirv::OP_I_MUL => a.wrapping_mul(b),
                spirv::OP_BITWISE_AND => a & b,
                spirv::OP_BITWISE_OR => a | b,
                spirv::OP_BITWISE_XOR => a ^ b,
                spirv::OP_SHIFT_LEFT_LOGICAL => a.wrapping_shl(b),
                spirv::OP_SHIFT_RIGHT_LOGICAL => a.wrapping_shr(b),
                _ => return None,
            };
            Some(module.const_scalar_bits(inst.ty, res as u64, false))
        }
        spirv::OP_F_ADD | spirv::OP_F_SUB | spirv::OP_F_MUL | spirv::OP_F_DIV => {
            if module.type_by_id.get(&inst.ty) != Some(&TypeDef::Float { width: 32 }) {
                return None;
            }
            let (Some(ab), Some(bb)) = (get_s(inst.ops[0]), get_s(inst.ops[1])) else { return None };
            let (a, b) = (f32::from_bits(ab), f32::from_bits(bb));
            let res = match inst.op {
                spirv::OP_F_ADD => a + b,
                spirv::OP_F_SUB => a - b,
                spirv::OP_F_MUL => a * b,
                spirv::OP_F_DIV if b != 0.0 => a / b,
                _ => return None,
            };
            if res.is_nan() || res.is_infinite() {
                return None;
            }
            Some(module.const_f32(res))
        }
        spirv::OP_F_NEGATE => {
            if module.type_by_id.get(&inst.ty) != Some(&TypeDef::Float { width: 32 }) {
                return None;
            }
            let lo = get_s(inst.ops[0])?;
            Some(module.const_f32(-f32::from_bits(lo)))
        }
        spirv::OP_LOGICAL_NOT => Some(module.const_bool(!get_b(inst.ops[0])?)),
        spirv::OP_SELECT => Some(if get_b(inst.ops[0])? { inst.ops[1] } else { inst.ops[2] }),
        _ => None,
    }
}

fn eliminate_trivial_phis(func: &mut Func) -> bool {
    let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
    for b in &func.blocks {
        for inst in &b.insts {
            if inst.op != spirv::OP_PHI {
                break;
            }
            let mut unique: Option<u32> = None;
            let mut trivial = true;
            let mut k = 0usize;
            while k < inst.ops.len() {
                let v = inst.ops[k];
                if v != inst.id {
                    match unique {
                        None => unique = Some(v),
                        Some(u) if u == v => {}
                        Some(_) => {
                            trivial = false;
                            break;
                        }
                    }
                }
                k += 2;
            }
            if trivial {
                if let Some(u) = unique {
                    remap.insert(inst.id, u);
                }
            }
        }
    }
    if remap.is_empty() {
        return false;
    }
    for b in &mut func.blocks {
        b.insts.retain(|i| !remap.contains_key(&i.id));
        for inst in &mut b.insts {
            for (oi, op) in inst.ops.iter_mut().enumerate() {
                if !is_lit_operand(inst.op, oi) {
                    if let Some(&r) = remap.get(op) {
                        *op = r;
                    }
                }
            }
        }
    }
    true
}

/// Block-local common subexpression elimination for pure side-effect-free ops.
fn local_cse(func: &mut Func) -> bool {
    let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
    for b in &mut func.blocks {
        let mut seen: BTreeMap<(u16, u32, Vec<u32>), u32> = BTreeMap::new();
        for inst in &b.insts {
            if inst.id == 0 || !is_pure_op(inst.op) {
                continue;
            }
            let key = (inst.op, inst.ty, inst.ops.clone());
            if let Some(&prev) = seen.get(&key) {
                remap.insert(inst.id, prev);
            } else {
                seen.insert(key, inst.id);
            }
        }
    }
    if remap.is_empty() {
        return false;
    }
    for b in &mut func.blocks {
        b.insts.retain(|i| !remap.contains_key(&i.id));
        for inst in &mut b.insts {
            for (oi, op) in inst.ops.iter_mut().enumerate() {
                if !is_lit_operand(inst.op, oi) {
                    if let Some(&r) = remap.get(op) {
                        *op = r;
                    }
                }
            }
        }
    }
    true
}

fn dead_code_elim(func: &mut Func, module: &Module) -> bool {
    let mut changed = false;
    // Remove unreachable blocks (keeping entry block 0).
    let cfg = Cfg::build(func);
    let mut reachable = vec![false; func.blocks.len()];
    for &b in &cfg.rpo {
        reachable[b] = true;
    }
    // Keep merge/continue blocks referenced by live structured merge instructions.
    for i in 0..func.blocks.len() {
        if !reachable[i] {
            continue;
        }
        for inst in &func.blocks[i].insts {
            if inst.op == spirv::OP_SELECTION_MERGE {
                if let Some(&mi) = cfg.id_to_idx.get(&inst.ops[0]) {
                    reachable[mi] = true;
                }
            } else if inst.op == spirv::OP_LOOP_MERGE {
                if let Some(&mi) = cfg.id_to_idx.get(&inst.ops[0]) {
                    reachable[mi] = true;
                }
                if let Some(&ci) = cfg.id_to_idx.get(&inst.ops[1]) {
                    reachable[ci] = true;
                }
            }
        }
    }
    if reachable.iter().any(|&r| !r) {
        let mut dead_ids = BTreeSet::new();
        for (i, b) in func.blocks.iter().enumerate() {
            if !reachable[i] {
                dead_ids.insert(b.id);
            }
        }
        func.blocks.retain(|b| !dead_ids.contains(&b.id));
        for b in &mut func.blocks {
            for inst in &mut b.insts {
                if inst.op == spirv::OP_PHI {
                    let mut new_ops = Vec::with_capacity(inst.ops.len());
                    let mut k = 0usize;
                    while k + 1 < inst.ops.len() {
                        if !dead_ids.contains(&inst.ops[k + 1]) {
                            new_ops.push(inst.ops[k]);
                            new_ops.push(inst.ops[k + 1]);
                        }
                        k += 2;
                    }
                    inst.ops = new_ops;
                }
            }
        }
        changed = true;
    }
    let _ = block_successors;
    // Dense Vec<bool> tables replace BTreeSet lookups for fast O(N) DCE on large shaders.
    let bound = module.next_id as usize;
    let mut pinned = vec![false; bound];
    for d in &module.decorations {
        if (d.target as usize) < bound {
            pinned[d.target as usize] = true;
        }
    }
    let mut used = vec![false; bound];
    for b in &func.blocks {
        for inst in &b.insts {
            let is_pin = (inst.id as usize) < bound && pinned[inst.id as usize];
            if inst.id == 0 || !is_pure_op(inst.op) || is_pin {
                for (oi, &op) in inst.ops.iter().enumerate() {
                    if !is_lit_operand(inst.op, oi) && (op as usize) < bound {
                        used[op as usize] = true;
                    }
                }
            }
        }
    }
    // Single reverse pass for acyclic defs plus one extra pass when loops carry back-edges.
    let passes = if func.blocks.len() > 1 { 2 } else { 1 };
    for _ in 0..passes {
        for b in func.blocks.iter().rev() {
            for inst in b.insts.iter().rev() {
                if inst.id != 0 && (inst.id as usize) < bound && used[inst.id as usize] {
                    for (oi, &op) in inst.ops.iter().enumerate() {
                        if !is_lit_operand(inst.op, oi) && (op as usize) < bound {
                            used[op as usize] = true;
                        }
                    }
                }
            }
        }
    }
    for b in &mut func.blocks {
        let before = b.insts.len();
        b.insts.retain(|inst| {
            let is_pin = (inst.id as usize) < bound && pinned[inst.id as usize];
            if inst.id == 0 || !is_pure_op(inst.op) || is_pin {
                return true;
            }
            (inst.id as usize) < bound && used[inst.id as usize]
        });
        if b.insts.len() != before {
            changed = true;
        }
    }
    changed
}

fn remove_dead_functions(module: &mut Module) -> bool {
    let mut live: BTreeSet<u32> = module.entry_points.iter().map(|ep| ep.func_id).collect();
    let mut work: Vec<u32> = live.iter().copied().collect();
    while let Some(fid) = work.pop() {
        if let Some(f) = module.functions.iter().find(|f| f.id == fid) {
            for b in &f.blocks {
                for inst in &b.insts {
                    if inst.op == spirv::OP_FUNCTION_CALL {
                        if let Some(&callee) = inst.ops.first() {
                            if live.insert(callee) {
                                work.push(callee);
                            }
                        }
                    }
                }
            }
        }
    }
    let before = module.functions.len();
    module.functions.retain(|f| live.contains(&f.id));
    module.functions.len() != before
}

fn is_pure_op(op: u16) -> bool {
    matches!(
        op,
        spirv::OP_I_ADD
            | spirv::OP_F_ADD
            | spirv::OP_I_SUB
            | spirv::OP_F_SUB
            | spirv::OP_I_MUL
            | spirv::OP_F_MUL
            | spirv::OP_U_DIV
            | spirv::OP_S_DIV
            | spirv::OP_F_DIV
            | spirv::OP_U_MOD
            | spirv::OP_S_MOD
            | spirv::OP_F_MOD
            | spirv::OP_S_NEGATE
            | spirv::OP_F_NEGATE
            | spirv::OP_BITWISE_AND
            | spirv::OP_BITWISE_OR
            | spirv::OP_BITWISE_XOR
            | spirv::OP_NOT
            | spirv::OP_SHIFT_LEFT_LOGICAL
            | spirv::OP_SHIFT_RIGHT_LOGICAL
            | spirv::OP_SHIFT_RIGHT_ARITHMETIC
            | spirv::OP_VECTOR_TIMES_SCALAR
            | spirv::OP_MATRIX_TIMES_SCALAR
            | spirv::OP_VECTOR_TIMES_MATRIX
            | spirv::OP_MATRIX_TIMES_VECTOR
            | spirv::OP_MATRIX_TIMES_MATRIX
            | spirv::OP_DOT
            | spirv::OP_TRANSPOSE
            | spirv::OP_COMPOSITE_CONSTRUCT
            | spirv::OP_COMPOSITE_EXTRACT
            | spirv::OP_COMPOSITE_INSERT
            | spirv::OP_VECTOR_SHUFFLE
            | spirv::OP_SELECT
            | spirv::OP_LOGICAL_AND
            | spirv::OP_LOGICAL_OR
            | spirv::OP_LOGICAL_NOT
            | spirv::OP_I_EQUAL
            | spirv::OP_I_NOT_EQUAL
            | spirv::OP_S_LESS_THAN
            | spirv::OP_U_LESS_THAN
            | spirv::OP_S_LESS_THAN_EQUAL
            | spirv::OP_U_LESS_THAN_EQUAL
            | spirv::OP_S_GREATER_THAN
            | spirv::OP_U_GREATER_THAN
            | spirv::OP_S_GREATER_THAN_EQUAL
            | spirv::OP_U_GREATER_THAN_EQUAL
            | spirv::OP_F_ORD_EQUAL
            | spirv::OP_F_ORD_NOT_EQUAL
            | spirv::OP_F_ORD_LESS_THAN
            | spirv::OP_F_ORD_LESS_THAN_EQUAL
            | spirv::OP_F_ORD_GREATER_THAN
            | spirv::OP_F_ORD_GREATER_THAN_EQUAL
            | spirv::OP_CONVERT_F_TO_S
            | spirv::OP_CONVERT_F_TO_U
            | spirv::OP_CONVERT_S_TO_F
            | spirv::OP_CONVERT_U_TO_F
            | spirv::OP_S_CONVERT
            | spirv::OP_U_CONVERT
            | spirv::OP_F_CONVERT
            | spirv::OP_BITCAST
            | spirv::OP_EXT_INST
            | spirv::OP_PHI
            | spirv::OP_VARIABLE
    )
}

fn is_lit_operand(op: u16, oi: usize) -> bool {
    (op == spirv::OP_COMPOSITE_EXTRACT && oi >= 1)
        || (op == spirv::OP_COMPOSITE_INSERT && oi >= 2)
        || (op == spirv::OP_VECTOR_SHUFFLE && oi >= 2)
        || (op == spirv::OP_EXT_INST && oi == 1)
        || (op == spirv::OP_SELECTION_MERGE && oi == 1)
        || (op == spirv::OP_LOOP_MERGE && oi == 2)
        || (op == spirv::OP_VARIABLE && oi == 0)
        || (op == spirv::OP_PHI && oi % 2 == 1)
        || (op == spirv::OP_SWITCH && oi >= 2 && oi % 2 == 0)
        || (op == spirv::OP_LOAD && oi >= 1)
        || (op == spirv::OP_STORE && oi >= 2)
}
