//! Binary SPIR-V 1.6 encoder emitting sections in strict logical layout order.
use crate::ir::{ConstDef, Module, TypeDef};
use crate::spirv;

/// Encode an IR `Module` into a little-endian SPIR-V 1.6 word stream.
pub fn encode(m: &Module, debug_info: bool) -> Vec<u32> {
    let mut w = Vec::with_capacity(512);
    w.push(spirv::MAGIC);
    w.push(spirv::VERSION_1_6);
    w.push(spirv::GENERATOR_AERO);
    w.push(m.next_id);
    w.push(0);

    for &cap in &m.capabilities {
        emit(&mut w, spirv::OP_CAPABILITY, &[cap]);
    }
    for ext in &m.extensions {
        emit_str_op(&mut w, spirv::OP_EXTENSION, &[], ext, &[]);
    }
    emit_str_op(&mut w, spirv::OP_EXT_INST_IMPORT, &[m.glsl_ext_id], "GLSL.std.450", &[]);
    emit(&mut w, spirv::OP_MEMORY_MODEL, &[m.addr_model, m.mem_model]);

    for ep in &m.entry_points {
        let mut head = vec![ep.exec_model, ep.func_id];
        let mut iface = ep.interface.clone();
        for g in &m.globals {
            if !iface.contains(&g.id) {
                iface.push(g.id);
            }
        }
        let mut words = Vec::with_capacity(head.len() + ep.name.len() / 4 + 2 + iface.len());
        words.append(&mut head);
        push_str(&mut words, &ep.name);
        words.extend_from_slice(&iface);
        emit(&mut w, spirv::OP_ENTRY_POINT, &words);
    }

    for em in &m.exec_modes {
        let op = if em.is_id { spirv::OP_EXECUTION_MODE_ID } else { spirv::OP_EXECUTION_MODE };
        let mut ops = vec![em.func_id, em.mode];
        ops.extend_from_slice(&em.args);
        emit(&mut w, op, &ops);
    }

    let live_ids = collect_live_ids(m);
    if debug_info {
        for (id, s) in &m.strings {
            emit_str_op(&mut w, spirv::OP_STRING, &[*id], s, &[]);
        }
        if let Some((lang, ver, file_id)) = m.source_info {
            if file_id != 0 {
                emit(&mut w, spirv::OP_SOURCE, &[lang, ver, file_id]);
            } else {
                emit(&mut w, spirv::OP_SOURCE, &[lang, ver]);
            }
        }
        for (id, name) in &m.names {
            if live_ids.contains(id) {
                emit_str_op(&mut w, spirv::OP_NAME, &[*id], name, &[]);
            }
        }
        for (sid, idx, name) in &m.member_names {
            if live_ids.contains(sid) {
                emit_str_op(&mut w, spirv::OP_MEMBER_NAME, &[*sid, *idx], name, &[]);
            }
        }
    }

    for d in &m.decorations {
        if live_ids.contains(&d.target) {
            let mut ops = vec![d.target, d.dec];
            ops.extend_from_slice(&d.args);
            emit(&mut w, spirv::OP_DECORATE, &ops);
        }
    }
    for md in &m.member_decorations {
        if live_ids.contains(&md.struct_id) {
            let mut ops = vec![md.struct_id, md.member, md.dec];
            ops.extend_from_slice(&md.args);
            emit(&mut w, spirv::OP_MEMBER_DECORATE, &ops);
        }
    }

    for &(ptr_id, sc) in &m.forward_ptrs {
        emit(&mut w, spirv::OP_TYPE_FORWARD_POINTER, &[ptr_id, sc]);
    }
    emit_types_consts_globals(&mut w, m);

    for f in &m.functions {
        emit(&mut w, spirv::OP_FUNCTION, &[f.ret_ty, f.id, 0, f.func_ty]);
        for &(pid, pty) in &f.params {
            emit(&mut w, spirv::OP_FUNCTION_PARAMETER, &[pty, pid]);
        }
        let order = rpo_block_order(&f.blocks);
        for bi in order {
            let b = &f.blocks[bi];
            emit(&mut w, spirv::OP_LABEL, &[b.id]);
            for inst in &b.insts {
                let mut ops = Vec::with_capacity(2 + inst.ops.len());
                if inst.ty != 0 {
                    ops.push(inst.ty);
                }
                if inst.id != 0 {
                    ops.push(inst.id);
                }
                ops.extend_from_slice(&inst.ops);
                emit(&mut w, inst.op, &ops);
            }
        }
        emit(&mut w, spirv::OP_FUNCTION_END, &[]);
    }
    w
}

