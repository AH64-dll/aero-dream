//! Dominator tree computation and SSA `mem2reg` promotion of non-escaping `Function` locals.
use crate::ir::{Block, Func, Inst, Module};
use crate::spirv;
use std::collections::{BTreeMap, BTreeSet};

/// Reverse-postorder CFG plus immediate dominators and dominance frontiers.
pub struct Cfg {
    pub succs: Vec<Vec<usize>>,
    pub rpo: Vec<usize>,
    pub idom: Vec<Option<usize>>,
    pub dom_frontier: Vec<Vec<usize>>,
    pub id_to_idx: BTreeMap<u32, usize>,
}

impl Cfg {
    /// Build CFG, compute Cooper-Harvey-Kennedy immediate dominators, and dominance frontiers.
    pub fn build(func: &Func) -> Self {
        let n = func.blocks.len();
        let mut id_to_idx = BTreeMap::new();
        for (i, b) in func.blocks.iter().enumerate() {
            id_to_idx.insert(b.id, i);
        }
        let mut succs = vec![Vec::new(); n];
        let mut preds = vec![Vec::new(); n];
        for (i, b) in func.blocks.iter().enumerate() {
            for s in block_successors(b, &id_to_idx) {
                if !succs[i].contains(&s) {
                    succs[i].push(s);
                }
                if !preds[s].contains(&i) {
                    preds[s].push(i);
                }
            }
        }
        let mut visited = vec![false; n];
        let mut post = Vec::with_capacity(n);
        if n > 0 {
            dfs_post(0, &succs, &mut visited, &mut post);
        }
        post.reverse();
        let rpo = post;
        let mut rpo_pos = vec![usize::MAX; n];
        for (pos, &b) in rpo.iter().enumerate() {
            rpo_pos[b] = pos;
        }
        let mut idom = vec![None; n];
        if n > 0 {
            idom[0] = Some(0);
        }
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &rpo {
                if b == 0 {
                    continue;
                }
                let mut new_idom: Option<usize> = None;
                for &p in &preds[b] {
                    if idom[p].is_none() {
                        continue;
                    }
                    new_idom = match new_idom {
                        None => Some(p),
                        Some(cur) => Some(intersect(cur, p, &idom, &rpo_pos)),
                    };
                }
                if new_idom.is_some() && idom[b] != new_idom {
                    idom[b] = new_idom;
                    changed = true;
                }
            }
        }
        let mut dom_frontier = vec![Vec::new(); n];
        for b in 0..n {
            if preds[b].len() < 2 || idom[b].is_none() {
                continue;
            }
            for &p in &preds[b] {
                let mut runner = p;
                while Some(runner) != idom[b] && idom[runner].is_some() {
                    if !dom_frontier[runner].contains(&b) {
                        dom_frontier[runner].push(b);
                    }
                    let next = idom[runner].unwrap();
                    if next == runner {
                        break;
                    }
                    runner = next;
                }
            }
        }
        Self { succs, rpo, idom, dom_frontier, id_to_idx }
    }

    pub fn dom_children(&self) -> Vec<Vec<usize>> {
        let mut children = vec![Vec::new(); self.idom.len()];
        for (b, &p) in self.idom.iter().enumerate() {
            if b == 0 {
                continue;
            }
            if let Some(parent) = p {
                children[parent].push(b);
            }
        }
        children
    }
}

fn intersect(mut a: usize, mut b: usize, idom: &[Option<usize>], rpo_pos: &[usize]) -> usize {
    let mut guard = 0usize;
    while a != b && guard < idom.len() * 4 {
        guard += 1;
        while rpo_pos[a] > rpo_pos[b] {
            match idom[a] {
                Some(p) if p != a => a = p,
                _ => break,
            }
        }
        while rpo_pos[b] > rpo_pos[a] {
            match idom[b] {
                Some(p) if p != b => b = p,
                _ => break,
            }
        }
        if rpo_pos[a] == rpo_pos[b] && a != b {
            break;
        }
    }
    a
}

fn dfs_post(u: usize, succs: &[Vec<usize>], vis: &mut [bool], out: &mut Vec<usize>) {
    let mut stack: Vec<(usize, usize)> = vec![(u, 0)];
    vis[u] = true;
    while let Some((node, next_i)) = stack.pop() {
        if next_i < succs[node].len() {
            stack.push((node, next_i + 1));
            let s = succs[node][next_i];
            if !vis[s] {
                vis[s] = true;
                stack.push((s, 0));
            }
        } else {
            out.push(node);
        }
    }
}

