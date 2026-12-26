//! Unrolling of small constant-trip-count structured loops without breaks or barriers.
use crate::ir::{Block, ConstDef, Func, Inst, Module, TypeDef};
use crate::opt_mem2reg::{block_successors, Cfg};
use crate::spirv;
use std::collections::{BTreeMap, BTreeSet};

const MAX_TRIP_COUNT: usize = 8;
const MAX_UNROLLED_INSTS: usize = 128;
const LOOP_CTRL_DONT_UNROLL: u32 = 0x2;

struct LoopPlan {
    header: usize,
    check: usize,
    merge: usize,
    cont: usize,
    body_entry: usize,
    pre_id: u32,
    body_blocks: Vec<usize>,
    trips: usize,
}

/// Unroll one eligible top-level constant-trip loop per pass (fixpoint repeats in `opt.rs`).
pub fn unroll_loops(func: &mut Func, module: &mut Module) -> bool {
    if func.blocks.len() < 3 {
        return false;
    }
    let cfg = Cfg::build(func);
    let const_i32 = collect_const_i32(module);
    let mut preds = vec![Vec::new(); func.blocks.len()];
    for (i, s) in cfg.succs.iter().enumerate() {
        for &t in s {
            preds[t].push(i);
        }
    }
    let loops: Vec<(usize, usize)> = func
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let lm = b.insts.iter().find(|ins| ins.op == spirv::OP_LOOP_MERGE)?;
            Some((i, *cfg.id_to_idx.get(&lm.ops[0])?))
        })
        .collect();
    for hi in 0..func.blocks.len() {
        if cfg.idom[hi].is_none() {
            continue;
        }
        // Unrolling loops nested inside large outer loops inflates driver compile time.
        let nested = loops.iter().any(|&(oh, om)| oh != hi && dom_check(oh, hi, &cfg) && !dom_check(om, hi, &cfg));
        if nested {
            continue;
        }
        let Some(plan) = analyze_loop(hi, func, &cfg, &preds, &const_i32) else {
            continue;
        };
        apply_unroll(func, module, &plan);
        return true;
    }
    false
}

fn collect_const_i32(module: &Module) -> BTreeMap<u32, (u32, bool)> {
    let mut out = BTreeMap::new();
    for &(id, ref def) in &module.consts {
        if let ConstDef::Scalar { ty, lo, wide: false, .. } = def {
            if let Some(TypeDef::Int { width: 32, signed }) = module.type_by_id.get(ty) {
                out.insert(id, (*lo, *signed));
            }
        }
    }
    out
}

