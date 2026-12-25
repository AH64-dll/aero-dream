//! Self-contained SPIR-V 1.6 validator checking layout, types, decorations, CFG, and dominance.
use crate::spirv;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
struct RawInst {
    op: u16,
    ops: Vec<u32>,
}

/// Validate a SPIR-V binary for structural, typing, decoration, CFG, and dominance invariants.
pub fn validate(words: &[u32]) -> Result<(), Vec<String>> {
    let mut errs = Vec::new();
    if words.len() < 5 {
        return Err(vec!["SPIR-V module shorter than 5-word header".into()]);
    }
    if words[0] != spirv::MAGIC {
        errs.push(format!("bad magic 0x{:08x}", words[0]));
    }
    let ver = words[1];
    if ver < 0x0001_0000 || ver > spirv::VERSION_1_6 {
        errs.push(format!("unsupported SPIR-V version 0x{ver:08x}"));
    }
    let bound = words[3];
    if bound == 0 {
        errs.push("header ID bound is 0".into());
    }
    if words[4] != 0 {
        errs.push("header schema word must be 0".into());
    }
    let mut insts = Vec::new();
    let mut i = 5usize;
    while i < words.len() {
        let head = words[i];
        let wc = (head >> 16) as usize;
        let op = (head & 0xffff) as u16;
        if wc == 0 || i + wc > words.len() {
            errs.push(format!("invalid instruction word count {wc} at word {i}"));
            break;
        }
        insts.push(RawInst { op, ops: words[i + 1..i + wc].to_vec() });
        i += wc;
    }
    if !errs.is_empty() {
        return Err(errs);
    }
    check_sections(&insts, &mut errs);
    let mut def_count: BTreeMap<u32, usize> = BTreeMap::new();
    let mut caps: BTreeSet<u32> = BTreeSet::new();
    let mut types: BTreeMap<u32, RawInst> = BTreeMap::new();
    let mut decs: Vec<(u32, u32)> = Vec::new();
    let mut member_decs: BTreeMap<(u32, u32), BTreeSet<u32>> = BTreeMap::new();
    let mut globals: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
    let mut has_mem_model = false;
    let mut has_entry = false;
    let mut phys_buf = false;
    let mut forward_ptrs: BTreeSet<u32> = BTreeSet::new();

    for inst in &insts {
        match inst.op {
            spirv::OP_CAPABILITY => {
                if let Some(&c) = inst.ops.first() {
                    caps.insert(c);
                }
            }
            spirv::OP_MEMORY_MODEL => {
                has_mem_model = true;
                if inst.ops.first() == Some(&spirv::ADDR_PHYSICAL_STORAGE_BUFFER_64) {
                    phys_buf = true;
                }
            }
            spirv::OP_ENTRY_POINT => has_entry = true,
            spirv::OP_TYPE_FORWARD_POINTER => {
                if let Some(&id) = inst.ops.first() {
                    forward_ptrs.insert(id);
                }
            }
            spirv::OP_DECORATE => {
                if inst.ops.len() >= 2 {
                    decs.push((inst.ops[0], inst.ops[1]));
                }
            }
            spirv::OP_MEMBER_DECORATE => {
                if inst.ops.len() >= 3 {
                    member_decs.entry((inst.ops[0], inst.ops[1])).or_default().insert(inst.ops[2]);
                }
            }
            spirv::OP_TYPE_VOID | spirv::OP_TYPE_BOOL | spirv::OP_TYPE_INT | spirv::OP_TYPE_FLOAT
            | spirv::OP_TYPE_VECTOR | spirv::OP_TYPE_MATRIX | spirv::OP_TYPE_IMAGE
            | spirv::OP_TYPE_SAMPLER | spirv::OP_TYPE_SAMPLED_IMAGE | spirv::OP_TYPE_ARRAY
            | spirv::OP_TYPE_RUNTIME_ARRAY | spirv::OP_TYPE_STRUCT | spirv::OP_TYPE_POINTER
            | spirv::OP_TYPE_FUNCTION | spirv::OP_TYPE_ACCELERATION_STRUCTURE_KHR
            | spirv::OP_TYPE_RAY_QUERY_KHR => {
                if let Some(&id) = inst.ops.first() {
                    if id == 0 || id >= bound {
                        errs.push(format!("type ID {id} out of bound {bound}"));
                    }
                    *def_count.entry(id).or_insert(0) += 1;
                    types.insert(id, inst.clone());
                }
            }
            spirv::OP_VARIABLE => {
                if inst.ops.len() >= 3 {
                    globals.entry(inst.ops[1]).or_insert((inst.ops[0], inst.ops[2]));
                }
            }
            _ => {}
        }
    }
    if !has_mem_model {
        errs.push("missing OpMemoryModel".into());
    }
    if !has_entry {
        errs.push("missing OpEntryPoint".into());
    }
    if !caps.contains(&spirv::CAP_SHADER) {
        errs.push("missing Shader capability".into());
    }
    if phys_buf && !caps.contains(&spirv::CAP_PHYSICAL_STORAGE_BUFFER_ADDR) {
        errs.push("PhysicalStorageBuffer64 requires PhysicalStorageBufferAddresses capability".into());
    }
    for (&id, &cnt) in &def_count {
        if cnt > 1 {
            errs.push(format!("duplicate type definition for ID %{id}"));
        }
    }
    check_layouts(&decs, &member_decs, &types, &globals, &mut errs);
    check_functions(&insts, bound, &types, &mut errs);
    let _ = forward_ptrs;
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

fn check_sections(insts: &[RawInst], errs: &mut Vec<String>) {
    let mut max_sec = 0u8;
    for inst in insts {
        let sec = match inst.op {
            spirv::OP_CAPABILITY => 1,
            spirv::OP_EXTENSION => 2,
            spirv::OP_EXT_INST_IMPORT => 3,
            spirv::OP_MEMORY_MODEL => 4,
            spirv::OP_ENTRY_POINT => 5,
            spirv::OP_EXECUTION_MODE | spirv::OP_EXECUTION_MODE_ID => 6,
            spirv::OP_STRING | spirv::OP_SOURCE => 7,
            spirv::OP_NAME | spirv::OP_MEMBER_NAME => 8,
            spirv::OP_DECORATE | spirv::OP_MEMBER_DECORATE => 9,
            spirv::OP_TYPE_FORWARD_POINTER
            | spirv::OP_TYPE_VOID | spirv::OP_TYPE_BOOL | spirv::OP_TYPE_INT
            | spirv::OP_TYPE_FLOAT | spirv::OP_TYPE_VECTOR | spirv::OP_TYPE_MATRIX
            | spirv::OP_TYPE_IMAGE | spirv::OP_TYPE_SAMPLER | spirv::OP_TYPE_SAMPLED_IMAGE
            | spirv::OP_TYPE_ARRAY | spirv::OP_TYPE_RUNTIME_ARRAY | spirv::OP_TYPE_STRUCT
            | spirv::OP_TYPE_POINTER | spirv::OP_TYPE_FUNCTION
            | spirv::OP_TYPE_ACCELERATION_STRUCTURE_KHR | spirv::OP_TYPE_RAY_QUERY_KHR
            | spirv::OP_CONSTANT_TRUE | spirv::OP_CONSTANT_FALSE | spirv::OP_CONSTANT
            | spirv::OP_CONSTANT_COMPOSITE | spirv::OP_CONSTANT_NULL
            | spirv::OP_SPEC_CONSTANT_TRUE | spirv::OP_SPEC_CONSTANT_FALSE
            | spirv::OP_SPEC_CONSTANT | spirv::OP_SPEC_CONSTANT_COMPOSITE
            | spirv::OP_SPEC_CONSTANT_OP => 10,
            spirv::OP_VARIABLE if max_sec <= 10 => 10,
            spirv::OP_FUNCTION => 11,
            _ if max_sec >= 11 => 11,
            _ => max_sec,
        };
        if sec < max_sec {
            errs.push(format!("opcode {} appears out of section order ({sec} after {max_sec})", inst.op));
        } else {
            max_sec = sec;
        }
    }
}

fn check_layouts(
    decs: &[(u32, u32)],
    member_decs: &BTreeMap<(u32, u32), BTreeSet<u32>>,
    types: &BTreeMap<u32, RawInst>,
    globals: &BTreeMap<u32, (u32, u32)>,
    errs: &mut Vec<String>,
) {
    let has_dec = |target: u32, d: u32| decs.iter().any(|&(t, k)| t == target && k == d);
    for (&gid, &(ptr_ty, sc)) in globals {
        if matches!(sc, spirv::SC_UNIFORM | spirv::SC_STORAGE_BUFFER | spirv::SC_UNIFORM_CONSTANT) {
            if !has_dec(gid, spirv::DEC_DESCRIPTOR_SET) || !has_dec(gid, spirv::DEC_BINDING) {
                errs.push(format!("descriptor variable %{gid} missing DescriptorSet or Binding"));
            }
        }
        if matches!(sc, spirv::SC_UNIFORM | spirv::SC_STORAGE_BUFFER | spirv::SC_PUSH_CONSTANT) {
            if let Some(p_inst) = types.get(&ptr_ty) {
                if let Some(&pointee) = p_inst.ops.get(2) {
                    let st_id = unwrap_array_type(pointee, types);
                    if let Some(st) = types.get(&st_id) {
                        if st.op == spirv::OP_TYPE_STRUCT {
                            if !has_dec(st_id, spirv::DEC_BLOCK) {
                                errs.push(format!("block struct %{st_id} missing Block decoration"));
                            }
                            for mi in 0..st.ops.len().saturating_sub(1) {
                                let ok = member_decs
                                    .get(&(st_id, mi as u32))
                                    .map(|s| s.contains(&spirv::DEC_OFFSET))
                                    .unwrap_or(false);
                                if !ok {
                                    errs.push(format!("block struct %{st_id} member {mi} missing Offset"));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for (tid, tinst) in types {
        if matches!(tinst.op, spirv::OP_TYPE_RUNTIME_ARRAY) && !has_dec(*tid, spirv::DEC_ARRAY_STRIDE) {
            // Runtime arrays of descriptors do not require ArrayStride.
            let is_opaque = tinst
                .ops
                .get(1)
                .and_then(|e| types.get(e))
                .map(|ei| {
                    matches!(
                        ei.op,
                        spirv::OP_TYPE_IMAGE
                            | spirv::OP_TYPE_SAMPLER
                            | spirv::OP_TYPE_SAMPLED_IMAGE
                            | spirv::OP_TYPE_ACCELERATION_STRUCTURE_KHR
                            | spirv::OP_TYPE_STRUCT
                    )
                })
                .unwrap_or(false);
            if !is_opaque {
                errs.push(format!("RuntimeArray %{tid} missing ArrayStride"));
            }
        }
    }
}

fn unwrap_array_type(mut id: u32, types: &BTreeMap<u32, RawInst>) -> u32 {
    for _ in 0..8 {
        if let Some(t) = types.get(&id) {
            if matches!(t.op, spirv::OP_TYPE_ARRAY | spirv::OP_TYPE_RUNTIME_ARRAY) {
                id = t.ops[1];
                continue;
            }
        }
        break;
    }
    id
}

fn check_functions(insts: &[RawInst], bound: u32, _types: &BTreeMap<u32, RawInst>, errs: &mut Vec<String>) {
    let mut global_defs: BTreeSet<u32> = BTreeSet::new();
    let mut idx = 0usize;
    while idx < insts.len() && insts[idx].op != spirv::OP_FUNCTION {
        let inst = &insts[idx];
        match inst.op {
            spirv::OP_EXT_INST_IMPORT | spirv::OP_STRING => {
                if let Some(&id) = inst.ops.first() {
                    global_defs.insert(id);
                }
            }
            spirv::OP_CONSTANT_TRUE | spirv::OP_CONSTANT_FALSE | spirv::OP_CONSTANT
            | spirv::OP_CONSTANT_COMPOSITE | spirv::OP_CONSTANT_NULL
            | spirv::OP_SPEC_CONSTANT_TRUE | spirv::OP_SPEC_CONSTANT_FALSE
            | spirv::OP_SPEC_CONSTANT | spirv::OP_SPEC_CONSTANT_COMPOSITE
            | spirv::OP_SPEC_CONSTANT_OP | spirv::OP_VARIABLE => {
                if let Some(&id) = inst.ops.get(1) {
                    global_defs.insert(id);
                }
            }
            spirv::OP_TYPE_VOID | spirv::OP_TYPE_BOOL | spirv::OP_TYPE_INT | spirv::OP_TYPE_FLOAT
            | spirv::OP_TYPE_VECTOR | spirv::OP_TYPE_MATRIX | spirv::OP_TYPE_IMAGE
            | spirv::OP_TYPE_SAMPLER | spirv::OP_TYPE_SAMPLED_IMAGE | spirv::OP_TYPE_ARRAY
            | spirv::OP_TYPE_RUNTIME_ARRAY | spirv::OP_TYPE_STRUCT | spirv::OP_TYPE_POINTER
            | spirv::OP_TYPE_FUNCTION | spirv::OP_TYPE_ACCELERATION_STRUCTURE_KHR
            | spirv::OP_TYPE_RAY_QUERY_KHR => {
                if let Some(&id) = inst.ops.first() {
                    global_defs.insert(id);
                }
            }
            _ => {}
        }
        idx += 1;
    }
    while idx < insts.len() {
        if insts[idx].op != spirv::OP_FUNCTION {
            idx += 1;
            continue;
        }
        let fid = insts[idx].ops.get(1).copied().unwrap_or(0);
        idx += 1;
        let mut params = BTreeSet::new();
        while idx < insts.len() && insts[idx].op == spirv::OP_FUNCTION_PARAMETER {
            if let Some(&pid) = insts[idx].ops.get(1) {
                params.insert(pid);
            }
            idx += 1;
        }
        let mut blocks: Vec<(u32, Vec<&RawInst>)> = Vec::new();
        while idx < insts.len() && insts[idx].op != spirv::OP_FUNCTION_END {
            if insts[idx].op == spirv::OP_LABEL {
                let lid = insts[idx].ops.first().copied().unwrap_or(0);
                blocks.push((lid, Vec::new()));
            } else if let Some(b) = blocks.last_mut() {
                b.1.push(&insts[idx]);
            } else {
                errs.push(format!("function %{fid} has instruction outside block"));
            }
            idx += 1;
        }
        if idx >= insts.len() {
            errs.push(format!("function %{fid} missing OpFunctionEnd"));
            break;
        }
        idx += 1;
        if blocks.is_empty() {
            errs.push(format!("function %{fid} has no blocks"));
            continue;
        }
        validate_cfg_and_dom(fid, &blocks, &global_defs, &params, bound, errs);
    }
}

fn validate_cfg_and_dom(
    fid: u32,
    blocks: &[(u32, Vec<&RawInst>)],
    global_defs: &BTreeSet<u32>,
    params: &BTreeSet<u32>,
    bound: u32,
    errs: &mut Vec<String>,
) {
    let mut id_to_bi = BTreeMap::new();
    for (bi, (lid, _)) in blocks.iter().enumerate() {
        id_to_bi.insert(*lid, bi);
    }
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); blocks.len()];
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); blocks.len()];
    for (bi, (lid, list)) in blocks.iter().enumerate() {
        let Some(last) = list.last() else {
            errs.push(format!("block %{lid} in func %{fid} is empty"));
            continue;
        };
        if !crate::ir::is_terminator(last.op) {
            errs.push(format!("block %{lid} in func %{fid} missing terminator (ends with op {})", last.op));
            continue;
        }
        let mut targets = Vec::new();
        match last.op {
            spirv::OP_BRANCH => targets.push(last.ops[0]),
            spirv::OP_BRANCH_CONDITIONAL => {
                targets.push(last.ops[1]);
                targets.push(last.ops[2]);
            }
            spirv::OP_SWITCH => {
                targets.push(last.ops[1]);
                let mut k = 2;
                while k + 1 < last.ops.len() {
                    targets.push(last.ops[k + 1]);
                    k += 2;
                }
            }
            _ => {}
        }
        for tid in targets {
            match id_to_bi.get(&tid) {
                Some(&si) => {
                    if !succs[bi].contains(&si) {
                        succs[bi].push(si);
                    }
                    if !preds[si].contains(&bi) {
                        preds[si].push(bi);
                    }
                }
                None => errs.push(format!("block %{lid} branches to missing block %{tid}")),
            }
        }
        // Check OpPhi placement and OpVariable placement.
        let mut seen_non_phi = false;
        for (ii, ins) in list.iter().enumerate() {
            if ins.op == spirv::OP_PHI {
                if seen_non_phi {
                    errs.push(format!("OpPhi after non-phi in block %{lid}"));
                }
                if ins.ops.len() < 4 || ins.ops.len() % 2 != 0 {
                    errs.push(format!("malformed OpPhi in block %{lid}"));
                }
            } else {
                seen_non_phi = true;
            }
            if ins.op == spirv::OP_VARIABLE && bi != 0 {
                errs.push(format!("Function OpVariable outside entry block in func %{fid}"));
            }
            if ii + 1 < list.len() && crate::ir::is_terminator(ins.op) {
                errs.push(format!("terminator before end of block %{lid}"));
            }
            if matches!(ins.op, spirv::OP_SELECTION_MERGE | spirv::OP_LOOP_MERGE) {
                if ii + 2 != list.len() {
                    errs.push(format!("merge instruction not immediately before branch in %{lid}"));
                }
                if let Some(&mid) = ins.ops.first() {
                    if !id_to_bi.contains_key(&mid) {
                        errs.push(format!("merge target %{mid} missing in func %{fid}"));
                    }
                }
            }
        }
    }
    // Check dominance for all SSA definitions (excluding OpPhi operands which check pred).
    let mut def_block: BTreeMap<u32, usize> = BTreeMap::new();
    for (bi, (_, list)) in blocks.iter().enumerate() {
        for ins in list {
            if let Some(rid) = result_id(ins) {
                if rid == 0 || rid >= bound {
                    errs.push(format!("result ID %{rid} out of bound {bound}"));
                }
                if def_block.insert(rid, bi).is_some() {
                    errs.push(format!("duplicate SSA definition %{rid}"));
                }
            }
        }
    }
    // Compute reachability + dominators iteratively.
    let mut dom: Vec<BTreeSet<usize>> = vec![(0..blocks.len()).collect(); blocks.len()];
    if !blocks.is_empty() {
        dom[0].clear();
        dom[0].insert(0);
    }
    let mut changed = true;
    let mut guard = 0usize;
    while changed && guard < 200 {
        changed = false;
        guard += 1;
        for b in 1..blocks.len() {
            if preds[b].is_empty() {
                continue;
            }
            let mut inter = dom[preds[b][0]].clone();
            for &p in &preds[b][1..] {
                inter.retain(|x| dom[p].contains(x));
            }
            inter.insert(b);
            if inter != dom[b] {
                dom[b] = inter;
                changed = true;
            }
        }
    }
    for (bi, (lid, list)) in blocks.iter().enumerate() {
        if bi != 0 && preds[bi].is_empty() {
            continue;
        }
        for ins in list {
            if ins.op == spirv::OP_PHI {
                let mut seen_preds = BTreeSet::new();
                let mut k = 2;
                while k + 1 < ins.ops.len() {
                    let pred_id = ins.ops[k + 1];
                    if let Some(&pi) = id_to_bi.get(&pred_id) {
                        seen_preds.insert(pi);
                    }
                    k += 2;
                }
                for &p in &preds[bi] {
                    if !seen_preds.contains(&p) {
                        errs.push(format!("OpPhi in block %{lid} missing predecessor block index {p}"));
                    }
                }
                continue;
            }
            for &use_id in used_ids(ins) {
                if global_defs.contains(&use_id) || params.contains(&use_id) {
                    continue;
                }
                if let Some(&db) = def_block.get(&use_id) {
                    if !dom[bi].contains(&db) {
                        errs.push(format!(
                            "SSA use of %{use_id} in block %{lid} not dominated by definition block"
                        ));
                    }
                }
            }
        }
    }
}

fn result_id(ins: &RawInst) -> Option<u32> {
    match ins.op {
        spirv::OP_STORE | spirv::OP_BRANCH | spirv::OP_BRANCH_CONDITIONAL | spirv::OP_SWITCH
        | spirv::OP_SELECTION_MERGE | spirv::OP_LOOP_MERGE | spirv::OP_RETURN
        | spirv::OP_RETURN_VALUE | spirv::OP_KILL | spirv::OP_UNREACHABLE
        | spirv::OP_CONTROL_BARRIER | spirv::OP_MEMORY_BARRIER | spirv::OP_IMAGE_WRITE
        | spirv::OP_SET_MESH_OUTPUTS_EXT | spirv::OP_EMIT_MESH_TASKS_EXT
        | spirv::OP_RAY_QUERY_INITIALIZE_KHR | spirv::OP_RAY_QUERY_TERMINATE_KHR
        | spirv::OP_RAY_QUERY_CONFIRM_INTERSECTION_KHR
        | spirv::OP_RAY_QUERY_GENERATE_INTERSECTION_KHR => None,
        _ if ins.ops.len() >= 2 => Some(ins.ops[1]),
        _ => None,
    }
}

fn used_ids(ins: &RawInst) -> &[u32] {
    match ins.op {
        spirv::OP_STORE => &ins.ops[..ins.ops.len().min(2)],
        spirv::OP_LOAD => &ins.ops[2..ins.ops.len().min(3)],
        spirv::OP_I_ADD | spirv::OP_F_ADD | spirv::OP_I_SUB | spirv::OP_F_SUB
        | spirv::OP_I_MUL | spirv::OP_F_MUL | spirv::OP_U_DIV | spirv::OP_S_DIV
        | spirv::OP_F_DIV | spirv::OP_BITWISE_AND | spirv::OP_BITWISE_OR
        | spirv::OP_BITWISE_XOR | spirv::OP_SELECT | spirv::OP_ACCESS_CHAIN
        | spirv::OP_MATRIX_TIMES_VECTOR | spirv::OP_VECTOR_TIMES_SCALAR
        | spirv::OP_DOT => &ins.ops[2..],
        spirv::OP_COMPOSITE_EXTRACT => &ins.ops[2..ins.ops.len().min(3)],
        spirv::OP_COMPOSITE_INSERT => &ins.ops[2..ins.ops.len().min(4)],
        spirv::OP_VECTOR_SHUFFLE => &ins.ops[2..ins.ops.len().min(4)],
        _ => &[],
    }
}
