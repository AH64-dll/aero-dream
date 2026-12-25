//! Scalar and vector constant folding, algebraic identities, and dead branch elimination.
use crate::ir::{Block, ConstDef, Func, Inst, Module, TypeDef};
use crate::spirv;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
enum CVal {
    Bool(bool),
    Scalar32(u32),
    Vec32(Vec<u32>),
    VecBool(Vec<bool>),
}

/// Fold scalar and vector constants plus trivial algebraic identities inside `func`.
pub fn fold_constants(func: &mut Func, module: &mut Module) -> bool {
    let mut cvals = build_const_map(module);
    let mut repl: BTreeMap<u32, u32> = BTreeMap::new();
    let mut changed = false;
    for b in &func.blocks {
        for inst in &b.insts {
            if inst.id == 0 {
                continue;
            }
            if let Some(cid) = try_fold(inst, &cvals, &repl, module) {
                repl.insert(inst.id, cid);
                record_const(cid, module, &mut cvals);
                changed = true;
            } else if let Some(alias) = try_identity(inst, &cvals, &repl, module) {
                repl.insert(inst.id, alias);
                changed = true;
            }
        }
    }
    if !changed {
        return false;
    }
    for b in &mut func.blocks {
        b.insts.retain(|i| i.id == 0 || !repl.contains_key(&i.id));
        for inst in &mut b.insts {
            for (oi, op) in inst.ops.iter_mut().enumerate() {
                if !crate::opt::is_lit_operand(inst.op, oi) {
                    let mut cur = *op;
                    for _ in 0..16 {
                        match repl.get(&cur) {
                            Some(&n) if n != cur => cur = n,
                            _ => break,
                        }
                    }
                    *op = cur;
                }
            }
        }
    }
    true
}