fn analyze_loop(
    hi: usize,
    func: &Func,
    cfg: &Cfg,
    preds: &[Vec<usize>],
    const_i32: &BTreeMap<u32, (u32, bool)>,
) -> Option<LoopPlan> {
    let hb = &func.blocks[hi];
    let len = hb.insts.len();
    if len < 2 {
        return None;
    }
    let lm = &hb.insts[len - 2];
    let hbr = &hb.insts[len - 1];
    if lm.op != spirv::OP_LOOP_MERGE || (lm.ops[2] & LOOP_CTRL_DONT_UNROLL) != 0 {
        return None;
    }
    let (merge_id, cont_id) = (lm.ops[0], lm.ops[1]);
    let (check, cond_id, body_id) = if hbr.op == spirv::OP_BRANCH_CONDITIONAL && hbr.ops[2] == merge_id {
        (hi, hbr.ops[0], hbr.ops[1])
    } else if hbr.op == spirv::OP_BRANCH {
        let &chk = cfg.id_to_idx.get(&hbr.ops[0])?;
        let cb = &func.blocks[chk];
        let cbr = cb.insts.last()?;
        if chk == hi || preds[chk].len() != 1 || preds[chk][0] != hi
            || cbr.op != spirv::OP_BRANCH_CONDITIONAL || cbr.ops[2] != merge_id
            || cb.insts[..cb.insts.len() - 1].iter().any(|i| {
                i.op == spirv::OP_PHI || i.op == spirv::OP_VARIABLE || !crate::opt::is_pure_op(i.op)
            })
        {
            return None;
        }
        (chk, cbr.ops[0], cbr.ops[1])
    } else {
        return None;
    };
    let check_id = func.blocks[check].id;
    if body_id == merge_id || body_id == hb.id || body_id == check_id || cont_id == hb.id {
        return None;
    }
    let (&merge, &cont, &body_entry) =
        (cfg.id_to_idx.get(&merge_id)?, cfg.id_to_idx.get(&cont_id)?, cfg.id_to_idx.get(&body_id)?);
    if preds[hi].len() != 2 || preds[merge].len() != 1 || preds[merge][0] != check {
        return None;
    }
    let pre_idx = if preds[hi][0] == cont { preds[hi][1] } else if preds[hi][1] == cont { preds[hi][0] } else { return None };
    let pre_id = func.blocks[pre_idx].id;

    let (mut in_loop, mut body_blocks, mut stack) = (BTreeSet::new(), Vec::new(), vec![body_entry]);
    while let Some(bi) = stack.pop() {
        if bi == hi || bi == check || bi == merge || !in_loop.insert(bi) { continue; }
        body_blocks.push(bi);
        for &s in &cfg.succs[bi] {
            if s == merge || (s == hi && bi != cont) { return None; }
            if s != hi && !in_loop.contains(&s) { stack.push(s); }
        }
    }
    let cont_term = func.blocks[cont].insts.last()?;
    if !in_loop.contains(&cont) || cont_term.op != spirv::OP_BRANCH || cont_term.ops[0] != hb.id {
        return None;
    }
    if preds[cont].len() != 1 {
        for &p in &preds[cont] {
            if (!in_loop.contains(&p) && p != hi)
                || func.blocks[p].insts.iter().any(|i| i.op == spirv::OP_SELECTION_MERGE && i.ops[0] != cont_id)
            {
                return None;
            }
        }
        if preds[cont].iter().any(|&p| p != hi && p != body_entry)
            && cont != body_entry
            && body_blocks.iter().any(|&bi| func.blocks[bi].insts.iter().any(|i| i.op == spirv::OP_SELECTION_MERGE))
        {
            return None;
        }
    }
    let (mut inst_count, mut loop_defs) = (0usize, BTreeSet::new());
    for &bi in &body_blocks {
        for inst in &func.blocks[bi].insts {
            if inst.id != 0 { loop_defs.insert(inst.id); }
            match inst.op {
                spirv::OP_LOOP_MERGE | spirv::OP_CONTROL_BARRIER | spirv::OP_MEMORY_BARRIER
                | spirv::OP_KILL | spirv::OP_DEMOTE_TO_HELPER_INVOCATION | spirv::OP_RETURN
                | spirv::OP_RETURN_VALUE | spirv::OP_UNREACHABLE | spirv::OP_FUNCTION_CALL
                | spirv::OP_VARIABLE => return None,
                spirv::OP_BRANCH | spirv::OP_SELECTION_MERGE => {}
                _ => inst_count += 1,
            }
        }
    }
    for inst in &hb.insts[..len - 2] {
        if inst.op == spirv::OP_PHI { continue; }
        if !crate::opt::is_pure_op(inst.op) || inst.op == spirv::OP_VARIABLE { return None; }
        if inst.id != 0 { loop_defs.insert(inst.id); }
    }
    if check != hi {
        for inst in &func.blocks[check].insts[..func.blocks[check].insts.len() - 1] {
            if inst.id != 0 { loop_defs.insert(inst.id); }
        }
    }
    for (bi, b) in func.blocks.iter().enumerate() {
        if bi == hi || bi == check || in_loop.contains(&bi) { continue; }
        for inst in &b.insts {
            for (oi, &op) in inst.ops.iter().enumerate() {
                if !crate::opt::is_lit_operand(inst.op, oi) && loop_defs.contains(&op) { return None; }
            }
        }
    }
    let trips = find_trip_count(hi, check, cond_id, cont, pre_id, func, cfg, &in_loop, const_i32)?;
    if trips > MAX_TRIP_COUNT || (trips > 0 && inst_count.saturating_mul(trips) > MAX_UNROLLED_INSTS) {
        return None;
    }
    body_blocks.sort_unstable();
    if let Some(pos) = body_blocks.iter().position(|&b| b == body_entry) {
        body_blocks.swap(0, pos);
    }
    if let Some(pos) = body_blocks.iter().position(|&b| b == cont) {
        let last = body_blocks.len() - 1;
        body_blocks.swap(last, pos);
    }
    Some(LoopPlan { header: hi, check, merge, cont, body_entry, pre_id, body_blocks, trips })
}