/// Extract successor block indices from a basic block's terminator.
pub fn block_successors(b: &Block, id_to_idx: &BTreeMap<u32, usize>) -> Vec<usize> {
    let Some(term) = b.insts.last() else { return Vec::new() };
    let mut out = Vec::new();
    match term.op {
        spirv::OP_BRANCH => {
            if let Some(&i) = id_to_idx.get(&term.ops[0]) {
                out.push(i);
            }
        }
        spirv::OP_BRANCH_CONDITIONAL => {
            if let Some(&t) = id_to_idx.get(&term.ops[1]) {
                out.push(t);
            }
            if let Some(&f) = id_to_idx.get(&term.ops[2]) {
                out.push(f);
            }
        }
        spirv::OP_SWITCH => {
            if let Some(&d) = id_to_idx.get(&term.ops[1]) {
                out.push(d);
            }
            let mut k = 2usize;
            while k + 1 < term.ops.len() {
                if let Some(&t) = id_to_idx.get(&term.ops[k + 1]) {
                    out.push(t);
                }
                k += 2;
            }
        }
        _ => {}
    }
    out
}

/// Promote non-escaping scalar/vector/matrix `Function` variables to SSA with `OpPhi`.
pub fn promote_mem2reg(func: &mut Func, module: &mut Module) -> bool {
    if func.blocks.is_empty() {
        return false;
    }
    let mut candidates: BTreeMap<u32, u32> = BTreeMap::new();
    for inst in &func.blocks[0].insts {
        if inst.op == spirv::OP_VARIABLE && inst.ops.first() == Some(&spirv::SC_FUNCTION) {
            if let Some(pointee) = module.type_of_ptr_pointee(inst.ty) {
                let promotable = matches!(
                    module.type_by_id.get(&pointee),
                    Some(
                        crate::ir::TypeDef::Bool
                            | crate::ir::TypeDef::Int { .. }
                            | crate::ir::TypeDef::Float { .. }
                            | crate::ir::TypeDef::Vector { .. }
                            | crate::ir::TypeDef::Matrix { .. }
                            | crate::ir::TypeDef::Pointer {
                                storage: spirv::SC_PHYSICAL_STORAGE_BUFFER,
                                ..
                            }
                    )
                );
                if promotable {
                    candidates.insert(inst.id, pointee);
                }
            }
        }
    }
    if candidates.is_empty() {
        return false;
    }
    // Disqualify any variable whose pointer is used outside plain `OpLoad`/`OpStore` value.
    let mut escaped = BTreeSet::new();
    let mut def_blocks: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (bi, b) in func.blocks.iter().enumerate() {
        for inst in &b.insts {
            if inst.op == spirv::OP_VARIABLE {
                continue;
            }
            if inst.op == spirv::OP_LOAD && inst.ops.len() == 1 {
                continue;
            }
            if inst.op == spirv::OP_STORE && inst.ops.len() == 2 {
                let ptr = inst.ops[0];
                let val = inst.ops[1];
                if candidates.contains_key(&val) {
                    escaped.insert(val);
                }
                if candidates.contains_key(&ptr) {
                    def_blocks.entry(ptr).or_default().push(bi);
                }
                continue;
            }
            for (oi, &op) in inst.ops.iter().enumerate() {
                if !crate::opt::is_lit_operand(inst.op, oi) && candidates.contains_key(&op) {
                    escaped.insert(op);
                }
            }
        }
    }
    for e in escaped {
        candidates.remove(&e);
    }
    if candidates.is_empty() {
        return false;
    }
    let cfg = Cfg::build(func);
    // Track inserted phis: (block_idx, var_id) -> phi_result_id.
    let mut phi_var: BTreeMap<u32, u32> = BTreeMap::new();
    let mut phi_at: BTreeMap<(usize, u32), u32> = BTreeMap::new();
    for (&var_id, &val_ty) in &candidates {
        let mut has_phi = BTreeSet::new();
        let mut work: Vec<usize> = def_blocks.get(&var_id).cloned().unwrap_or_default();
        let mut in_work: BTreeSet<usize> = work.iter().copied().collect();
        while let Some(b) = work.pop() {
            for &df in &cfg.dom_frontier[b] {
                if df == 0 || cfg.idom[df].is_none() || has_phi.contains(&df) {
                    continue;
                }
                has_phi.insert(df);
                let pid = module.alloc_id();
                phi_var.insert(pid, var_id);
                phi_at.insert((df, var_id), pid);
                func.blocks[df].insts.insert(0, Inst { op: spirv::OP_PHI, ty: val_ty, id: pid, ops: Vec::new() });
                if in_work.insert(df) {
                    work.push(df);
                }
            }
        }
    }
    let children = cfg.dom_children();
    let mut stacks: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &var_id in candidates.keys() {
        stacks.insert(var_id, Vec::new());
    }
    let mut rewrites: BTreeMap<u32, u32> = BTreeMap::new();
    let mut null_ptrs: BTreeMap<u32, u32> = BTreeMap::new();
    let mut remove_vars: BTreeSet<u32> = candidates.keys().copied().collect();
    rename_block(
        0,
        func,
        module,
        &cfg,
        &children,
        &candidates,
        &phi_var,
        &mut stacks,
        &mut rewrites,
        &mut null_ptrs,
    );
    // Apply rewrites across all instructions and drop promoted OpVariable/OpLoad/OpStore.
    for (bi, b) in func.blocks.iter_mut().enumerate() {
        let mut kept = Vec::with_capacity(b.insts.len());
        for mut inst in b.insts.drain(..) {
            if bi == 0 && inst.op == spirv::OP_VARIABLE && remove_vars.contains(&inst.id) {
                continue;
            }
            if inst.op == spirv::OP_LOAD && inst.ops.len() == 1 && candidates.contains_key(&inst.ops[0]) {
                continue;
            }
            if inst.op == spirv::OP_STORE && inst.ops.len() == 2 && candidates.contains_key(&inst.ops[0]) {
                continue;
            }
            if inst.op == spirv::OP_PHI {
                let mut k = 0usize;
                while k < inst.ops.len() {
                    inst.ops[k] = resolve_rewrite(inst.ops[k], &rewrites);
                    k += 2;
                }
            } else {
                for (oi, op) in inst.ops.iter_mut().enumerate() {
                    if !crate::opt::is_lit_operand(inst.op, oi) {
                        *op = resolve_rewrite(*op, &rewrites);
                    }
                }
            }
            kept.push(inst);
        }
        b.insts = kept;
    }
    if !null_ptrs.is_empty() {
        let u64_ty = module.ty_int(64, false);
        let zero = module.const_scalar_bits(u64_ty, 0, true);
        let pos = func.blocks[0]
            .insts
            .iter()
            .take_while(|i| i.op == spirv::OP_VARIABLE)
            .count();
        for (i, (&ptr_ty, &nid)) in null_ptrs.iter().enumerate() {
            func.blocks[0].insts.insert(
                pos + i,
                Inst { op: spirv::OP_CONVERT_U_TO_PTR, ty: ptr_ty, id: nid, ops: vec![zero] },
            );
        }
    }
    let _ = remove_vars.clear();
    true
}