/// Emit types, constants, and globals respecting dependency order (structs can reference
/// forward pointers or constants; arrays reference length constants).
fn emit_types_consts_globals(w: &mut Vec<u32>, m: &Module) {
    let mut t_idx = std::collections::BTreeMap::new();
    for (i, (id, _)) in m.types.iter().enumerate() {
        t_idx.insert(*id, i);
    }
    let mut c_idx = std::collections::BTreeMap::new();
    for (i, (id, _)) in m.consts.iter().enumerate() {
        c_idx.insert(*id, i);
    }
    let mut state = vec![0u8; m.next_id as usize]; // 0=unvisited, 1=visiting, 2=done
    for &(ptr_id, _) in &m.forward_ptrs {
        if (ptr_id as usize) < state.len() {
            state[ptr_id as usize] = 2;
        }
    }
    let mut deps_buf = Vec::new();
    let mut order: Vec<(bool, usize)> = Vec::with_capacity(m.types.len() + m.consts.len());
    for &(id, _) in &m.types {
        topo_visit(id, &m.types, &m.consts, &t_idx, &c_idx, &mut state, &mut order, &mut deps_buf);
    }
    for &(id, _) in &m.consts {
        topo_visit(id, &m.types, &m.consts, &t_idx, &c_idx, &mut state, &mut order, &mut deps_buf);
    }
    let fwd_set: std::collections::BTreeSet<u32> = m.forward_ptrs.iter().map(|&(p, _)| p).collect();
    let mut deferred_consts = Vec::new();
    let mut is_deferred = vec![false; m.next_id as usize];
    for (is_type, idx) in order {
        if is_type {
            let (id, def) = &m.types[idx];
            emit_type(w, *id, def);
        } else {
            let (id, def) = &m.consts[idx];
            if const_needs_fwd(def, &fwd_set, &is_deferred) {
                if (*id as usize) < is_deferred.len() {
                    is_deferred[*id as usize] = true;
                }
                deferred_consts.push(idx);
            } else {
                emit_const(w, *id, def);
            }
        }
    }
    for &(ptr_id, _) in &m.forward_ptrs {
        if let Some(&i) = t_idx.get(&ptr_id) {
            let (id, def) = &m.types[i];
            emit_type(w, *id, def);
        }
    }
    for idx in deferred_consts {
        let (id, def) = &m.consts[idx];
        emit_const(w, *id, def);
    }
    for g in &m.globals {
        match g.init {
            Some(init) => emit(w, spirv::OP_VARIABLE, &[g.ptr_ty, g.id, g.storage, init]),
            None => emit(w, spirv::OP_VARIABLE, &[g.ptr_ty, g.id, g.storage]),
        }
    }
}

fn const_needs_fwd(
    def: &ConstDef,
    fwd: &std::collections::BTreeSet<u32>,
    deferred: &[bool],
) -> bool {
    let hit = |id: u32| fwd.contains(&id) || deferred.get(id as usize).copied().unwrap_or(false);
    match def {
        ConstDef::Bool { ty, .. }
        | ConstDef::Scalar { ty, .. }
        | ConstDef::Null { ty }
        | ConstDef::SpecBool { ty, .. }
        | ConstDef::SpecScalar { ty, .. } => hit(*ty),
        ConstDef::Composite { ty, elems } | ConstDef::SpecComposite { ty, elems } => {
            hit(*ty) || elems.iter().any(|&e| hit(e))
        }
        ConstDef::SpecOp { ty, args, .. } => hit(*ty) || args.iter().any(|&a| hit(a)),
    }
}