fn find_trip_count(
    hi: usize,
    check: usize,
    cond_id: u32,
    cont: usize,
    pre_id: u32,
    func: &Func,
    cfg: &Cfg,
    in_loop: &BTreeSet<usize>,
    const_i32: &BTreeMap<u32, (u32, bool)>,
) -> Option<usize> {
    let hb = &func.blocks[hi];
    let cb = &func.blocks[check];
    let cmp = cb.insts.iter().chain(hb.insts.iter()).find(|i| i.id == cond_id)?;
    if cmp.ops.len() != 2 {
        return None;
    }
    let (op, a, b) = (cmp.op, cmp.ops[0], cmp.ops[1]);
    let (iv_id, bound_bits, flipped) = if let Some(&(bv, _)) = const_i32.get(&b) {
        (a, bv, false)
    } else if let Some(&(bv, _)) = const_i32.get(&a) {
        (b, bv, true)
    } else {
        return None;
    };
    let iv_phi = hb.insts.iter().find(|i| i.op == spirv::OP_PHI && i.id == iv_id)?;
    if iv_phi.ops.len() != 4 {
        return None;
    }
    let cont_id = func.blocks[cont].id;
    let (init_id, next_id) = if iv_phi.ops[1] == pre_id && iv_phi.ops[3] == cont_id {
        (iv_phi.ops[0], iv_phi.ops[2])
    } else if iv_phi.ops[3] == pre_id && iv_phi.ops[1] == cont_id {
        (iv_phi.ops[2], iv_phi.ops[0])
    } else {
        return None;
    };
    let &(init_bits, _) = const_i32.get(&init_id)?;
    let (step_bi, step_inst) = find_def(func, in_loop, next_id)?;
    // Require step instruction to execute unconditionally before continue.
    if !dom_check(step_bi, cont, cfg) || step_inst.ops.len() != 2 {
        return None;
    }
    let delta: u32 = match step_inst.op {
        spirv::OP_I_ADD => {
            if step_inst.ops[0] == iv_id {
                const_i32.get(&step_inst.ops[1])?.0
            } else if step_inst.ops[1] == iv_id {
                const_i32.get(&step_inst.ops[0])?.0
            } else {
                return None;
            }
        }
        spirv::OP_I_SUB if step_inst.ops[0] == iv_id => {
            const_i32.get(&step_inst.ops[1])?.0.wrapping_neg()
        }
        _ => return None,
    };
    if delta == 0 {
        return None;
    }
    let mut cur = init_bits;
    for trips in 0..=MAX_TRIP_COUNT {
        let keep = eval_cmp(op, cur, bound_bits, flipped)?;
        if !keep {
            return Some(trips);
        }
        cur = cur.wrapping_add(delta);
    }
    None
}

fn eval_cmp(op: u16, iv: u32, bound: u32, flipped: bool) -> Option<bool> {
    let (a, b) = if flipped { (bound, iv) } else { (iv, bound) };
    Some(match op {
        spirv::OP_I_NOT_EQUAL => a != b,
        spirv::OP_I_EQUAL => a == b,
        spirv::OP_S_LESS_THAN => (a as i32) < (b as i32),
        spirv::OP_S_LESS_THAN_EQUAL => (a as i32) <= (b as i32),
        spirv::OP_S_GREATER_THAN => (a as i32) > (b as i32),
        spirv::OP_S_GREATER_THAN_EQUAL => (a as i32) >= (b as i32),
        spirv::OP_U_LESS_THAN => a < b,
        spirv::OP_U_LESS_THAN_EQUAL => a <= b,
        spirv::OP_U_GREATER_THAN => a > b,
        spirv::OP_U_GREATER_THAN_EQUAL => a >= b,
        _ => return None,
    })
}

