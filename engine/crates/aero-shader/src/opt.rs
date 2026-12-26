//! SPIR-V IR optimizer: inlining, SROA, mem2reg, unrolling, folding, hoisting, dom CSE, DCE.
use crate::ir::{Func, Module};
use crate::opt_fold::{fold_constants, remove_dead_branches};
use crate::opt_hoist::hoist_branch_common;
use crate::opt_inline::inline_functions;
use crate::opt_mem2reg::{promote_mem2reg, Cfg};
use crate::opt_sroa::scalarize_aggregates;
use crate::opt_unroll::unroll_loops;
use crate::spirv;
use std::collections::{BTreeMap, BTreeSet};

/// Run up to 6 fixpoint optimization rounds on a SPIR-V IR `Module`.
pub fn optimize(module: &mut Module) {
    for _ in 0..6 {
        let mut changed = false;
        if inline_functions(module) {
            changed = true;
        }
        let funcs = std::mem::take(&mut module.functions);
        let mut out = Vec::with_capacity(funcs.len());
        for mut f in funcs {
            for _ in 0..4 {
                if !scalarize_aggregates(&mut f, module) {
                    break;
                }
                changed = true;
            }
            if promote_mem2reg(&mut f, module) {
                changed = true;
            }
            if fold_constants(&mut f, module) {
                changed = true;
            }
            if unroll_loops(&mut f, module) {
                changed = true;
            }
            if remove_dead_branches(&mut f, module) {
                changed = true;
            }
            if hoist_branch_common(&mut f, module) {
                changed = true;
            }
            if eliminate_trivial_phis(&mut f) {
                changed = true;
            }
            if dominator_cse(&mut f, module) {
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
    apply_value_remap(func, &remap);
    true
}

/// Cross-block common subexpression elimination scoped along the dominator tree.
fn dominator_cse(func: &mut Func, module: &Module) -> bool {
    if func.blocks.is_empty() {
        return false;
    }
    let cfg = Cfg::build(func);
    let children = cfg.dom_children();
    let immut = crate::opt_cse::find_immutable_ptrs(func, module);
    let mut seen: BTreeMap<(u16, u32, Vec<u32>), u32> = BTreeMap::new();
    let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
    cse_walk(0, func, &children, &immut, &mut seen, &mut remap);
    if remap.is_empty() {
        return false;
    }
    apply_value_remap(func, &remap);
    true
}

fn cse_walk(
    bi: usize,
    func: &Func,
    children: &[Vec<usize>],
    immut: &BTreeSet<u32>,
    seen: &mut BTreeMap<(u16, u32, Vec<u32>), u32>,
    remap: &mut BTreeMap<u32, u32>,
) {
    let mut added = Vec::new();
    for inst in &func.blocks[bi].insts {
        let immut_load = inst.op == spirv::OP_LOAD
            && (inst.ops.len() == 1 || (inst.ops.len() == 3 && inst.ops[1] == 2))
            && inst.ops.first().is_some_and(|p| immut.contains(p));
        // Never deduplicate allocations or phis; only pure side-effect-free value ops and immutable loads.
        if inst.id == 0
            || inst.op == spirv::OP_VARIABLE
            || inst.op == spirv::OP_PHI
            || (!is_pure_op(inst.op) && !immut_load)
        {
            continue;
        }
        let mut ops = inst.ops.clone();
        for (oi, op) in ops.iter_mut().enumerate() {
            if !is_lit_operand(inst.op, oi) {
                if let Some(&r) = remap.get(op) {
                    *op = r;
                }
            }
        }
        let key = (inst.op, inst.ty, ops);
        if let Some(&prev) = seen.get(&key) {
            remap.insert(inst.id, prev);
        } else {
            seen.insert(key.clone(), inst.id);
            added.push(key);
        }
    }
    for &c in &children[bi] {
        cse_walk(c, func, children, immut, seen, remap);
    }
    for k in added {
        seen.remove(&k);
    }
}

pub(crate) fn apply_value_remap(func: &mut Func, remap: &BTreeMap<u32, u32>) {
    let resolve = |mut id: u32| -> u32 {
        for _ in 0..16 {
            match remap.get(&id) {
                Some(&n) if n != id => id = n,
                _ => break,
            }
        }
        id
    };
    for b in &mut func.blocks {
        b.insts.retain(|i| !remap.contains_key(&i.id));
        for inst in &mut b.insts {
            for (oi, op) in inst.ops.iter_mut().enumerate() {
                if !is_lit_operand(inst.op, oi) {
                    *op = resolve(*op);
                }
            }
        }
    }
}

fn dead_code_elim(func: &mut Func, module: &Module) -> bool {
    let mut changed = false;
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

    // Exact worklist liveness analysis using dense Vec tables for O(N) performance.
    let bound = module.next_id as usize;
    let mut pinned = vec![false; bound];
    for d in &module.decorations {
        if (d.target as usize) < bound {
            pinned[d.target as usize] = true;
        }
    }
    let mut def_loc: Vec<(usize, usize)> = vec![(usize::MAX, 0); bound];
    let mut used = vec![false; bound];
    let mut work: Vec<u32> = Vec::new();
    for (bi, b) in func.blocks.iter().enumerate() {
        for (ii, inst) in b.insts.iter().enumerate() {
            if inst.id != 0 && (inst.id as usize) < bound {
                def_loc[inst.id as usize] = (bi, ii);
            }
            let is_pin = (inst.id as usize) < bound && pinned[inst.id as usize];
            if inst.id == 0 || !is_pure_op(inst.op) || is_pin {
                for (oi, &op) in inst.ops.iter().enumerate() {
                    if !is_lit_operand(inst.op, oi) && (op as usize) < bound && !used[op as usize] {
                        used[op as usize] = true;
                        work.push(op);
                    }
                }
            }
        }
    }
    while let Some(id) = work.pop() {
        let (bi, ii) = def_loc[id as usize];
        if bi == usize::MAX {
            continue;
        }
        let inst = &func.blocks[bi].insts[ii];
        for (oi, &op) in inst.ops.iter().enumerate() {
            if !is_lit_operand(inst.op, oi) && (op as usize) < bound && !used[op as usize] {
                used[op as usize] = true;
                work.push(op);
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

pub(crate) fn is_pure_op(op: u16) -> bool {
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
            | spirv::OP_LOGICAL_EQUAL
            | spirv::OP_LOGICAL_NOT_EQUAL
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
            | spirv::OP_ANY
            | spirv::OP_ALL
            | spirv::OP_ACCESS_CHAIN
            | spirv::OP_IN_BOUNDS_ACCESS_CHAIN
    )
}

pub(crate) fn is_lit_operand(op: u16, oi: usize) -> bool {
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
        || (op == spirv::OP_ARRAY_LENGTH && oi == 1)
}
