//! Non-recursive single- and multi-block function inlining pass on SPIR-V IR.
use crate::ir::{Block, Func, Inst, Module};
use crate::spirv;
use std::collections::{BTreeMap, BTreeSet};

const MAX_INLINE_INSTS: usize = 160;
const MAX_INLINE_BLOCKS: usize = 24;
const MAX_CALL_SITES_SINGLE: usize = 16;
const MAX_CALL_SITES_MULTI: usize = 8;
const MAX_INLINE_GROWTH: usize = 900;

/// Inline small non-recursive helper functions (including multi-block CFGs) into callers.
pub fn inline_functions(module: &mut Module) -> bool {
    let call_graph = build_call_graph(module);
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
            if cnt == 0 || module.entry_points.iter().any(|ep| ep.func_id == f.id) {
                return false;
            }
            if is_recursive(f.id, &call_graph) {
                return false;
            }
            let max_sites = if f.blocks.len() == 1 { MAX_CALL_SITES_SINGLE } else { MAX_CALL_SITES_MULTI };
            cnt <= max_sites && is_inlinable(f)
        })
        .map(|f| (f.id, f.clone()))
        .collect();
    if callees.is_empty() {
        return false;
    }
    let mut changed = false;
    let funcs = std::mem::take(&mut module.functions);
    let mut out = Vec::with_capacity(funcs.len());
    for mut f in funcs {
        if inline_into_func(&mut f, &callees, module) {
            changed = true;
        }
        out.push(f);
    }
    module.functions = out;
    changed
}

fn build_call_graph(module: &Module) -> BTreeMap<u32, BTreeSet<u32>> {
    let mut g: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for f in &module.functions {
        let entry = g.entry(f.id).or_default();
        for b in &f.blocks {
            for inst in &b.insts {
                if inst.op == spirv::OP_FUNCTION_CALL {
                    if let Some(&callee) = inst.ops.first() {
                        entry.insert(callee);
                    }
                }
            }
        }
    }
    g
}

fn is_recursive(root: u32, graph: &BTreeMap<u32, BTreeSet<u32>>) -> bool {
    let mut vis = BTreeSet::new();
    let mut stack = Vec::new();
    if let Some(cs) = graph.get(&root) {
        stack.extend(cs.iter().copied());
    }
    while let Some(cur) = stack.pop() {
        if cur == root {
            return true;
        }
        if vis.insert(cur) {
            if let Some(cs) = graph.get(&cur) {
                stack.extend(cs.iter().copied());
            }
        }
    }
    false
}

fn is_inlinable(f: &Func) -> bool {
    if f.blocks.is_empty() || f.blocks.len() > MAX_INLINE_BLOCKS {
        return false;
    }
    let mut total = 0usize;
    let mut returns = 0usize;
    for b in &f.blocks {
        for inst in &b.insts {
            total += 1;
            if matches!(inst.op, spirv::OP_RETURN | spirv::OP_RETURN_VALUE) {
                returns += 1;
            }
            if inst.op == spirv::OP_KILL {
                return false;
            }
        }
    }
    returns >= 1 && total <= MAX_INLINE_INSTS && !returns_from_inside(f)
}

/// A loop or switch can only be left through its own end, so a return inside of one can't become a jump.
fn returns_from_inside(f: &Func) -> bool {
    let cfg = crate::opt_mem2reg::Cfg::build(f);
    let is_above = |above: usize, mut b: usize| loop {
        if above == b {
            return true;
        }
        match cfg.idom[b] {
            Some(next) if next != b => b = next,
            _ => return false,
        }
    };
    let ends = f.blocks.iter().enumerate().filter_map(|(head, b)| {
        let is_switch = b.insts.last().is_some_and(|i| i.op == spirv::OP_SWITCH);
        let is_merge = |i: &&Inst| i.op == spirv::OP_LOOP_MERGE || (is_switch && i.op == spirv::OP_SELECTION_MERGE);
        let merge = b.insts.iter().find(is_merge)?;
        Some((head, *cfg.id_to_idx.get(&merge.ops[0])?))
    });
    let loops: Vec<(usize, usize)> = ends.collect();
    let returns = |b: &Block| b.insts.last().is_some_and(|i| matches!(i.op, spirv::OP_RETURN | spirv::OP_RETURN_VALUE));
    let mut found = f.blocks.iter().enumerate().filter(|(i, b)| returns(b) && cfg.idom[*i].is_some());
    found.any(|(i, _)| loops.iter().any(|&(head, end)| is_above(head, i) && !is_above(end, i)))
}