#[allow(clippy::too_many_arguments)]
fn topo_visit(
    id: u32,
    types: &[(u32, TypeDef)],
    consts: &[(u32, ConstDef)],
    t_idx: &std::collections::BTreeMap<u32, usize>,
    c_idx: &std::collections::BTreeMap<u32, usize>,
    state: &mut [u8],
    order: &mut Vec<(bool, usize)>,
    _tmp: &mut Vec<u32>,
) {
    let mut stack: Vec<(u32, bool)> = vec![(id, false)];
    while let Some((cur, expanded)) = stack.pop() {
        let Some(&st) = state.get(cur as usize) else { continue };
        if cur == 0 || (expanded && st == 2) || (!expanded && st != 0) {
            continue;
        }
        if expanded {
            state[cur as usize] = 2;
            if let Some(&i) = t_idx.get(&cur) {
                order.push((true, i));
            } else if let Some(&i) = c_idx.get(&cur) {
                order.push((false, i));
            }
            continue;
        }
        state[cur as usize] = 1;
        stack.push((cur, true));
        if let Some(&i) = t_idx.get(&cur) {
            match &types[i].1 {
                TypeDef::Vector { elem, .. } | TypeDef::RuntimeArray { elem, .. } => {
                    stack.push((*elem, false));
                }
                TypeDef::Matrix { col_ty, .. } => stack.push((*col_ty, false)),
                TypeDef::Image { sampled_ty, .. } => stack.push((*sampled_ty, false)),
                TypeDef::SampledImage { image_ty } => stack.push((*image_ty, false)),
                TypeDef::Array { elem, len_id, .. } => {
                    stack.push((*len_id, false));
                    stack.push((*elem, false));
                }
                TypeDef::Struct { members, .. } => {
                    for &m in members.iter().rev() {
                        stack.push((m, false));
                    }
                }
                TypeDef::Pointer { pointee, .. } => stack.push((*pointee, false)),
                TypeDef::Function { ret, params } => {
                    for &p in params.iter().rev() {
                        stack.push((p, false));
                    }
                    stack.push((*ret, false));
                }
                _ => {}
            }
        } else if let Some(&i) = c_idx.get(&cur) {
            match &consts[i].1 {
                ConstDef::Bool { ty, .. }
                | ConstDef::Scalar { ty, .. }
                | ConstDef::Null { ty }
                | ConstDef::SpecBool { ty, .. }
                | ConstDef::SpecScalar { ty, .. } => stack.push((*ty, false)),
                ConstDef::Composite { ty, elems } | ConstDef::SpecComposite { ty, elems } => {
                    for &e in elems.iter().rev() {
                        stack.push((e, false));
                    }
                    stack.push((*ty, false));
                }
                ConstDef::SpecOp { ty, args, .. } => {
                    for &a in args.iter().rev() {
                        stack.push((a, false));
                    }
                    stack.push((*ty, false));
                }
            }
        }
    }
}

