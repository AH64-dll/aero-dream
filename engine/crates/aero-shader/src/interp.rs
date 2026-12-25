//! CPU SPIR-V 1.6 compute interpreter for differential testing against Rust reference code.
use crate::interp_math::{eval_glsl_ext, f16_to_f32, f32_to_f16, Ptr, Val};
use crate::spirv;
use std::collections::BTreeMap;

/// Host memory environment bound to a compute shader dispatch.
#[derive(Default)]
pub struct DispatchEnv {
    pub buffers: BTreeMap<(u32, u32), Vec<u8>>,
    pub push_constants: Vec<u8>,
    pub phys_buffers: Vec<(u64, Vec<u8>)>,
    pub spec_constants: BTreeMap<u32, u64>,
}

impl DispatchEnv {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_buffer(&mut self, set: u32, binding: u32, bytes: Vec<u8>) {
        self.buffers.insert((set, binding), bytes);
    }

    pub fn get_buffer(&self, set: u32, binding: u32) -> &[u8] {
        self.buffers.get(&(set, binding)).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn write_f32s(&mut self, set: u32, binding: u32, vals: &[f32]) {
        let mut b = Vec::with_capacity(vals.len() * 4);
        for &v in vals {
            b.extend_from_slice(&v.to_le_bytes());
        }
        self.buffers.insert((set, binding), b);
    }

    pub fn read_f32s(&self, set: u32, binding: u32) -> Vec<f32> {
        let b = self.get_buffer(set, binding);
        let mut out = Vec::with_capacity(b.len() / 4);
        let mut i = 0;
        while i + 4 <= b.len() {
            out.push(f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]));
            i += 4;
        }
        out
    }

    pub fn write_u32s(&mut self, set: u32, binding: u32, vals: &[u32]) {
        let mut b = Vec::with_capacity(vals.len() * 4);
        for &v in vals {
            b.extend_from_slice(&v.to_le_bytes());
        }
        self.buffers.insert((set, binding), b);
    }

    pub fn read_u32s(&self, set: u32, binding: u32) -> Vec<u32> {
        let b = self.get_buffer(set, binding);
        let mut out = Vec::with_capacity(b.len() / 4);
        let mut i = 0;
        while i + 4 <= b.len() {
            out.push(u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]));
            i += 4;
        }
        out
    }

    pub fn read_bytes(&self, addr: u64, len: usize) -> Vec<u8> {
        for (base, data) in &self.phys_buffers {
            if addr >= *base && (addr - *base) as usize + len <= data.len() {
                let off = (addr - *base) as usize;
                return data[off..off + len].to_vec();
            }
        }
        vec![0u8; len]
    }

    pub fn write_bytes(&mut self, addr: u64, src: &[u8]) {
        for (base, data) in &mut self.phys_buffers {
            if addr >= *base && (addr - *base) as usize + src.len() <= data.len() {
                let off = (addr - *base) as usize;
                data[off..off + src.len()].copy_from_slice(src);
                return;
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Inst {
    op: u16,
    ops: Vec<u32>,
}

#[derive(Clone, Debug)]
struct Func {
    params: Vec<(u32, u32)>,
    blocks: Vec<(u32, Vec<Inst>)>,
    block_idx: BTreeMap<u32, usize>,
}

struct ParsedMod {
    types: BTreeMap<u32, Inst>,
    consts: BTreeMap<u32, Val>,
    decs: BTreeMap<u32, Vec<(u32, Vec<u32>)>>,
    member_decs: BTreeMap<(u32, u32), Vec<(u32, Vec<u32>)>>,
    globals: BTreeMap<u32, (u32, u32)>,
    funcs: BTreeMap<u32, Func>,
    entry_func: u32,
    local_size: [u32; 3],
}

/// Run a compiled SPIR-V compute shader over `groups` workgroups on the CPU.
pub fn run_compute(words: &[u32], groups: [u32; 3], env: &mut DispatchEnv) -> Result<(), String> {
    let pm = parse_module(words, env)?;
    let [lx, ly, lz] = pm.local_size;
    let total_local = (lx as usize) * (ly as usize) * (lz as usize);
    if total_local == 0 || total_local > 1024 {
        return Err(format!("invalid workgroup size {lx}x{ly}x{lz}"));
    }
    for gz in 0..groups[2] {
        for gy in 0..groups[1] {
            for gx in 0..groups[0] {
                let mut shared_mem: BTreeMap<u32, Val> = BTreeMap::new();
                for (&gid, &(pty, sc)) in &pm.globals {
                    if sc == spirv::SC_WORKGROUP {
                        let pointee = ptr_pointee(&pm.types, pty);
                        shared_mem.insert(gid, zero_val(&pm.types, pointee));
                    }
                }
                for lz_i in 0..lz {
                    for ly_i in 0..ly {
                        for lx_i in 0..lx {
                            let local_idx = lz_i * (lx * ly) + ly_i * lx + lx_i;
                            let builtin_gid = [gx * lx + lx_i, gy * ly + ly_i, gz * lz + lz_i];
                            let builtin_lid = [lx_i, ly_i, lz_i];
                            let builtin_wg = [gx, gy, gz];
                            exec_invocation(
                                &pm,
                                builtin_gid,
                                builtin_lid,
                                builtin_wg,
                                groups,
                                local_idx,
                                &mut shared_mem,
                                env,
                            )?;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn parse_module(words: &[u32], env: &DispatchEnv) -> Result<ParsedMod, String> {
    if words.len() < 5 || words[0] != spirv::MAGIC {
        return Err("invalid SPIR-V header".into());
    }
    let mut insts = Vec::new();
    let mut i = 5;
    while i < words.len() {
        let wc = (words[i] >> 16) as usize;
        let op = (words[i] & 0xffff) as u16;
        if wc == 0 || i + wc > words.len() {
            return Err("truncated SPIR-V instruction".into());
        }
        insts.push(Inst { op, ops: words[i + 1..i + wc].to_vec() });
        i += wc;
    }
    let mut pm = ParsedMod {
        types: BTreeMap::new(),
        consts: BTreeMap::new(),
        decs: BTreeMap::new(),
        member_decs: BTreeMap::new(),
        globals: BTreeMap::new(),
        funcs: BTreeMap::new(),
        entry_func: 0,
        local_size: [1, 1, 1],
    };
    let mut idx = 0;
    while idx < insts.len() {
        let ins = &insts[idx];
        match ins.op {
            spirv::OP_ENTRY_POINT => pm.entry_func = ins.ops[1],
            spirv::OP_EXECUTION_MODE if ins.ops[1] == spirv::MODE_LOCAL_SIZE => {
                pm.local_size = [ins.ops[2], ins.ops[3], ins.ops[4]];
            }
            spirv::OP_DECORATE => {
                pm.decs.entry(ins.ops[0]).or_default().push((ins.ops[1], ins.ops[2..].to_vec()));
            }
            spirv::OP_MEMBER_DECORATE => {
                pm.member_decs
                    .entry((ins.ops[0], ins.ops[1]))
                    .or_default()
                    .push((ins.ops[2], ins.ops[3..].to_vec()));
            }
            spirv::OP_TYPE_VOID | spirv::OP_TYPE_BOOL | spirv::OP_TYPE_INT | spirv::OP_TYPE_FLOAT
            | spirv::OP_TYPE_VECTOR | spirv::OP_TYPE_MATRIX | spirv::OP_TYPE_ARRAY
            | spirv::OP_TYPE_RUNTIME_ARRAY | spirv::OP_TYPE_STRUCT | spirv::OP_TYPE_POINTER
            | spirv::OP_TYPE_FUNCTION => {
                pm.types.insert(ins.ops[0], ins.clone());
            }
            spirv::OP_CONSTANT_TRUE | spirv::OP_SPEC_CONSTANT_TRUE => {
                pm.consts.insert(ins.ops[1], Val::Bool(true));
            }
            spirv::OP_CONSTANT_FALSE | spirv::OP_SPEC_CONSTANT_FALSE => {
                pm.consts.insert(ins.ops[1], Val::Bool(false));
            }
            spirv::OP_CONSTANT | spirv::OP_SPEC_CONSTANT => {
                let id = ins.ops[1];
                let spec_val = pm.dec_u32(id, spirv::DEC_SPEC_ID).and_then(|sid| env.spec_constants.get(&sid)).copied();
                let lo = spec_val.map(|v| v as u32).unwrap_or(ins.ops[2]);
                let hi = spec_val.map(|v| (v >> 32) as u32).unwrap_or_else(|| ins.ops.get(3).copied().unwrap_or(0));
                let val = match pm.types.get(&ins.ops[0]).map(|t| (t.op, t.ops.as_slice())) {
                    Some((spirv::OP_TYPE_FLOAT, &[_, 32])) => Val::F32(f32::from_bits(lo)),
                    Some((spirv::OP_TYPE_FLOAT, &[_, 64])) => {
                        Val::F64(f64::from_bits((lo as u64) | ((hi as u64) << 32)))
                    }
                    Some((spirv::OP_TYPE_FLOAT, &[_, 16])) => Val::F32(f16_to_f32(lo as u16)),
                    Some((spirv::OP_TYPE_INT, &[_, 64, _])) => Val::U64((lo as u64) | ((hi as u64) << 32)),
                    _ => Val::U32(lo),
                };
                pm.consts.insert(id, val);
            }
            spirv::OP_CONSTANT_COMPOSITE => {
                let vals: Vec<Val> =
                    ins.ops[2..].iter().map(|c| pm.consts.get(c).cloned().unwrap_or(Val::U32(0))).collect();
                let wrapped = match pm.types.get(&ins.ops[0]).map(|t| t.op) {
                    Some(spirv::OP_TYPE_MATRIX) => Val::Mat(vals),
                    Some(spirv::OP_TYPE_ARRAY) => Val::Arr(vals),
                    Some(spirv::OP_TYPE_STRUCT) => Val::Struct(vals),
                    _ => Val::Vec(vals),
                };
                pm.consts.insert(ins.ops[1], wrapped);
            }
            spirv::OP_CONSTANT_NULL => {
                pm.consts.insert(ins.ops[1], zero_val(&pm.types, ins.ops[0]));
            }
            spirv::OP_VARIABLE => {
                pm.globals.insert(ins.ops[1], (ins.ops[0], ins.ops[2]));
            }
            spirv::OP_FUNCTION => {
                let fid = ins.ops[1];
                idx += 1;
                let mut params = Vec::new();
                while idx < insts.len() && insts[idx].op == spirv::OP_FUNCTION_PARAMETER {
                    params.push((insts[idx].ops[1], insts[idx].ops[0]));
                    idx += 1;
                }
                let mut blocks = Vec::new();
                let mut block_idx = BTreeMap::new();
                while idx < insts.len() && insts[idx].op != spirv::OP_FUNCTION_END {
                    if insts[idx].op == spirv::OP_LABEL {
                        let lid = insts[idx].ops[0];
                        block_idx.insert(lid, blocks.len());
                        blocks.push((lid, Vec::new()));
                    } else if let Some(b) = blocks.last_mut() {
                        b.1.push(insts[idx].clone());
                    }
                    idx += 1;
                }
                pm.funcs.insert(fid, Func { params, blocks, block_idx });
            }
            _ => {}
        }
        idx += 1;
    }
    Ok(pm)
}

impl ParsedMod {
    fn dec_u32(&self, target: u32, kind: u32) -> Option<u32> {
        self.decs.get(&target)?.iter().find(|(k, _)| *k == kind).and_then(|(_, a)| a.first().copied())
    }
    fn member_offset(&self, struct_id: u32, member: u32) -> Option<u32> {
        self.member_decs
            .get(&(struct_id, member))?
            .iter()
            .find(|(k, _)| *k == spirv::DEC_OFFSET)
            .and_then(|(_, a)| a.first().copied())
    }
}

#[allow(clippy::too_many_arguments)]
fn exec_invocation(
    pm: &ParsedMod,
    gid: [u32; 3],
    lid: [u32; 3],
    wg: [u32; 3],
    num_wg: [u32; 3],
    local_idx: u32,
    shared: &mut BTreeMap<u32, Val>,
    env: &mut DispatchEnv,
) -> Result<(), String> {
    let mut private: BTreeMap<u32, Val> = BTreeMap::new();
    for (&var_id, &(pty, sc)) in &pm.globals {
        match sc {
            spirv::SC_INPUT => {
                let val = match pm.dec_u32(var_id, spirv::DEC_BUILTIN) {
                    Some(spirv::BI_GLOBAL_INVOCATION_ID) => {
                        Val::Vec(gid.iter().map(|&x| Val::U32(x)).collect())
                    }
                    Some(spirv::BI_LOCAL_INVOCATION_ID) => {
                        Val::Vec(lid.iter().map(|&x| Val::U32(x)).collect())
                    }
                    Some(spirv::BI_WORKGROUP_ID) => {
                        Val::Vec(wg.iter().map(|&x| Val::U32(x)).collect())
                    }
                    Some(spirv::BI_NUM_WORKGROUPS) => {
                        Val::Vec(num_wg.iter().map(|&x| Val::U32(x)).collect())
                    }
                    Some(spirv::BI_LOCAL_INVOCATION_INDEX) => Val::U32(local_idx),
                    _ => zero_val(&pm.types, ptr_pointee(&pm.types, pty)),
                };
                private.insert(var_id, val);
            }
            spirv::SC_PRIVATE => {
                private.insert(var_id, zero_val(&pm.types, ptr_pointee(&pm.types, pty)));
            }
            _ => {}
        }
    }
    let mut locals_stack: Vec<BTreeMap<u32, Val>> = Vec::new();
    let _ = call_func(pm, pm.entry_func, &[], &mut locals_stack, &mut private, shared, env)?;
    Ok(())
}

fn call_func(
    pm: &ParsedMod,
    fid: u32,
    args: &[Val],
    caller_locals: &mut Vec<BTreeMap<u32, Val>>,
    private: &mut BTreeMap<u32, Val>,
    shared: &mut BTreeMap<u32, Val>,
    env: &mut DispatchEnv,
) -> Result<Option<Val>, String> {
    let func = pm.funcs.get(&fid).ok_or_else(|| format!("missing function %{fid}"))?;
    let frame_id = caller_locals.len() as u32;
    caller_locals.push(BTreeMap::new());
    let mut regs: BTreeMap<u32, Val> = pm.consts.clone();
    let mut ptr_tys: BTreeMap<u32, u32> = BTreeMap::new();
    for (&gid, &(pty, sc)) in &pm.globals {
        let ptr = match sc {
            spirv::SC_UNIFORM | spirv::SC_STORAGE_BUFFER => Ptr::Buffer {
                set: pm.dec_u32(gid, spirv::DEC_DESCRIPTOR_SET).unwrap_or(0),
                binding: pm.dec_u32(gid, spirv::DEC_BINDING).unwrap_or(0),
                offset: 0,
                stride_path: Vec::new(),
            },
            spirv::SC_PUSH_CONSTANT => Ptr::PushConst(0),
            spirv::SC_WORKGROUP => Ptr::Shared(gid, Vec::new()),
            _ => Ptr::Global(gid, Vec::new()),
        };
        regs.insert(gid, Val::Ptr(ptr));
        ptr_tys.insert(gid, ptr_pointee(&pm.types, pty));
    }
    for (i, &(pid, _)) in func.params.iter().enumerate() {
        regs.insert(pid, args.get(i).cloned().unwrap_or(Val::U32(0)));
    }
    let mut cur_bi = 0usize;
    let mut prev_lid = 0u32;
    let mut steps = 0usize;
    loop {
        if steps > 500_000 {
            return Err("interpreter step limit exceeded (infinite loop?)".into());
        }
        let (lid, list) = &func.blocks[cur_bi];
        for ins in list {
            steps += 1;
            match ins.op {
                spirv::OP_VARIABLE => {
                    let pt = ptr_pointee(&pm.types, ins.ops[0]);
                    caller_locals[frame_id as usize].insert(ins.ops[1], zero_val(&pm.types, pt));
                    regs.insert(ins.ops[1], Val::Ptr(Ptr::Local(frame_id, ins.ops[1], Vec::new())));
                    ptr_tys.insert(ins.ops[1], pt);
                }
                spirv::OP_PHI => {
                    let mut k = 2;
                    while k + 1 < ins.ops.len() {
                        if ins.ops[k + 1] == prev_lid {
                            let v = regs.get(&ins.ops[k]).cloned().unwrap_or(Val::U32(0));
                            regs.insert(ins.ops[1], v);
                            break;
                        }
                        k += 2;
                    }
                }
                spirv::OP_ACCESS_CHAIN | spirv::OP_IN_BOUNDS_ACCESS_CHAIN => {
                    let base = regs.get(&ins.ops[2]).cloned().unwrap_or(Val::U32(0));
                    let base_ty = ptr_tys.get(&ins.ops[2]).copied().unwrap_or(0);
                    let idxs: Vec<usize> = ins.ops[3..]
                        .iter()
                        .map(|id| regs.get(id).map(|v| v.as_u32() as usize).unwrap_or(0))
                        .collect();
                    let next_ptr = advance_ptr(pm, base, base_ty, &idxs);
                    regs.insert(ins.ops[1], Val::Ptr(next_ptr));
                    ptr_tys.insert(ins.ops[1], ptr_pointee(&pm.types, ins.ops[0]));
                }
                spirv::OP_LOAD => {
                    let ptr_val = regs.get(&ins.ops[2]).cloned().unwrap_or(Val::U32(0));
                    let v = load_ptr(pm, &ptr_val, ins.ops[0], caller_locals, private, shared, env);
                    regs.insert(ins.ops[1], v);
                }
                spirv::OP_STORE => {
                    let ptr_val = regs.get(&ins.ops[0]).cloned().unwrap_or(Val::U32(0));
                    let val = regs.get(&ins.ops[1]).cloned().unwrap_or(Val::U32(0));
                    let ty = ptr_tys.get(&ins.ops[0]).copied().unwrap_or(0);
                    store_ptr(pm, &ptr_val, val, ty, caller_locals, private, shared, env);
                }
                spirv::OP_BRANCH => {
                    prev_lid = *lid;
                    cur_bi = *func.block_idx.get(&ins.ops[0]).ok_or("bad branch")?;
                    break;
                }
                spirv::OP_BRANCH_CONDITIONAL => {
                    let cond = regs.get(&ins.ops[0]).map(|v| v.as_bool()).unwrap_or(false);
                    let tgt = if cond { ins.ops[1] } else { ins.ops[2] };
                    prev_lid = *lid;
                    cur_bi = *func.block_idx.get(&tgt).ok_or("bad cond branch")?;
                    break;
                }
                spirv::OP_SWITCH => {
                    let sel = regs.get(&ins.ops[0]).map(|v| v.as_u32()).unwrap_or(0);
                    let mut tgt = ins.ops[1];
                    let mut k = 2;
                    while k + 1 < ins.ops.len() {
                        if ins.ops[k] == sel {
                            tgt = ins.ops[k + 1];
                            break;
                        }
                        k += 2;
                    }
                    prev_lid = *lid;
                    cur_bi = *func.block_idx.get(&tgt).ok_or("bad switch target")?;
                    break;
                }
                spirv::OP_RETURN => { caller_locals.pop(); return Ok(None); }
                spirv::OP_RETURN_VALUE => {
                    caller_locals.pop();
                    return Ok(regs.get(&ins.ops[0]).cloned());
                }
                spirv::OP_SELECTION_MERGE | spirv::OP_LOOP_MERGE
                | spirv::OP_CONTROL_BARRIER | spirv::OP_MEMORY_BARRIER | spirv::OP_NOP => {}
                spirv::OP_FUNCTION_CALL => {
                    let callee = ins.ops[2];
                    let call_args: Vec<Val> = ins.ops[3..]
                        .iter()
                        .map(|a| regs.get(a).cloned().unwrap_or(Val::U32(0)))
                        .collect();
                    if let Some(rv) = call_func(pm, callee, &call_args, caller_locals, private, shared, env)? {
                        regs.insert(ins.ops[1], rv);
                    }
                }
                spirv::OP_ATOMIC_I_ADD | spirv::OP_ATOMIC_S_MIN | spirv::OP_ATOMIC_U_MIN
                | spirv::OP_ATOMIC_S_MAX | spirv::OP_ATOMIC_U_MAX | spirv::OP_ATOMIC_AND
                | spirv::OP_ATOMIC_OR | spirv::OP_ATOMIC_XOR | spirv::OP_ATOMIC_EXCHANGE => {
                    let ptr = regs.get(&ins.ops[2]).cloned().unwrap_or(Val::U32(0));
                    let v = regs.get(&ins.ops[5]).map(|x| x.as_u32()).unwrap_or(0);
                    let old = load_ptr(pm, &ptr, ins.ops[0], caller_locals, private, shared, env);
                    let o = old.as_u32();
                    let next = match ins.op {
                        spirv::OP_ATOMIC_I_ADD => o.wrapping_add(v),
                        spirv::OP_ATOMIC_S_MIN => (o as i32).min(v as i32) as u32,
                        spirv::OP_ATOMIC_U_MIN => o.min(v),
                        spirv::OP_ATOMIC_S_MAX => (o as i32).max(v as i32) as u32,
                        spirv::OP_ATOMIC_U_MAX => o.max(v),
                        spirv::OP_ATOMIC_AND => o & v,
                        spirv::OP_ATOMIC_OR => o | v,
                        spirv::OP_ATOMIC_XOR => o ^ v,
                        _ => v,
                    };
                    store_ptr(pm, &ptr, Val::U32(next), ins.ops[0], caller_locals, private, shared, env);
                    regs.insert(ins.ops[1], old);
                }
                spirv::OP_ARRAY_LENGTH => {
                    let ptr = regs.get(&ins.ops[2]).cloned().unwrap_or(Val::U32(0));
                    let field = ins.ops[3];
                    let base_ty = ptr_tys.get(&ins.ops[2]).copied().unwrap_or(0);
                    let len = compute_array_length(pm, &ptr, base_ty, field, env);
                    regs.insert(ins.ops[1], Val::U32(len));
                }
                spirv::OP_ATOMIC_COMPARE_EXCHANGE => {
                    let ptr = regs.get(&ins.ops[2]).cloned().unwrap_or(Val::U32(0));
                    let val = regs.get(&ins.ops[6]).cloned().unwrap_or(Val::U32(0));
                    let cmp = regs.get(&ins.ops[7]).map(|v| v.as_u32()).unwrap_or(0);
                    let old = load_ptr(pm, &ptr, ins.ops[0], caller_locals, private, shared, env);
                    if old.as_u32() == cmp {
                        store_ptr(pm, &ptr, val, ins.ops[0], caller_locals, private, shared, env);
                    }
                    regs.insert(ins.ops[1], old);
                }
                spirv::OP_CONVERT_U_TO_PTR => {
                    let addr = regs.get(&ins.ops[2]).map(|v| v.as_u64()).unwrap_or(0);
                    let v = Val::Ptr(Ptr::PhysAddr(addr));
                    regs.insert(ins.ops[1], v);
                    ptr_tys.insert(ins.ops[1], ptr_pointee(&pm.types, ins.ops[0]));
                }
                _ => {
                    exec_alu(pm, ins, &mut regs);
                }
            }
        }
    }
}

fn ptr_pointee(types: &BTreeMap<u32, Inst>, ptr_ty: u32) -> u32 {
    types.get(&ptr_ty).and_then(|t| t.ops.get(2).copied()).unwrap_or(0)
}

fn advance_ptr(pm: &ParsedMod, base: Val, mut cur_ty: u32, idxs: &[usize]) -> Ptr {
    let Val::Ptr(mut ptr) = base else { return Ptr::PushConst(0) };
    match &mut ptr {
        Ptr::Buffer { offset, .. } | Ptr::PushConst(offset) | Ptr::PhysAddr(offset) => {
            for &ix in idxs {
                if let Some(t) = pm.types.get(&cur_ty) {
                    match t.op {
                        spirv::OP_TYPE_STRUCT => {
                            *offset += pm.member_offset(cur_ty, ix as u32).unwrap_or((ix * 4) as u32) as u64;
                            cur_ty = t.ops.get(1 + ix).copied().unwrap_or(0);
                        }
                        spirv::OP_TYPE_ARRAY | spirv::OP_TYPE_RUNTIME_ARRAY => {
                            let stride = pm.dec_u32(cur_ty, spirv::DEC_ARRAY_STRIDE)
                                .unwrap_or_else(|| byte_size(&pm.types, t.ops[1]));
                            *offset += (ix as u64) * (stride as u64);
                            cur_ty = t.ops[1];
                        }
                        spirv::OP_TYPE_VECTOR => {
                            let elem_sz = byte_size(&pm.types, t.ops[1]);
                            *offset += (ix as u64) * (elem_sz as u64);
                            cur_ty = t.ops[1];
                        }
                        _ => {}
                    }
                } else {
                    *offset += (ix as u64) * 4;
                }
            }
        }
        Ptr::Local(_, _, path) | Ptr::Global(_, path) | Ptr::Shared(_, path) => {
            path.extend_from_slice(idxs);
        }
    }
    ptr
}

fn byte_size(types: &BTreeMap<u32, Inst>, ty: u32) -> u32 {
    match types.get(&ty).map(|t| (t.op, t.ops.as_slice())) {
        Some((spirv::OP_TYPE_INT, &[_, w, _])) | Some((spirv::OP_TYPE_FLOAT, &[_, w])) => w / 8,
        Some((spirv::OP_TYPE_VECTOR, &[_, e, n])) => byte_size(types, e) * n,
        _ => 4,
    }
}

fn zero_val(types: &BTreeMap<u32, Inst>, ty: u32) -> Val {
    match types.get(&ty).map(|t| (t.op, t.ops.as_slice())) {
        Some((spirv::OP_TYPE_BOOL, _)) => Val::Bool(false),
        Some((spirv::OP_TYPE_FLOAT, &[_, 64])) => Val::F64(0.0),
        Some((spirv::OP_TYPE_FLOAT, _)) => Val::F32(0.0),
        Some((spirv::OP_TYPE_INT, &[_, 64, _])) => Val::U64(0),
        Some((spirv::OP_TYPE_VECTOR, &[_, e, n])) => Val::Vec(vec![zero_val(types, e); n as usize]),
        Some((spirv::OP_TYPE_MATRIX, &[_, c, n])) => Val::Mat(vec![zero_val(types, c); n as usize]),
        Some((spirv::OP_TYPE_ARRAY, &[_, e, _])) => Val::Arr(vec![zero_val(types, e); 1]),
        Some((spirv::OP_TYPE_STRUCT, ops)) => Val::Struct(ops[1..].iter().map(|&m| zero_val(types, m)).collect()),
        _ => Val::U32(0),
    }
}

fn load_bytes(pm: &ParsedMod, bytes: &[u8], off: usize, ty: u32) -> Val {
    let ru32 = |o: usize| -> u32 {
        if o + 4 <= bytes.len() {
            u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
        } else {
            0
        }
    };
    match pm.types.get(&ty).map(|t| (t.op, t.ops.as_slice())) {
        Some((spirv::OP_TYPE_BOOL, _)) => Val::Bool(ru32(off) != 0),
        Some((spirv::OP_TYPE_FLOAT, &[_, 32])) => Val::F32(f32::from_bits(ru32(off))),
        Some((spirv::OP_TYPE_FLOAT, &[_, 16])) => {
            if off + 2 <= bytes.len() {
                Val::F32(f16_to_f32(u16::from_le_bytes([bytes[off], bytes[off + 1]])))
            } else {
                Val::F32(0.0)
            }
        }
        Some((spirv::OP_TYPE_INT, &[_, 64, _])) => {
            Val::U64((ru32(off) as u64) | ((ru32(off + 4) as u64) << 32))
        }
        Some((spirv::OP_TYPE_VECTOR, &[_, e, n])) => {
            let es = byte_size(&pm.types, e) as usize;
            Val::Vec((0..n as usize).map(|k| load_bytes(pm, bytes, off + k * es, e)).collect())
        }
        Some((spirv::OP_TYPE_STRUCT, ops)) => {
            let mut fields = Vec::with_capacity(ops.len().saturating_sub(1));
            for (fi, &mty) in ops[1..].iter().enumerate() {
                let moff = pm.member_offset(ty, fi as u32).unwrap_or((fi * 16) as u32) as usize;
                fields.push(load_bytes(pm, bytes, off + moff, mty));
            }
            Val::Struct(fields)
        }
        Some((spirv::OP_TYPE_POINTER, _)) => {
            Val::Ptr(Ptr::PhysAddr((ru32(off) as u64) | ((ru32(off + 4) as u64) << 32)))
        }
        _ => Val::U32(ru32(off)),
    }
}

fn store_bytes(pm: &ParsedMod, bytes: &mut [u8], off: usize, val: &Val, ty: u32) {
    match val {
        Val::Struct(fields) => {
            if let Some(t) = pm.types.get(&ty) {
                for (fi, fv) in fields.iter().enumerate() {
                    let mty = t.ops.get(1 + fi).copied().unwrap_or(0);
                    let moff = pm.member_offset(ty, fi as u32).unwrap_or((fi * 16) as u32) as usize;
                    store_bytes(pm, bytes, off + moff, fv, mty);
                }
            }
        }
        Val::Vec(xs) => {
            let e = pm.types.get(&ty).and_then(|t| t.ops.get(1).copied()).unwrap_or(0);
            let es = byte_size(&pm.types, e) as usize;
            for (k, x) in xs.iter().enumerate() {
                store_bytes(pm, bytes, off + k * es, x, e);
            }
        }
        Val::U64(v) => {
            if off + 8 <= bytes.len() {
                bytes[off..off + 8].copy_from_slice(&v.to_le_bytes());
            }
        }
        Val::F64(f) => {
            if off + 8 <= bytes.len() {
                bytes[off..off + 8].copy_from_slice(&f.to_le_bytes());
            }
        }
        Val::F32(f) => {
            if matches!(pm.types.get(&ty).map(|t| t.ops.as_slice()), Some(&[_, 16])) {
                if off + 2 <= bytes.len() {
                    bytes[off..off + 2].copy_from_slice(&f32_to_f16(*f).to_le_bytes());
                }
            } else if off + 4 <= bytes.len() {
                bytes[off..off + 4].copy_from_slice(&f.to_le_bytes());
            }
        }
        other => {
            if off + 4 <= bytes.len() {
                bytes[off..off + 4].copy_from_slice(&other.as_u32().to_le_bytes());
            }
        }
    }
}

fn load_ptr(
    pm: &ParsedMod,
    p: &Val,
    ty: u32,
    locals: &[BTreeMap<u32, Val>],
    private: &BTreeMap<u32, Val>,
    shared: &BTreeMap<u32, Val>,
    env: &DispatchEnv,
) -> Val {
    match p {
        Val::Ptr(Ptr::Local(frame, id, path)) => read_path(locals.get(*frame as usize).and_then(|f| f.get(id)), path),
        Val::Ptr(Ptr::Global(id, path)) => read_path(private.get(id), path),
        Val::Ptr(Ptr::Shared(id, path)) => read_path(shared.get(id), path),
        Val::Ptr(Ptr::Buffer { set, binding, offset, .. }) => {
            load_bytes(pm, env.get_buffer(*set, *binding), *offset as usize, ty)
        }
        Val::Ptr(Ptr::PushConst(off)) => load_bytes(pm, &env.push_constants, *off as usize, ty),
        Val::Ptr(Ptr::PhysAddr(addr)) => {
            let b = env.read_bytes(*addr, byte_size(&pm.types, ty) as usize);
            load_bytes(pm, &b, 0, ty)
        }
        other => other.clone(),
    }
}

fn store_ptr(
    pm: &ParsedMod,
    p: &Val,
    val: Val,
    ty: u32,
    locals: &mut [BTreeMap<u32, Val>],
    private: &mut BTreeMap<u32, Val>,
    shared: &mut BTreeMap<u32, Val>,
    env: &mut DispatchEnv,
) {
    match p {
        Val::Ptr(Ptr::Local(frame, id, path)) => {
            if let Some(f) = locals.get_mut(*frame as usize) {
                write_path(f.entry(*id).or_insert(Val::U32(0)), path, val);
            }
        }
        Val::Ptr(Ptr::Global(id, path)) => write_path(private.entry(*id).or_insert(Val::U32(0)), path, val),
        Val::Ptr(Ptr::Shared(id, path)) => write_path(shared.entry(*id).or_insert(Val::U32(0)), path, val),
        Val::Ptr(Ptr::Buffer { set, binding, offset, .. }) => {
            let buf = env.buffers.entry((*set, *binding)).or_default();
            store_bytes(pm, buf, *offset as usize, &val, ty);
        }
        Val::Ptr(Ptr::PhysAddr(addr)) => {
            let sz = byte_size(&pm.types, ty) as usize;
            let mut b = vec![0u8; sz.max(4)];
            store_bytes(pm, &mut b, 0, &val, ty);
            env.write_bytes(*addr, &b[..sz]);
        }
        _ => {}
    }
}

fn read_path(root: Option<&Val>, path: &[usize]) -> Val {
    let mut cur = match root {
        Some(v) => v,
        None => return Val::U32(0),
    };
    for &ix in path {
        cur = match cur {
            Val::Vec(v) | Val::Mat(v) | Val::Arr(v) | Val::Struct(v) => {
                match v.get(ix) {
                    Some(x) => x,
                    None => return Val::U32(0),
                }
            }
            _ => return cur.clone(),
        };
    }
    cur.clone()
}

fn write_path(root: &mut Val, path: &[usize], val: Val) {
    let mut cur = root;
    for &ix in path {
        cur = match cur {
            Val::Vec(v) | Val::Mat(v) | Val::Arr(v) | Val::Struct(v) => {
                if ix >= v.len() {
                    v.resize(ix + 1, Val::U32(0));
                }
                &mut v[ix]
            }
            _ => return,
        };
    }
    *cur = val;
}

fn exec_alu(pm: &ParsedMod, ins: &Inst, regs: &mut BTreeMap<u32, Val>) {
    let get = |id: u32| regs.get(&id).cloned().unwrap_or(Val::U32(0));
    let res = match ins.op {
        spirv::OP_F_ADD => bin_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a + b),
        spirv::OP_F_SUB => bin_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a - b),
        spirv::OP_F_MUL => bin_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a * b),
        spirv::OP_F_DIV => bin_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a / b),
        spirv::OP_F_MOD => bin_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a - b * (a / b).floor()),
        spirv::OP_F_NEGATE => un_f(&get(ins.ops[2]), |a| -a),
        spirv::OP_I_ADD => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a.wrapping_add(b)),
        spirv::OP_I_SUB => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a.wrapping_sub(b)),
        spirv::OP_I_MUL => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a.wrapping_mul(b)),
        spirv::OP_U_DIV => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| if b == 0 { 0 } else { a / b }),
        spirv::OP_S_DIV => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| {
            if b == 0 { 0 } else { (a as i32).wrapping_div(b as i32) as u32 }
        }),
        spirv::OP_U_MOD => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| if b == 0 { 0 } else { a % b }),
        spirv::OP_S_MOD => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| {
            if b == 0 { 0 } else {
                let (x, y) = (a as i32, b as i32);
                let r = x.wrapping_rem(y);
                if r != 0 && (r < 0) != (y < 0) { r.wrapping_add(y) as u32 } else { r as u32 }
            }
        }),
        spirv::OP_S_REM => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| {
            if b == 0 { 0 } else { (a as i32).wrapping_rem(b as i32) as u32 }
        }),
        spirv::OP_S_NEGATE => un_u(&get(ins.ops[2]), |a| a.wrapping_neg()),
        spirv::OP_BITWISE_AND => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a & b),
        spirv::OP_BITWISE_OR => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a | b),
        spirv::OP_BITWISE_XOR => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a ^ b),
        spirv::OP_NOT => un_u(&get(ins.ops[2]), |a| !a),
        spirv::OP_BIT_COUNT => un_u(&get(ins.ops[2]), |a| a.count_ones()),
        spirv::OP_BIT_REVERSE => un_u(&get(ins.ops[2]), |a| a.reverse_bits()),
        spirv::OP_SHIFT_LEFT_LOGICAL => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a.wrapping_shl(b)),
        spirv::OP_SHIFT_RIGHT_LOGICAL => bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a.wrapping_shr(b)),
        spirv::OP_SHIFT_RIGHT_ARITHMETIC => {
            bin_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| ((a as i32).wrapping_shr(b)) as u32)
        }
        spirv::OP_ANY => match get(ins.ops[2]) {
            Val::Vec(xs) => Val::Bool(xs.iter().any(|x| x.as_bool())),
            other => Val::Bool(other.as_bool()),
        },
        spirv::OP_ALL => match get(ins.ops[2]) {
            Val::Vec(xs) => Val::Bool(xs.iter().all(|x| x.as_bool())),
            other => Val::Bool(other.as_bool()),
        },
        spirv::OP_LOGICAL_EQUAL => bin_b(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a == b),
        spirv::OP_LOGICAL_NOT_EQUAL => bin_b(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a != b),
        spirv::OP_VECTOR_TIMES_SCALAR => {
            let s = get(ins.ops[3]).as_f32();
            un_f(&get(ins.ops[2]), |a| a * s)
        }
        spirv::OP_DOT => {
            if let (Val::Vec(a), Val::Vec(b)) = (get(ins.ops[2]), get(ins.ops[3])) {
                let s: f32 = a.iter().zip(&b).map(|(x, y)| x.as_f32() * y.as_f32()).sum();
                Val::F32(s)
            } else {
                Val::F32(0.0)
            }
        }
        spirv::OP_MATRIX_TIMES_VECTOR => {
            if let (Val::Mat(cols), Val::Vec(v)) = (get(ins.ops[2]), get(ins.ops[3])) {
                let rows = match &cols[0] { Val::Vec(c) => c.len(), _ => 0 };
                let mut out = vec![0.0f32; rows];
                for (ci, col) in cols.iter().enumerate() {
                    let s = v.get(ci).map(|x| x.as_f32()).unwrap_or(0.0);
                    if let Val::Vec(cv) = col {
                        for r in 0..rows {
                            out[r] += cv[r].as_f32() * s;
                        }
                    }
                }
                Val::Vec(out.into_iter().map(Val::F32).collect())
            } else {
                Val::U32(0)
            }
        }
        spirv::OP_COMPOSITE_CONSTRUCT => {
            let elems: Vec<Val> = ins.ops[2..].iter().map(|&id| get(id)).collect();
            match pm.types.get(&ins.ops[0]).map(|t| t.op) {
                Some(spirv::OP_TYPE_MATRIX) => Val::Mat(elems),
                Some(spirv::OP_TYPE_ARRAY) => Val::Arr(elems),
                Some(spirv::OP_TYPE_STRUCT) => Val::Struct(elems),
                _ => Val::Vec(elems),
            }
        }
        spirv::OP_COMPOSITE_EXTRACT => {
            let mut cur = get(ins.ops[2]);
            for &ix in &ins.ops[3..] {
                cur = match cur {
                    Val::Vec(v) | Val::Mat(v) | Val::Arr(v) | Val::Struct(v) => {
                        v.get(ix as usize).cloned().unwrap_or(Val::U32(0))
                    }
                    other => other,
                };
            }
            cur
        }
        spirv::OP_COMPOSITE_INSERT => {
            let obj = get(ins.ops[2]);
            let mut dst = get(ins.ops[3]);
            let idx = ins.ops[4] as usize;
            if let Val::Vec(ref mut v) | Val::Mat(ref mut v) | Val::Arr(ref mut v) = dst {
                if idx < v.len() {
                    v[idx] = obj;
                }
            }
            dst
        }
        spirv::OP_VECTOR_SHUFFLE => {
            let a = match get(ins.ops[2]) { Val::Vec(v) => v, x => vec![x] };
            let b = match get(ins.ops[3]) { Val::Vec(v) => v, x => vec![x] };
            let alen = a.len();
            let out: Vec<Val> = ins.ops[4..]
                .iter()
                .map(|&k| {
                    let ki = k as usize;
                    if ki < alen { a[ki].clone() } else { b.get(ki - alen).cloned().unwrap_or(Val::U32(0)) }
                })
                .collect();
            Val::Vec(out)
        }
        spirv::OP_SELECT => {
            if get(ins.ops[2]).as_bool() { get(ins.ops[3]) } else { get(ins.ops[4]) }
        }
        spirv::OP_LOGICAL_AND => Val::Bool(get(ins.ops[2]).as_bool() && get(ins.ops[3]).as_bool()),
        spirv::OP_LOGICAL_OR => Val::Bool(get(ins.ops[2]).as_bool() || get(ins.ops[3]).as_bool()),
        spirv::OP_LOGICAL_NOT => Val::Bool(!get(ins.ops[2]).as_bool()),
        spirv::OP_I_EQUAL => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a == b),
        spirv::OP_I_NOT_EQUAL => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a != b),
        spirv::OP_U_LESS_THAN => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a < b),
        spirv::OP_U_LESS_THAN_EQUAL => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a <= b),
        spirv::OP_U_GREATER_THAN => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a > b),
        spirv::OP_U_GREATER_THAN_EQUAL => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a >= b),
        spirv::OP_S_LESS_THAN => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| (a as i32) < (b as i32)),
        spirv::OP_S_LESS_THAN_EQUAL => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| (a as i32) <= (b as i32)),
        spirv::OP_S_GREATER_THAN => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| (a as i32) > (b as i32)),
        spirv::OP_S_GREATER_THAN_EQUAL => cmp_u(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| (a as i32) >= (b as i32)),
        spirv::OP_F_ORD_EQUAL => cmp_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a == b),
        spirv::OP_F_ORD_NOT_EQUAL => cmp_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a != b),
        spirv::OP_F_ORD_LESS_THAN => cmp_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a < b),
        spirv::OP_F_ORD_LESS_THAN_EQUAL => cmp_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a <= b),
        spirv::OP_F_ORD_GREATER_THAN => cmp_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a > b),
        spirv::OP_F_ORD_GREATER_THAN_EQUAL => cmp_f(&get(ins.ops[2]), &get(ins.ops[3]), |a, b| a >= b),
        spirv::OP_CONVERT_U_TO_F => Val::F32(get(ins.ops[2]).as_u32() as f32),
        spirv::OP_CONVERT_S_TO_F => Val::F32(get(ins.ops[2]).as_i32() as f32),
        spirv::OP_CONVERT_F_TO_U => Val::U32(get(ins.ops[2]).as_f32() as u32),
        spirv::OP_CONVERT_F_TO_S => Val::U32((get(ins.ops[2]).as_f32() as i32) as u32),
        spirv::OP_U_CONVERT => {
            let src = get(ins.ops[2]).as_u64();
            match pm.types.get(&ins.ops[0]).map(|t| t.ops.as_slice()) {
                Some(&[_, 64, _]) => Val::U64(src),
                _ => Val::U32(src as u32),
            }
        }
        spirv::OP_S_CONVERT => {
            let src = get(ins.ops[2]);
            let s64 = match src { Val::U64(v) => v as i64, _ => src.as_i32() as i64 };
            match pm.types.get(&ins.ops[0]).map(|t| t.ops.as_slice()) {
                Some(&[_, 64, _]) => Val::U64(s64 as u64),
                _ => Val::U32(s64 as u32),
            }
        }
        spirv::OP_BITCAST => {
            let src = get(ins.ops[2]);
            match pm.types.get(&ins.ops[0]).map(|t| (t.op, t.ops.as_slice())) {
                Some((spirv::OP_TYPE_FLOAT, &[_, 32])) => Val::F32(f32::from_bits(src.as_u32())),
                Some((spirv::OP_TYPE_INT, &[_, 64, _])) => match src {
                    Val::Vec(xs) if xs.len() == 2 => {
                        Val::U64((xs[0].as_u32() as u64) | ((xs[1].as_u32() as u64) << 32))
                    }
                    other => Val::U64(other.as_u64()),
                },
                Some((spirv::OP_TYPE_VECTOR, &[_, _, 2])) => {
                    let v = src.as_u64();
                    Val::Vec(vec![Val::U32(v as u32), Val::U32((v >> 32) as u32)])
                }
                _ => Val::U32(src.as_u32()),
            }
        }
        spirv::OP_CONVERT_U_TO_PTR => Val::Ptr(Ptr::PhysAddr(get(ins.ops[2]).as_u64())),
        spirv::OP_CONVERT_PTR_TO_U => Val::U64(get(ins.ops[2]).as_u64()),
        spirv::OP_EXT_INST => {
            let args: Vec<Val> = ins.ops[4..].iter().map(|&id| get(id)).collect();
            eval_glsl_ext(ins.ops[3], &args)
        }
        _ => return,
    };
    if ins.ops.len() >= 2 {
        regs.insert(ins.ops[1], res);
    }
}