fn inline_into_func(caller: &mut Func, callees: &BTreeMap<u32, Func>, module: &mut Module) -> bool {
    let mut growth = 0usize;
    let mut changed = false;
    let mut local_vars: Vec<Inst> = Vec::new();
    let mut label_remap: BTreeMap<u32, u32> = BTreeMap::new();
    let mut value_remap: BTreeMap<u32, u32> = BTreeMap::new();

    let mut bi = 0usize;
    while bi < caller.blocks.len() && growth < MAX_INLINE_GROWTH {
        let mut call_pos = None;
        for (ii, inst) in caller.blocks[bi].insts.iter().enumerate() {
            if inst.op == spirv::OP_FUNCTION_CALL {
                if let Some(&fid) = inst.ops.first() {
                    if callees.contains_key(&fid) && fid != caller.id {
                        call_pos = Some((ii, fid));
                        break;
                    }
                }
            }
        }
        let Some((ii, fid)) = call_pos else {
            bi += 1;
            continue;
        };
        let callee = &callees[&fid];
        let call_inst = caller.blocks[bi].insts[ii].clone();
        let resolved_args: Vec<u32> = call_inst.ops[1..].iter().map(|&a| resolve(a, &value_remap)).collect();

        if callee.blocks.len() == 1 {
            let (body, ret_id) = clone_single_block(callee, &resolved_args, module);
            growth += body.len();
            let mut non_vars = Vec::with_capacity(body.len());
            for ins in body {
                if ins.op == spirv::OP_VARIABLE {
                    local_vars.push(ins);
                } else {
                    non_vars.push(ins);
                }
            }
            caller.blocks[bi].insts.splice(ii..=ii, non_vars);
            if call_inst.id != 0 && ret_id != 0 {
                value_remap.insert(call_inst.id, ret_id);
            }
            changed = true;
            continue;
        }

        // Multi-block inline: split caller block [ii] into pre_block -> callee_entry .. -> cont_block.
        let old_bid = caller.blocks[bi].id;
        let cont_bid = module.alloc_id();
        let tail = caller.blocks[bi].insts.split_off(ii + 1);
        caller.blocks[bi].insts.pop(); // remove OpFunctionCall
        let (callee_blocks, hoisted, ret_val) =
            clone_multi_block(callee, &resolved_args, cont_bid, call_inst.ty, module);
        growth += callee_blocks.iter().map(|b| b.insts.len()).sum::<usize>();
        let callee_entry_bid = callee_blocks[0].id;
        local_vars.extend(hoisted);
        let jump = &mut caller.blocks[bi].insts;
        if returns_early(callee) {
            // A switch with one way in: the only thing that nested blocks may leave from any depth.
            let end = callee_blocks.last().filter(|_| has_bridge(callee, call_inst.ty, module)).map_or(cont_bid, |b| b.id);
            let zero = module.const_u32(0);
            jump.push(Inst { op: spirv::OP_SELECTION_MERGE, ty: 0, id: 0, ops: vec![end, 0] });
            jump.push(Inst { op: spirv::OP_SWITCH, ty: 0, id: 0, ops: vec![zero, callee_entry_bid] });
        } else {
            jump.push(Inst { op: spirv::OP_BRANCH, ty: 0, id: 0, ops: vec![callee_entry_bid] });
        }

        let mut cont_insts = Vec::with_capacity(tail.len() + 1);
        if call_inst.id != 0 && ret_val != 0 {
            value_remap.insert(call_inst.id, ret_val);
        }
        cont_insts.extend(tail);
        let cont_block = Block { id: cont_bid, insts: cont_insts };

        // Any OpPhi in another block that referenced `old_bid` now comes from `cont_bid`.
        label_remap.insert(old_bid, cont_bid);
        let insert_at = bi + 1;
        let mut new_seq = callee_blocks;
        new_seq.push(cont_block);
        let cont_idx = insert_at + new_seq.len() - 1;
        caller.blocks.splice(insert_at..insert_at, new_seq);
        changed = true;
        bi = cont_idx;
    }

    if !local_vars.is_empty() && !caller.blocks.is_empty() {
        let entry = &mut caller.blocks[0].insts;
        let mut pos = 0;
        while pos < entry.len() && entry[pos].op == spirv::OP_VARIABLE {
            pos += 1;
        }
        let tail = entry.split_off(pos);
        entry.append(&mut local_vars);
        entry.extend(tail);
    }
    if !value_remap.is_empty() || !label_remap.is_empty() {
        apply_remaps(caller, &value_remap, &label_remap);
    }
    changed
}