/// Rewrite constant-condition branches and switches to unconditional `OpBranch`.
pub fn remove_dead_branches(func: &mut Func, module: &Module) -> bool {
    let cvals = build_const_map(module);
    let mut changed = false;
    let jumps = count_jumps(func);
    // Ways that are gone: from a block, to a block.
    let mut gone: Vec<(u32, u32)> = Vec::new();
    for b in &mut func.blocks {
        let len = b.insts.len();
        if len == 0 {
            continue;
        }
        let term = b.insts[len - 1].clone();
        let target = match term.op {
            spirv::OP_BRANCH_CONDITIONAL => {
                if let Some(CVal::Bool(cond)) = cvals.get(&term.ops[0]) {
                    Some(if *cond { term.ops[1] } else { term.ops[2] })
                } else {
                    None
                }
            }
            // A `break` that is nested may leave a switch, but not a plain block.
            spirv::OP_SWITCH if merge_of(b).is_some_and(|m| jumps.get(&m).is_none_or(|n| *n < 2)) => {
                if let Some(CVal::Scalar32(sel)) = cvals.get(&term.ops[0]) {
                    let mut tgt = term.ops[1];
                    let mut k = 2;
                    while k + 1 < term.ops.len() {
                        if term.ops[k] == *sel {
                            tgt = term.ops[k + 1];
                            break;
                        }
                        k += 2;
                    }
                    Some(tgt)
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(tgt) = target {
            let others: &[u32] = if term.op == spirv::OP_BRANCH_CONDITIONAL { &term.ops[1..3] } else { &term.ops[1..] };
            // For a switch some of these are its values. They could only be taken for a block with the same number that
            // this one doesn't lead to, and there is nothing to forget there.
            gone.extend(others.iter().filter(|&&id| id != tgt).map(|&id| (b.id, id)));
            b.insts[len - 1] = Inst { op: spirv::OP_BRANCH, ty: 0, id: 0, ops: vec![tgt] };
            // Strip preceding OpSelectionMerge (keep OpLoopMerge — valid before OpBranch).
            if len >= 2 && b.insts[len - 2].op == spirv::OP_SELECTION_MERGE {
                b.insts.remove(len - 2);
            }
            changed = true;
        }
    }
    // What came along those ways is forgotten.
    for (from, to) in gone {
        for b in func.blocks.iter_mut().filter(|b| b.id == to) {
            for phi in b.insts.iter_mut().take_while(|i| i.op == spirv::OP_PHI) {
                phi.ops = phi.ops.chunks(2).filter(|pair| pair[1] != from).flatten().copied().collect();
            }
        }
    }
    changed
}

/// How many jumps lead to each block.
fn count_jumps(func: &Func) -> BTreeMap<u32, u32> {
    let mut jumps = BTreeMap::new();
    let ids: std::collections::BTreeSet<u32> = func.blocks.iter().map(|b| b.id).collect();
    for b in &func.blocks {
        let Some(last) = b.insts.last() else { continue };
        for id in last.ops.iter().filter(|id| ids.contains(id)) {
            *jumps.entry(*id).or_insert(0) += 1;
        }
    }
    jumps
}

fn merge_of(b: &Block) -> Option<u32> {
    b.insts.iter().find(|i| i.op == spirv::OP_SELECTION_MERGE).map(|i| i.ops[0])
}

fn build_const_map(module: &Module) -> BTreeMap<u32, CVal> {
    let mut map: BTreeMap<u32, CVal> = BTreeMap::new();
    for &(id, ref def) in &module.consts {
        insert_const_def(id, def, module, &mut map);
    }
    map
}

fn record_const(id: u32, module: &Module, map: &mut BTreeMap<u32, CVal>) {
    if map.contains_key(&id) {
        return;
    }
    if let Some((_, def)) = module.consts.iter().rev().find(|(cid, _)| *cid == id) {
        insert_const_def(id, def, module, map);
    }
}

fn insert_const_def(id: u32, def: &ConstDef, module: &Module, map: &mut BTreeMap<u32, CVal>) {
    match def {
        ConstDef::Bool { val, .. } => {
            map.insert(id, CVal::Bool(*val));
        }
        ConstDef::Scalar { lo, wide: false, .. } => {
            map.insert(id, CVal::Scalar32(*lo));
        }
        ConstDef::Null { ty } => match module.type_by_id.get(ty) {
            Some(TypeDef::Bool) => {
                map.insert(id, CVal::Bool(false));
            }
            Some(TypeDef::Int { width: 32, .. } | TypeDef::Float { width: 32 }) => {
                map.insert(id, CVal::Scalar32(0));
            }
            Some(TypeDef::Vector { elem, count }) => match module.type_by_id.get(elem) {
                Some(TypeDef::Bool) => {
                    map.insert(id, CVal::VecBool(vec![false; *count as usize]));
                }
                Some(TypeDef::Int { width: 32, .. } | TypeDef::Float { width: 32 }) => {
                    map.insert(id, CVal::Vec32(vec![0; *count as usize]));
                }
                _ => {}
            },
            _ => {}
        },
        ConstDef::Composite { elems, .. } => {
            let mut svals = Vec::with_capacity(elems.len());
            let mut bvals = Vec::with_capacity(elems.len());
            for &e in elems {
                match map.get(&e) {
                    Some(CVal::Scalar32(v)) => svals.push(*v),
                    Some(CVal::Bool(b)) => bvals.push(*b),
                    _ => return,
                }
            }
            if svals.len() == elems.len() && !svals.is_empty() {
                map.insert(id, CVal::Vec32(svals));
            } else if bvals.len() == elems.len() && !bvals.is_empty() {
                map.insert(id, CVal::VecBool(bvals));
            }
        }
        _ => {}
    }
}

fn resolve_id(mut id: u32, repl: &BTreeMap<u32, u32>) -> u32 {
    for _ in 0..8 {
        match repl.get(&id) {
            Some(&n) if n != id => id = n,
            _ => break,
        }
    }
    id
}

fn try_fold(
    inst: &Inst,
    cvals: &BTreeMap<u32, CVal>,
    repl: &BTreeMap<u32, u32>,
    module: &mut Module,
) -> Option<u32> {
    let get = |idx: usize| -> Option<&CVal> {
        let id = resolve_id(*inst.ops.get(idx)?, repl);
        cvals.get(&id)
    };
    let ty_def = module.type_by_id.get(&inst.ty).cloned()?;
    let elem_ty = match &ty_def {
        TypeDef::Vector { elem, .. } => module.type_by_id.get(elem).cloned().zip(Some(*elem)),
        other => Some((other.clone(), inst.ty)),
    };
    match inst.op {
        spirv::OP_CONVERT_S_TO_F if inst.ops.len() == 1 && ty_def == (TypeDef::Float { width: 32 }) => {
            let CVal::Scalar32(x) = get(0)? else { return None };
            Some(module.const_f32((*x as i32) as f32))
        }
        spirv::OP_CONVERT_U_TO_F if inst.ops.len() == 1 && ty_def == (TypeDef::Float { width: 32 }) => {
            let CVal::Scalar32(x) = get(0)? else { return None };
            Some(module.const_f32(*x as f32))
        }
        spirv::OP_CONVERT_F_TO_S if inst.ops.len() == 1 && ty_def == (TypeDef::Int { width: 32, signed: true }) => {
            let CVal::Scalar32(x) = get(0)? else { return None };
            let f = f32::from_bits(*x);
            if !f.is_finite() || f < (i32::MIN as f32) || f >= 2147483648.0 { return None; }
            Some(module.const_i32(f as i32))
        }
        spirv::OP_CONVERT_F_TO_U if inst.ops.len() == 1 && ty_def == (TypeDef::Int { width: 32, signed: false }) => {
            let CVal::Scalar32(x) = get(0)? else { return None };
            let f = f32::from_bits(*x);
            if !f.is_finite() || f < 0.0 || f >= 4294967296.0 { return None; }
            Some(module.const_u32(f as u32))
        }
        spirv::OP_F_NEGATE if inst.ops.len() == 1 => {
            let (et_def, et_id) = elem_ty?;
            if et_def != (TypeDef::Float { width: 32 }) { return None; }
            match get(0)? {
                CVal::Scalar32(x) => Some(module.const_f32(-f32::from_bits(*x))),
                CVal::Vec32(xs) => {
                    let els: Vec<u32> = xs
                        .iter()
                        .map(|&x| module.const_scalar_bits(et_id, (-f32::from_bits(x)).to_bits() as u64, false))
                        .collect();
                    Some(module.const_composite(inst.ty, els))
                }
                _ => None,
            }
        }
        spirv::OP_COMPOSITE_CONSTRUCT => {
            if !matches!(ty_def, TypeDef::Vector { .. }) {
                return None;
            }
            let mut elems = Vec::with_capacity(inst.ops.len());
            for i in 0..inst.ops.len() {
                let id = resolve_id(inst.ops[i], repl);
                if !cvals.contains_key(&id) {
                    return None;
                }
                elems.push(id);
            }
            Some(module.const_composite(inst.ty, elems))
        }
        spirv::OP_COMPOSITE_EXTRACT if inst.ops.len() == 2 => {
            let idx = inst.ops[1] as usize;
            match get(0)? {
                CVal::Vec32(xs) => {
                    let v = *xs.get(idx)?;
                    Some(module.const_scalar_bits(inst.ty, v as u64, false))
                }
                CVal::VecBool(bs) => Some(module.const_bool(*bs.get(idx)?)),
                _ => None,
            }
        }
        spirv::OP_VECTOR_SHUFFLE if inst.ops.len() >= 3 => {
            let (CVal::Vec32(a), CVal::Vec32(b)) = (get(0)?, get(1)?) else { return None };
            let (et_def, et_id) = elem_ty?;
            if !matches!(et_def, TypeDef::Int { width: 32, .. } | TypeDef::Float { width: 32 }) {
                return None;
            }
            let alen = a.len();
            let mut out = Vec::with_capacity(inst.ops.len() - 2);
            for &k in &inst.ops[2..] {
                let ki = k as usize;
                let v = if ki < alen { *a.get(ki)? } else { *b.get(ki - alen)? };
                out.push(module.const_scalar_bits(et_id, v as u64, false));
            }
            Some(module.const_composite(inst.ty, out))
        }
        spirv::OP_I_ADD | spirv::OP_I_SUB | spirv::OP_I_MUL
        | spirv::OP_BITWISE_AND | spirv::OP_BITWISE_OR | spirv::OP_BITWISE_XOR
        | spirv::OP_SHIFT_LEFT_LOGICAL | spirv::OP_SHIFT_RIGHT_LOGICAL => {
            let (et_def, et_id) = elem_ty?;
            if !matches!(et_def, TypeDef::Int { width: 32, .. }) {
                return None;
            }
            let op_fn = |a: u32, b: u32| match inst.op {
                spirv::OP_I_ADD => a.wrapping_add(b),
                spirv::OP_I_SUB => a.wrapping_sub(b),
                spirv::OP_I_MUL => a.wrapping_mul(b),
                spirv::OP_BITWISE_AND => a & b,
                spirv::OP_BITWISE_OR => a | b,
                spirv::OP_BITWISE_XOR => a ^ b,
                spirv::OP_SHIFT_LEFT_LOGICAL => a.wrapping_shl(b),
                spirv::OP_SHIFT_RIGHT_LOGICAL => a.wrapping_shr(b),
                _ => unreachable!(),
            };
            match (get(0)?, get(1)?) {
                (CVal::Scalar32(a), CVal::Scalar32(b)) => {
                    Some(module.const_scalar_bits(inst.ty, op_fn(*a, *b) as u64, false))
                }
                (CVal::Vec32(a), CVal::Vec32(b)) if a.len() == b.len() => {
                    let els: Vec<u32> = a
                        .iter()
                        .zip(b)
                        .map(|(&x, &y)| module.const_scalar_bits(et_id, op_fn(x, y) as u64, false))
                        .collect();
                    Some(module.const_composite(inst.ty, els))
                }
                _ => None,
            }
        }
        spirv::OP_F_ADD | spirv::OP_F_SUB | spirv::OP_F_MUL | spirv::OP_F_DIV => {
            let (et_def, et_id) = elem_ty?;
            if et_def != (TypeDef::Float { width: 32 }) {
                return None;
            }
            let fop = |ab: u32, bb: u32| -> Option<f32> {
                let (a, b) = (f32::from_bits(ab), f32::from_bits(bb));
                let r = match inst.op {
                    spirv::OP_F_ADD => a + b,
                    spirv::OP_F_SUB => a - b,
                    spirv::OP_F_MUL => a * b,
                    spirv::OP_F_DIV if b != 0.0 => a / b,
                    _ => return None,
                };
                if r.is_nan() || r.is_infinite() { None } else { Some(r) }
            };
            match (get(0)?, get(1)?) {
                (CVal::Scalar32(a), CVal::Scalar32(b)) => Some(module.const_f32(fop(*a, *b)?)),
                (CVal::Vec32(a), CVal::Vec32(b)) if a.len() == b.len() => {
                    let mut els = Vec::with_capacity(a.len());
                    for (&x, &y) in a.iter().zip(b) {
                        els.push(module.const_scalar_bits(et_id, fop(x, y)?.to_bits() as u64, false));
                    }
                    Some(module.const_composite(inst.ty, els))
                }
                _ => None,
            }
        }
        spirv::OP_VECTOR_TIMES_SCALAR => {
            let (et_def, et_id) = elem_ty?;
            if et_def != (TypeDef::Float { width: 32 }) {
                return None;
            }
            let (CVal::Vec32(xs), CVal::Scalar32(sb)) = (get(0)?, get(1)?) else { return None };
            let s = f32::from_bits(*sb);
            let mut els = Vec::with_capacity(xs.len());
            for &xb in xs {
                let r = f32::from_bits(xb) * s;
                if r.is_nan() || r.is_infinite() {
                    return None;
                }
                els.push(module.const_scalar_bits(et_id, r.to_bits() as u64, false));
            }
            Some(module.const_composite(inst.ty, els))
        }
        spirv::OP_DOT => {
            if ty_def != (TypeDef::Float { width: 32 }) {
                return None;
            }
            let (CVal::Vec32(a), CVal::Vec32(b)) = (get(0)?, get(1)?) else { return None };
            let mut sum = 0.0f32;
            for (&x, &y) in a.iter().zip(b) {
                sum += f32::from_bits(x) * f32::from_bits(y);
            }
            if sum.is_nan() || sum.is_infinite() { None } else { Some(module.const_f32(sum)) }
        }
        spirv::OP_F_NEGATE => {
            let (et_def, et_id) = elem_ty?;
            if et_def != (TypeDef::Float { width: 32 }) {
                return None;
            }
            match get(0)? {
                CVal::Scalar32(a) => Some(module.const_f32(-f32::from_bits(*a))),
                CVal::Vec32(xs) => {
                    let els = xs
                        .iter()
                        .map(|&x| module.const_scalar_bits(et_id, (-f32::from_bits(x)).to_bits() as u64, false))
                        .collect();
                    Some(module.const_composite(inst.ty, els))
                }
                _ => None,
            }
        }
        spirv::OP_S_NEGATE => {
            let (et_def, et_id) = elem_ty?;
            if !matches!(et_def, TypeDef::Int { width: 32, .. }) {
                return None;
            }
            match get(0)? {
                CVal::Scalar32(a) => Some(module.const_scalar_bits(inst.ty, a.wrapping_neg() as u64, false)),
                CVal::Vec32(xs) => {
                    let els = xs
                        .iter()
                        .map(|&x| module.const_scalar_bits(et_id, x.wrapping_neg() as u64, false))
                        .collect();
                    Some(module.const_composite(inst.ty, els))
                }
                _ => None,
            }
        }
        spirv::OP_LOGICAL_NOT => Some(module.const_bool(!matches!(get(0)?, CVal::Bool(true)))),
        spirv::OP_SELECT => match get(0)? {
            CVal::Bool(b) => Some(resolve_id(if *b { inst.ops[1] } else { inst.ops[2] }, repl)),
            _ => None,
        },
        _ => None,
    }
}

fn try_identity(
    inst: &Inst,
    cvals: &BTreeMap<u32, CVal>,
    repl: &BTreeMap<u32, u32>,
    module: &Module,
) -> Option<u32> {
    if inst.ops.len() != 2 {
        return None;
    }
    let ty_ok = matches!(module.type_by_id.get(&inst.ty), Some(TypeDef::Int { width: 32, .. }));
    if !ty_ok {
        return None;
    }
    let a_id = resolve_id(inst.ops[0], repl);
    let b_id = resolve_id(inst.ops[1], repl);
    let ca = match cvals.get(&a_id) { Some(CVal::Scalar32(v)) => Some(*v), _ => None };
    let cb = match cvals.get(&b_id) { Some(CVal::Scalar32(v)) => Some(*v), _ => None };
    match inst.op {
        spirv::OP_I_ADD | spirv::OP_BITWISE_OR | spirv::OP_BITWISE_XOR => {
            if cb == Some(0) { Some(a_id) } else if ca == Some(0) { Some(b_id) } else { None }
        }
        spirv::OP_I_SUB => if cb == Some(0) { Some(a_id) } else { None },
        spirv::OP_I_MUL => {
            if cb == Some(1) { Some(a_id) } else if ca == Some(1) { Some(b_id) }
            else if cb == Some(0) { Some(b_id) } else if ca == Some(0) { Some(a_id) } else { None }
        }
        spirv::OP_BITWISE_AND => if cb == Some(0) { Some(b_id) } else if ca == Some(0) { Some(a_id) } else { None },
        spirv::OP_SHIFT_LEFT_LOGICAL | spirv::OP_SHIFT_RIGHT_LOGICAL => if cb == Some(0) { Some(a_id) } else { None },
        _ => None,
    }
}