fn bin_f(a: &Val, b: &Val, f: impl Fn(f32, f32) -> f32) -> Val {
    match (a, b) {
        (Val::F32(x), Val::F32(y)) => Val::F32(f(*x, *y)),
        (Val::Vec(xs), Val::Vec(ys)) => {
            Val::Vec(xs.iter().zip(ys).map(|(p, q)| Val::F32(f(p.as_f32(), q.as_f32()))).collect())
        }
        (Val::Vec(xs), y) => Val::Vec(xs.iter().map(|p| Val::F32(f(p.as_f32(), y.as_f32()))).collect()),
        (x, Val::Vec(ys)) => Val::Vec(ys.iter().map(|q| Val::F32(f(x.as_f32(), q.as_f32()))).collect()),
        _ => Val::F32(f(a.as_f32(), b.as_f32())),
    }
}

fn un_f(a: &Val, f: impl Fn(f32) -> f32) -> Val {
    match a {
        Val::F32(x) => Val::F32(f(*x)),
        Val::Vec(xs) => Val::Vec(xs.iter().map(|p| Val::F32(f(p.as_f32()))).collect()),
        _ => Val::F32(f(a.as_f32())),
    }
}

fn bin_u(a: &Val, b: &Val, f: impl Fn(u32, u32) -> u32) -> Val {
    match (a, b) {
        (Val::Vec(xs), Val::Vec(ys)) => {
            Val::Vec(xs.iter().zip(ys).map(|(p, q)| Val::U32(f(p.as_u32(), q.as_u32()))).collect())
        }
        (Val::Vec(xs), y) => Val::Vec(xs.iter().map(|p| Val::U32(f(p.as_u32(), y.as_u32()))).collect()),
        (x, Val::Vec(ys)) => Val::Vec(ys.iter().map(|q| Val::U32(f(x.as_u32(), q.as_u32()))).collect()),
        _ => Val::U32(f(a.as_u32(), b.as_u32())),
    }
}