/// Not only at the end, where nothing is nested.
fn returns_early(f: &Func) -> bool {
    let is_return = |i: &Inst| matches!(i.op, spirv::OP_RETURN | spirv::OP_RETURN_VALUE);
    f.blocks.iter().filter(|b| b.insts.last().is_some_and(is_return)).count() > 1
}

/// Whether `clone_multi_block` ends with a block that loads the returned value.
fn has_bridge(callee: &Func, ret: u32, module: &mut Module) -> bool {
    callee.ret_ty != module.ty_void() && ret != 0 && returns_early(callee)
}

fn clone_single_block(callee: &Func, args: &[u32], module: &mut Module) -> (Vec<Inst>, u32) {
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    for (i, &(pid, _)) in callee.params.iter().enumerate() {
        if let Some(&arg_id) = args.get(i) {
            map.insert(pid, arg_id);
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
        let new_ops = remap_inst_ops(inst, &map);
        body.push(Inst { op: inst.op, ty: inst.ty, id: new_id, ops: new_ops });
    }
    (body, ret_id)
}

fn clone_multi_block(
    callee: &Func,
    args: &[u32],
    cont_bid: u32,
    call_ret_ty: u32,
    module: &mut Module,
) -> (Vec<Block>, Vec<Inst>, u32) {
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    for (i, &(pid, _)) in callee.params.iter().enumerate() {
        if let Some(&arg_id) = args.get(i) {
            map.insert(pid, arg_id);
        }
    }
    // Pre-allocate all new block IDs and SSA result IDs so forward edges and phis remap cleanly.
    for b in &callee.blocks {
        let nb = module.alloc_id();
        map.insert(b.id, nb);
        for inst in &b.insts {
            if inst.id != 0 {
                let nid = module.alloc_id();
                map.insert(inst.id, nid);
            }
        }
    }
    let is_void = callee.ret_ty == module.ty_void();
    let mut ret_count = 0usize;
    let mut single_ret_val = 0u32;
    for b in &callee.blocks {
        for inst in &b.insts {
            if matches!(inst.op, spirv::OP_RETURN | spirv::OP_RETURN_VALUE) {
                ret_count += 1;
                if inst.op == spirv::OP_RETURN_VALUE {
                    single_ret_val = map.get(&inst.ops[0]).copied().unwrap_or(inst.ops[0]);
                }
            }
        }
    }
    let mut hoisted = Vec::new();
    let use_ret_var = !is_void && ret_count > 1 && call_ret_ty != 0;
    let callee_cfg = crate::opt_mem2reg::Cfg::build(callee);
    let mut callee_reach = vec![false; callee.blocks.len()];
    for &ri in &callee_cfg.rpo {
        callee_reach[ri] = true;
    }
    let ret_var = if use_ret_var {
        let ptr_ty = module.ty_ptr(spirv::SC_FUNCTION, call_ret_ty);
        let vid = module.alloc_id();
        hoisted.push(Inst { op: spirv::OP_VARIABLE, ty: ptr_ty, id: vid, ops: vec![spirv::SC_FUNCTION] });
        vid
    } else {
        0
    };

    let mut out_blocks = Vec::with_capacity(callee.blocks.len());
    for (bi, b) in callee.blocks.iter().enumerate() {
        let nb_id = map[&b.id];
        let mut insts = Vec::with_capacity(b.insts.len());
        for inst in &b.insts {
            if inst.op == spirv::OP_VARIABLE {
                let nid = map[&inst.id];
                hoisted.push(Inst { op: inst.op, ty: inst.ty, id: nid, ops: inst.ops.clone() });
                continue;
            }
            if matches!(inst.op, spirv::OP_RETURN | spirv::OP_RETURN_VALUE) && !callee_reach[bi] {
                insts.push(Inst { op: spirv::OP_UNREACHABLE, ty: 0, id: 0, ops: Vec::new() });
                continue;
            }
            if inst.op == spirv::OP_RETURN {
                insts.push(Inst { op: spirv::OP_BRANCH, ty: 0, id: 0, ops: vec![cont_bid] });
                continue;
            }
            if inst.op == spirv::OP_RETURN_VALUE {
                if use_ret_var {
                    let rv = map.get(&inst.ops[0]).copied().unwrap_or(inst.ops[0]);
                    insts.push(Inst { op: spirv::OP_STORE, ty: 0, id: 0, ops: vec![ret_var, rv] });
                }
                insts.push(Inst { op: spirv::OP_BRANCH, ty: 0, id: 0, ops: vec![cont_bid] });
                continue;
            }
            let nid = if inst.id != 0 { map[&inst.id] } else { 0 };
            let nops = remap_inst_ops(inst, &map);
            insts.push(Inst { op: inst.op, ty: inst.ty, id: nid, ops: nops });
        }
        out_blocks.push(Block { id: nb_id, insts });
    }
    let ret_val = if is_void {
        0
    } else if use_ret_var {
        let load_id = module.alloc_id();
        // Push the load into a synthetic exit block only reachable via `cont_bid`.
        let bridge_id = module.alloc_id();
        for b in &mut out_blocks {
            if let Some(last) = b.insts.last_mut() {
                if last.op == spirv::OP_BRANCH && last.ops[0] == cont_bid {
                    last.ops[0] = bridge_id;
                }
            }
        }
        out_blocks.push(Block {
            id: bridge_id,
            insts: vec![
                Inst { op: spirv::OP_LOAD, ty: call_ret_ty, id: load_id, ops: vec![ret_var] },
                Inst { op: spirv::OP_BRANCH, ty: 0, id: 0, ops: vec![cont_bid] },
            ],
        });
        load_id
    } else {
        single_ret_val
    };
    (out_blocks, hoisted, ret_val)
}

fn remap_inst_ops(inst: &Inst, map: &BTreeMap<u32, u32>) -> Vec<u32> {
    let mut new_ops = Vec::with_capacity(inst.ops.len());
    for (oi, &op) in inst.ops.iter().enumerate() {
        let is_lit = (inst.op == spirv::OP_COMPOSITE_EXTRACT && oi >= 1)
            || (inst.op == spirv::OP_COMPOSITE_INSERT && oi >= 2)
            || (inst.op == spirv::OP_VECTOR_SHUFFLE && oi >= 2)
            || (inst.op == spirv::OP_VARIABLE && oi == 0)
            || (inst.op == spirv::OP_EXT_INST && oi == 1)
            || (inst.op == spirv::OP_SELECTION_MERGE && oi == 1)
            || (inst.op == spirv::OP_LOOP_MERGE && oi == 2)
            || (inst.op == spirv::OP_SWITCH && oi >= 2 && oi % 2 == 0)
            || (inst.op == spirv::OP_LOAD && oi >= 1)
            || (inst.op == spirv::OP_STORE && oi >= 2)
            || (inst.op == spirv::OP_ARRAY_LENGTH && oi == 1);
        if is_lit {
            new_ops.push(op);
        } else {
            new_ops.push(map.get(&op).copied().unwrap_or(op));
        }
    }
    new_ops
}

fn resolve(mut id: u32, remap: &BTreeMap<u32, u32>) -> u32 {
    for _ in 0..32 {
        match remap.get(&id) {
            Some(&n) if n != id => id = n,
            _ => break,
        }
    }
    id
}

fn apply_remaps(func: &mut Func, val_remap: &BTreeMap<u32, u32>, lbl_remap: &BTreeMap<u32, u32>) {
    for b in &mut func.blocks {
        for inst in &mut b.insts {
            if inst.op == spirv::OP_PHI {
                let mut k = 0usize;
                while k + 1 < inst.ops.len() {
                    inst.ops[k] = resolve(inst.ops[k], val_remap);
                    inst.ops[k + 1] = resolve(inst.ops[k + 1], lbl_remap);
                    k += 2;
                }
                continue;
            }
            for (oi, op) in inst.ops.iter_mut().enumerate() {
                let is_lit = (inst.op == spirv::OP_COMPOSITE_EXTRACT && oi >= 1)
                    || (inst.op == spirv::OP_COMPOSITE_INSERT && oi >= 2)
                    || (inst.op == spirv::OP_VECTOR_SHUFFLE && oi >= 2)
                    || (inst.op == spirv::OP_EXT_INST && oi == 1)
                    || (inst.op == spirv::OP_SELECTION_MERGE && oi == 1)
                    || (inst.op == spirv::OP_LOOP_MERGE && oi == 2)
                    || (inst.op == spirv::OP_VARIABLE && oi == 0)
                    || (inst.op == spirv::OP_SWITCH && oi >= 2 && oi % 2 == 0)
                    || (inst.op == spirv::OP_LOAD && oi >= 1)
                    || (inst.op == spirv::OP_STORE && oi >= 2)
                    || (inst.op == spirv::OP_ARRAY_LENGTH && oi == 1);
                if !is_lit {
                    *op = resolve(*op, val_remap);
                }
            }
        }
    }
}
