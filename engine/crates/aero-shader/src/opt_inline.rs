//! Non-recursive function inlining pass on SPIR-V IR with call-site growth budget.
use crate::ir::{Func, Inst, Module};
use crate::spirv;
use std::collections::BTreeMap;

const MAX_INLINE_INSTS: usize = 96;
const MAX_INLINE_GROWTH: usize = 512;

/// Inline small non-recursive helper functions into callers using a single batched remap.
pub fn inline_functions(module: &mut Module) -> bool {
    let mut call_counts: BTreeMap<u32, usize> = BTreeMap::new();
    for f in &module.functions {
        for b in &f.blocks {
            for inst in &b.insts {
                if inst.op == spirv::OP_FUNCTION_CALL {
                    if let Some(&fid) = inst.ops.first() {
                        *call_counts.entry(fid).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    let callees: BTreeMap<u32, Func> = module
        .functions
        .iter()
        .filter(|f| {
            let cnt = call_counts.get(&f.id).copied().unwrap_or(0);
            cnt > 0 && cnt <= 16 && is_inlinable(f, module)
        })
        .map(|f| (f.id, f.clone()))
        .collect();
    if callees.is_empty() {
        return false;
    }
    let mut changed = false;
    let mut new_funcs = Vec::with_capacity(module.functions.len());
    let funcs = std::mem::take(&mut module.functions);
    for mut f in funcs {
        if inline_into_func(&mut f, &callees, module) {
            changed = true;
        }
        new_funcs.push(f);
    }
    module.functions = new_funcs;
    changed
}

fn is_inlinable(f: &Func, module: &Module) -> bool {
    if module.entry_points.iter().any(|ep| ep.func_id == f.id) {
        return false;
    }
    let mut total = 0usize;
    let mut returns = 0usize;
    for b in &f.blocks {
        for inst in &b.insts {
            total += 1;
            if inst.op == spirv::OP_FUNCTION_CALL && inst.ops.first() == Some(&f.id) {
                return false;
            }
            if matches!(inst.op, spirv::OP_RETURN | spirv::OP_RETURN_VALUE) {
                returns += 1;
            }
            if matches!(inst.op, spirv::OP_LOOP_MERGE | spirv::OP_SELECTION_MERGE | spirv::OP_PHI) {
                return false;
            }
        }
    }
    f.blocks.len() == 1 && returns == 1 && total <= MAX_INLINE_INSTS
}

fn inline_into_func(caller: &mut Func, callees: &BTreeMap<u32, Func>, module: &mut Module) -> bool {
    let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
    let mut local_vars: Vec<Inst> = Vec::new();
    let mut growth = 0usize;
    let mut changed = false;
    for bi in 0..caller.blocks.len() {
        let old = std::mem::take(&mut caller.blocks[bi].insts);
        let mut rebuilt = Vec::with_capacity(old.len());
        for inst in old {
            let mut inlined = false;
            if inst.op == spirv::OP_FUNCTION_CALL && growth < MAX_INLINE_GROWTH {
                if let Some(&fid) = inst.ops.first() {
                    if let Some(callee) = callees.get(&fid) {
                        if !has_caller_call(callee, caller.id) {
                            let (body, ret_id) = clone_single_block(callee, &inst.ops[1..], module, &remap);
                            growth += body.len();
                            for ins in body {
                                if ins.op == spirv::OP_VARIABLE {
                                    local_vars.push(ins);
                                } else {
                                    rebuilt.push(ins);
                                }
                            }
                            if inst.id != 0 && ret_id != 0 {
                                remap.insert(inst.id, ret_id);
                            }
                            changed = true;
                            inlined = true;
                        }
                    }
                }
            }
            if !inlined {
                rebuilt.push(inst);
            }
        }
        caller.blocks[bi].insts = rebuilt;
    }
    if !local_vars.is_empty() {
        let entry = &mut caller.blocks[0].insts;
        let mut pos = 0;
        while pos < entry.len() && entry[pos].op == spirv::OP_VARIABLE {
            pos += 1;
        }
        let tail = entry.split_off(pos);
        entry.append(&mut local_vars);
        entry.extend(tail);
    }
    if !remap.is_empty() {
        apply_remap(caller, &remap);
    }
    changed
}

fn has_caller_call(callee: &Func, caller_id: u32) -> bool {
    for b in &callee.blocks {
        for inst in &b.insts {
            if inst.op == spirv::OP_FUNCTION_CALL && inst.ops.first() == Some(&caller_id) {
                return true;
            }
        }
    }
    false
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

fn clone_single_block(
    callee: &Func,
    args: &[u32],
    module: &mut Module,
    outer_remap: &BTreeMap<u32, u32>,
) -> (Vec<Inst>, u32) {
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    for (i, &(pid, _)) in callee.params.iter().enumerate() {
        if let Some(&arg_id) = args.get(i) {
            map.insert(pid, resolve(arg_id, outer_remap));
        }
    }
    let mut body = Vec::with_capacity(callee.blocks[0].insts.len());
    let mut ret_id = 0u32;
    for inst in &callee.blocks[0].insts {
        if inst.op == spirv::OP_RETURN {
            continue;
        }
        if inst.op == spirv::OP_RETURN_VALUE {
            ret_id = map.get(&inst.ops[0]).copied().unwrap_or(inst.ops[0]);
            continue;
        }
        let new_id = if inst.id != 0 {
            let nid = module.alloc_id();
            map.insert(inst.id, nid);
            nid
        } else {
            0
        };
        let mut new_ops = Vec::with_capacity(inst.ops.len());
        for (oi, &op) in inst.ops.iter().enumerate() {
            let is_lit = (inst.op == spirv::OP_COMPOSITE_EXTRACT && oi >= 1)
                || (inst.op == spirv::OP_COMPOSITE_INSERT && oi >= 2)
                || (inst.op == spirv::OP_VECTOR_SHUFFLE && oi >= 2)
                || (inst.op == spirv::OP_VARIABLE && oi == 0)
                || (inst.op == spirv::OP_EXT_INST && oi == 1);
            if is_lit {
                new_ops.push(op);
            } else {
                new_ops.push(map.get(&op).copied().unwrap_or(op));
            }
        }
        body.push(Inst { op: inst.op, ty: inst.ty, id: new_id, ops: new_ops });
    }
    (body, ret_id)
}

fn apply_remap(func: &mut Func, remap: &BTreeMap<u32, u32>) {
    for b in &mut func.blocks {
        for inst in &mut b.insts {
            for (oi, op) in inst.ops.iter_mut().enumerate() {
                let is_lit = (inst.op == spirv::OP_COMPOSITE_EXTRACT && oi >= 1)
                    || (inst.op == spirv::OP_COMPOSITE_INSERT && oi >= 2)
                    || (inst.op == spirv::OP_VECTOR_SHUFFLE && oi >= 2)
                    || (inst.op == spirv::OP_EXT_INST && oi == 1)
                    || (inst.op == spirv::OP_SELECTION_MERGE && oi == 1)
                    || (inst.op == spirv::OP_LOOP_MERGE && oi == 2)
                    || (inst.op == spirv::OP_PHI && oi % 2 == 1);
                if !is_lit {
                    *op = resolve(*op, remap);
                }
            }
        }
    }
}