fn resolve_rewrite(mut id: u32, map: &BTreeMap<u32, u32>) -> u32 {
    let mut guard = 0;
    while let Some(&next) = map.get(&id) {
        if next == id || guard > 64 {
            break;
        }
        id = next;
        guard += 1;
    }
    id
}

fn null_value(ty: u32, module: &mut Module, null_ptrs: &mut BTreeMap<u32, u32>) -> u32 {
    if matches!(
        module.type_by_id.get(&ty),
        Some(crate::ir::TypeDef::Pointer { storage: spirv::SC_PHYSICAL_STORAGE_BUFFER, .. })
    ) {
        *null_ptrs.entry(ty).or_insert_with(|| module.alloc_id())
    } else {
        module.const_null(ty)
    }
}

#[allow(clippy::too_many_arguments)]
fn rename_block(
    bi: usize,
    func: &mut Func,
    module: &mut Module,
    cfg: &Cfg,
    children: &[Vec<usize>],
    candidates: &BTreeMap<u32, u32>,
    phi_var: &BTreeMap<u32, u32>,
    stacks: &mut BTreeMap<u32, Vec<u32>>,
    rewrites: &mut BTreeMap<u32, u32>,
    null_ptrs: &mut BTreeMap<u32, u32>,
) {
    let mut pushed: Vec<u32> = Vec::new();
    for inst in &func.blocks[bi].insts {
        if inst.op == spirv::OP_PHI {
            if let Some(&v) = phi_var.get(&inst.id) {
                stacks.get_mut(&v).unwrap().push(inst.id);
                pushed.push(v);
            }
        } else if inst.op == spirv::OP_STORE && inst.ops.len() == 2 {
            let ptr = inst.ops[0];
            if candidates.contains_key(&ptr) {
                let val = resolve_rewrite(inst.ops[1], rewrites);
                stacks.get_mut(&ptr).unwrap().push(val);
                pushed.push(ptr);
            }
        } else if inst.op == spirv::OP_LOAD && inst.ops.len() == 1 {
            let ptr = inst.ops[0];
            if let Some(&ty) = candidates.get(&ptr) {
                let cur = match stacks.get(&ptr).and_then(|s| s.last().copied()) {
                    Some(v) => v,
                    None => null_value(ty, module, null_ptrs),
                };
                rewrites.insert(inst.id, cur);
            }
        }
    }
    let pred_id = func.blocks[bi].id;
    for &s in &cfg.succs[bi] {
        for inst in &mut func.blocks[s].insts {
            if inst.op != spirv::OP_PHI {
                break;
            }
            if let Some(&v) = phi_var.get(&inst.id) {
                let val = match stacks.get(&v).and_then(|st| st.last().copied()) {
                    Some(x) => x,
                    None => {
                        let ty = candidates[&v];
                        null_value(ty, module, null_ptrs)
                    }
                };
                inst.ops.push(val);
                inst.ops.push(pred_id);
            }
        }
    }
    for &child in &children[bi] {
        rename_block(child, func, module, cfg, children, candidates, phi_var, stacks, rewrites, null_ptrs);
    }
    for v in pushed.into_iter().rev() {
        stacks.get_mut(&v).unwrap().pop();
    }
}