fn un_u(a: &Val, f: impl Fn(u32) -> u32) -> Val {
    match a {
        Val::Vec(xs) => Val::Vec(xs.iter().map(|p| Val::U32(f(p.as_u32()))).collect()),
        _ => Val::U32(f(a.as_u32())),
    }
}

fn bin_b(a: &Val, b: &Val, f: impl Fn(bool, bool) -> bool) -> Val {
    match (a, b) {
        (Val::Vec(xs), Val::Vec(ys)) => {
            Val::Vec(xs.iter().zip(ys).map(|(p, q)| Val::Bool(f(p.as_bool(), q.as_bool()))).collect())
        }
        _ => Val::Bool(f(a.as_bool(), b.as_bool())),
    }
}

fn cmp_u(a: &Val, b: &Val, f: impl Fn(u32, u32) -> bool) -> Val {
    match (a, b) {
        (Val::Vec(xs), Val::Vec(ys)) => {
            Val::Vec(xs.iter().zip(ys).map(|(p, q)| Val::Bool(f(p.as_u32(), q.as_u32()))).collect())
        }
        _ => Val::Bool(f(a.as_u32(), b.as_u32())),
    }
}

fn cmp_f(a: &Val, b: &Val, f: impl Fn(f32, f32) -> bool) -> Val {
    match (a, b) {
        (Val::Vec(xs), Val::Vec(ys)) => {
            Val::Vec(xs.iter().zip(ys).map(|(p, q)| Val::Bool(f(p.as_f32(), q.as_f32()))).collect())
        }
        _ => Val::Bool(f(a.as_f32(), b.as_f32())),
    }
}

fn compute_array_length(pm: &ParsedMod, ptr: &Val, struct_ty: u32, field: u32, env: &DispatchEnv) -> u32 {
    let field_off = pm.member_offset(struct_ty, field).unwrap_or(0) as usize;
    let arr_ty = pm.types.get(&struct_ty).and_then(|t| t.ops.get(1 + field as usize).copied()).unwrap_or(0);
    let elem_ty = pm.types.get(&arr_ty).and_then(|t| t.ops.get(1).copied()).unwrap_or(0);
    let stride = pm
        .dec_u32(arr_ty, spirv::DEC_ARRAY_STRIDE)
        .unwrap_or_else(|| byte_size(&pm.types, elem_ty))
        .max(1) as usize;
    match ptr {
        Val::Ptr(Ptr::Buffer { set, binding, offset, .. }) => {
            let total = env.get_buffer(*set, *binding).len();
            let start = (*offset as usize).saturating_add(field_off);
            (total.saturating_sub(start) / stride) as u32
        }
        _ => 0,
    }
}