fn emit_type(w: &mut Vec<u32>, id: u32, def: &TypeDef) {
    match def {
        TypeDef::Void => emit(w, spirv::OP_TYPE_VOID, &[id]),
        TypeDef::Bool => emit(w, spirv::OP_TYPE_BOOL, &[id]),
        TypeDef::Int { width, signed } => {
            emit(w, spirv::OP_TYPE_INT, &[id, *width, if *signed { 1 } else { 0 }]);
        }
        TypeDef::Float { width } => emit(w, spirv::OP_TYPE_FLOAT, &[id, *width]),
        TypeDef::Vector { elem, count } => emit(w, spirv::OP_TYPE_VECTOR, &[id, *elem, *count]),
        TypeDef::Matrix { col_ty, cols } => emit(w, spirv::OP_TYPE_MATRIX, &[id, *col_ty, *cols]),
        TypeDef::Image { sampled_ty, dim, depth, arrayed, ms, sampled, format } => {
            emit(w, spirv::OP_TYPE_IMAGE, &[id, *sampled_ty, *dim, *depth, *arrayed, *ms, *sampled, *format]);
        }
        TypeDef::Sampler => emit(w, spirv::OP_TYPE_SAMPLER, &[id]),
        TypeDef::SampledImage { image_ty } => emit(w, spirv::OP_TYPE_SAMPLED_IMAGE, &[id, *image_ty]),
        TypeDef::Array { elem, len_id, .. } => emit(w, spirv::OP_TYPE_ARRAY, &[id, *elem, *len_id]),
        TypeDef::RuntimeArray { elem, .. } => emit(w, spirv::OP_TYPE_RUNTIME_ARRAY, &[id, *elem]),
        TypeDef::Struct { members, .. } => {
            let mut ops = Vec::with_capacity(1 + members.len());
            ops.push(id);
            ops.extend_from_slice(members);
            emit(w, spirv::OP_TYPE_STRUCT, &ops);
        }
        TypeDef::Pointer { storage, pointee } => {
            emit(w, spirv::OP_TYPE_POINTER, &[id, *storage, *pointee]);
        }
        TypeDef::Function { ret, params } => {
            let mut ops = Vec::with_capacity(2 + params.len());
            ops.push(id);
            ops.push(*ret);
            ops.extend_from_slice(params);
            emit(w, spirv::OP_TYPE_FUNCTION, &ops);
        }
        TypeDef::AccelStruct => emit(w, spirv::OP_TYPE_ACCELERATION_STRUCTURE_KHR, &[id]),
        TypeDef::RayQuery => emit(w, spirv::OP_TYPE_RAY_QUERY_KHR, &[id]),
    }
}

fn emit_const(w: &mut Vec<u32>, id: u32, def: &ConstDef) {
    match def {
        ConstDef::Bool { ty, val: true } => emit(w, spirv::OP_CONSTANT_TRUE, &[*ty, id]),
        ConstDef::Bool { ty, val: false } => emit(w, spirv::OP_CONSTANT_FALSE, &[*ty, id]),
        ConstDef::Scalar { ty, lo, hi, wide } => {
            if *wide {
                emit(w, spirv::OP_CONSTANT, &[*ty, id, *lo, *hi]);
            } else {
                emit(w, spirv::OP_CONSTANT, &[*ty, id, *lo]);
            }
        }
        ConstDef::Composite { ty, elems } => {
            let mut ops = Vec::with_capacity(2 + elems.len());
            ops.push(*ty);
            ops.push(id);
            ops.extend_from_slice(elems);
            emit(w, spirv::OP_CONSTANT_COMPOSITE, &ops);
        }
        ConstDef::SpecComposite { ty, elems } => {
            let mut ops = Vec::with_capacity(2 + elems.len());
            ops.push(*ty);
            ops.push(id);
            ops.extend_from_slice(elems);
            emit(w, spirv::OP_SPEC_CONSTANT_COMPOSITE, &ops);
        }
        ConstDef::Null { ty } => emit(w, spirv::OP_CONSTANT_NULL, &[*ty, id]),
        ConstDef::SpecBool { ty, val: true, .. } => emit(w, spirv::OP_SPEC_CONSTANT_TRUE, &[*ty, id]),
        ConstDef::SpecBool { ty, val: false, .. } => emit(w, spirv::OP_SPEC_CONSTANT_FALSE, &[*ty, id]),
        ConstDef::SpecScalar { ty, lo, hi, wide, .. } => {
            if *wide {
                emit(w, spirv::OP_SPEC_CONSTANT, &[*ty, id, *lo, *hi]);
            } else {
                emit(w, spirv::OP_SPEC_CONSTANT, &[*ty, id, *lo]);
            }
        }
        ConstDef::SpecOp { ty, op, args } => {
            let mut ops = Vec::with_capacity(3 + args.len());
            ops.push(*ty);
            ops.push(id);
            ops.push(*op);
            ops.extend_from_slice(args);
            emit(w, spirv::OP_SPEC_CONSTANT_OP, &ops);
        }
    }
}