fn find_def<'a>(func: &'a Func, in_loop: &BTreeSet<usize>, id: u32) -> Option<(usize, &'a Inst)> {
    for &bi in in_loop {
        if let Some(inst) = func.blocks[bi].insts.iter().find(|i| i.id == id) {
            return Some((bi, inst));
        }
    }
    None
}

fn dom_check(above: usize, mut b: usize, cfg: &Cfg) -> bool {
    for _ in 0..cfg.idom.len() {
        if b == above {
            return true;
        }
        match cfg.idom[b] {
            Some(p) if p != b => b = p,
            _ => return false,
        }
    }
    false
}

fn apply_unroll(func: &mut Func, module: &mut Module, plan: &LoopPlan) {
    let header_id = func.blocks[plan.header].id;
    let check_id = func.blocks[plan.check].id;
    let cont_id = func.blocks[plan.cont].id;
    let merge_id = func.blocks[plan.merge].id;
    let orig_header = func.blocks[plan.header].insts.clone();
    let h_len = orig_header.len();
    let header_phis: Vec<(u32, u32, u32)> = orig_header[..h_len - 2]
        .iter()
        .filter(|i| i.op == spirv::OP_PHI && i.ops.len() == 4)
        .map(|i| {
            if i.ops[1] == plan.pre_id {
                (i.id, i.ops[0], i.ops[2])
            } else {
                (i.id, i.ops[2], i.ops[0])
            }
        })
        .collect();
    let mut header_helpers: Vec<Inst> = orig_header[..h_len - 2]
        .iter()
        .filter(|i| i.op != spirv::OP_PHI)
        .cloned()
        .collect();
    if plan.check != plan.header {
        let chk = &func.blocks[plan.check].insts;
        header_helpers.extend(chk[..chk.len() - 1].iter().cloned());
    }

    let mut cur_phi: BTreeMap<u32, u32> = header_phis.iter().map(|&(id, init, _)| (id, init)).collect();
    let mut new_blocks: Vec<Block> = Vec::new();
    let mut prev_tail_id = header_id;
    let mut first_block_id = merge_id;
    let body_orig: Vec<Block> = plan.body_blocks.iter().map(|&bi| func.blocks[bi].clone()).collect();
    let body_ids: BTreeSet<u32> = body_orig.iter().map(|b| b.id).collect();
    let body_entry_id = func.blocks[plan.body_entry].id;

    for iter in 0..plan.trips {
        let mut val_map = cur_phi.clone();
        let mut lbl_map = BTreeMap::new();
        for b in &body_orig {
            let nb = module.alloc_id();
            lbl_map.insert(b.id, nb);
            for inst in &b.insts {
                if inst.id != 0 {
                    val_map.insert(inst.id, module.alloc_id());
                }
            }
        }
        let mut iter_helpers = Vec::with_capacity(header_helpers.len());
        for inst in &header_helpers {
            let nid = module.alloc_id();
            val_map.insert(inst.id, nid);
            let ops = remap_ops(inst, &val_map);
            iter_helpers.push(Inst { op: inst.op, ty: inst.ty, id: nid, ops });
        }
        let entry_bid = lbl_map[&body_entry_id];
        if iter == 0 {
            first_block_id = entry_bid;
        } else if let Some(prev) = new_blocks.last_mut() {
            if let Some(last) = prev.insts.last_mut() {
                last.ops[0] = entry_bid;
            }
        }
        let mut iter_lbl_phi = lbl_map.clone();
        iter_lbl_phi.insert(header_id, prev_tail_id);
        iter_lbl_phi.insert(check_id, prev_tail_id);
        for (idx, b) in body_orig.iter().enumerate() {
            let mut insts = Vec::with_capacity(b.insts.len() + iter_helpers.len());
            if idx == 0 {
                insts.extend(iter_helpers.iter().cloned());
            }
            for inst in &b.insts {
                let nid = if inst.id != 0 { val_map[&inst.id] } else { 0 };
                let ops = if inst.op == spirv::OP_PHI {
                    let mut o = Vec::with_capacity(inst.ops.len());
                    let mut k = 0;
                    while k + 1 < inst.ops.len() {
                        o.push(val_map.get(&inst.ops[k]).copied().unwrap_or(inst.ops[k]));
                        o.push(iter_lbl_phi.get(&inst.ops[k + 1]).copied().unwrap_or(inst.ops[k + 1]));
                        k += 2;
                    }
                    o
                } else if inst.op == spirv::OP_BRANCH && b.id == cont_id && inst.ops[0] == header_id {
                    vec![merge_id]
                } else {
                    inst.ops
                        .iter()
                        .enumerate()
                        .map(|(oi, &op)| {
                            if crate::opt::is_lit_operand(inst.op, oi) {
                                op
                            } else if body_ids.contains(&op) {
                                lbl_map[&op]
                            } else {
                                val_map.get(&op).copied().unwrap_or(op)
                            }
                        })
                        .collect()
                };
                insts.push(Inst { op: inst.op, ty: inst.ty, id: nid, ops });
            }
            new_blocks.push(Block { id: lbl_map[&b.id], insts });
        }
        let mut next_phi = BTreeMap::new();
        for &(pid, _, back) in &header_phis {
            let v = val_map.get(&back).copied().unwrap_or(back);
            next_phi.insert(pid, v);
        }
        cur_phi = next_phi;
        prev_tail_id = lbl_map[&cont_id];
    }

    // Rewrite header to jump directly to iteration 0 (or merge when trips == 0).
    func.blocks[plan.header].insts = vec![Inst {
        op: spirv::OP_BRANCH,
        ty: 0,
        id: 0,
        ops: vec![first_block_id],
    }];
    // Remap any merge OpPhi referencing header/check to the final unrolled block & value.
    for inst in &mut func.blocks[plan.merge].insts {
        if inst.op != spirv::OP_PHI {
            break;
        }
        let mut k = 0;
        while k + 1 < inst.ops.len() {
            if inst.ops[k + 1] == header_id || inst.ops[k + 1] == check_id {
                inst.ops[k] = cur_phi.get(&inst.ops[k]).copied().unwrap_or(inst.ops[k]);
                inst.ops[k + 1] = prev_tail_id;
            }
            k += 2;
        }
    }
    // Remap any remaining uses of header phis outside the loop (header dominated merge).
    let mut remove_set: BTreeSet<usize> = plan.body_blocks.iter().copied().collect();
    if plan.check != plan.header {
        remove_set.insert(plan.check);
    }
    let mut kept = Vec::with_capacity(func.blocks.len() + new_blocks.len());
    for (bi, mut b) in func.blocks.drain(..).enumerate() {
        if remove_set.contains(&bi) {
            continue;
        }
        if bi != plan.header {
            for inst in &mut b.insts {
                for (oi, op) in inst.ops.iter_mut().enumerate() {
                    if !crate::opt::is_lit_operand(inst.op, oi) {
                        if let Some(&r) = cur_phi.get(op) {
                            *op = r;
                        }
                    }
                }
            }
        }
        kept.push(b);
        if bi == plan.header {
            kept.extend(new_blocks.drain(..));
        }
    }
    func.blocks = kept;
    let _ = block_successors;
}

fn remap_ops(inst: &Inst, map: &BTreeMap<u32, u32>) -> Vec<u32> {
    inst.ops
        .iter()
        .enumerate()
        .map(|(oi, &op)| {
            if crate::opt::is_lit_operand(inst.op, oi) {
                op
            } else {
                map.get(&op).copied().unwrap_or(op)
            }
        })
        .collect()
}