fn emit(w: &mut Vec<u32>, op: u16, ops: &[u32]) {
    let word_count = (1 + ops.len()) as u32;
    w.push((word_count << 16) | (op as u32));
    w.extend_from_slice(ops);
}

fn emit_str_op(w: &mut Vec<u32>, op: u16, prefix: &[u32], s: &str, suffix: &[u32]) {
    let mut ops = Vec::with_capacity(prefix.len() + s.len() / 4 + 2 + suffix.len());
    ops.extend_from_slice(prefix);
    push_str(&mut ops, s);
    ops.extend_from_slice(suffix);
    emit(w, op, &ops);
}

fn push_str(out: &mut Vec<u32>, s: &str) {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i <= bytes.len() {
        let mut word = 0u32;
        for b in 0..4 {
            let ch = if i + b < bytes.len() { bytes[i + b] as u32 } else { 0u32 };
            word |= ch << (b * 8);
        }
        out.push(word);
        if i + 4 > bytes.len() {
            break;
        }
        i += 4;
    }
}

fn collect_live_ids(m: &Module) -> std::collections::BTreeSet<u32> {
    let mut ids = std::collections::BTreeSet::new();
    ids.insert(m.glsl_ext_id);
    for (id, _) in &m.strings {
        ids.insert(*id);
    }
    for &(ptr_id, _) in &m.forward_ptrs {
        ids.insert(ptr_id);
    }
    for (id, _) in &m.types {
        ids.insert(*id);
    }
    for (id, _) in &m.consts {
        ids.insert(*id);
    }
    for g in &m.globals {
        ids.insert(g.id);
    }
    for f in &m.functions {
        ids.insert(f.id);
        for &(pid, _) in &f.params {
            ids.insert(pid);
        }
        for b in &f.blocks {
            ids.insert(b.id);
            for inst in &b.insts {
                if inst.id != 0 {
                    ids.insert(inst.id);
                }
            }
        }
    }
    ids
}

fn rpo_block_order(blocks: &[crate::ir::Block]) -> Vec<usize> {
    let n = blocks.len();
    if n <= 1 {
        return (0..n).collect();
    }
    let mut id_to_idx = std::collections::BTreeMap::new();
    for (i, b) in blocks.iter().enumerate() {
        id_to_idx.insert(b.id, i);
    }
    let mut vis = vec![false; n];
    let mut post = Vec::with_capacity(n);
    let mut stack: Vec<(usize, Vec<usize>, usize)> = Vec::new();
    let succs_of = |bi: usize| -> Vec<usize> {
        let mut s = Vec::new();
        if let Some(term) = blocks[bi].insts.last() {
            match term.op {
                spirv::OP_BRANCH => {
                    if let Some(&t) = id_to_idx.get(&term.ops[0]) { s.push(t); }
                }
                spirv::OP_BRANCH_CONDITIONAL => {
                    if let Some(&t) = id_to_idx.get(&term.ops[1]) { s.push(t); }
                    if let Some(&f) = id_to_idx.get(&term.ops[2]) { s.push(f); }
                }
                spirv::OP_SWITCH => {
                    if let Some(&d) = id_to_idx.get(&term.ops[1]) { s.push(d); }
                    let mut k = 2;
                    while k + 1 < term.ops.len() {
                        if let Some(&t) = id_to_idx.get(&term.ops[k + 1]) { s.push(t); }
                        k += 2;
                    }
                }
                _ => {}
            }
        }
        s
    };
    vis[0] = true;
    stack.push((0, succs_of(0), 0));
    while let Some((node, succs, next)) = stack.pop() {
        if next < succs.len() {
            let s = succs[next];
            stack.push((node, succs, next + 1));
            if !vis[s] {
                vis[s] = true;
                stack.push((s, succs_of(s), 0));
            }
        } else {
            post.push(node);
        }
    }
    post.reverse();
    for i in 0..n {
        if !vis[i] {
            post.push(i);
        }
    }
    post
}
