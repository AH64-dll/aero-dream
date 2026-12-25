//! Immutability analysis for dominator CSE across PushConstant, Uniform, and readonly PSB loads.
use crate::ir::{ConstDef, Func, Module, TypeDef};
use crate::spirv;
use std::collections::{BTreeMap, BTreeSet};

/// Pointers rooted in `PushConstant` / `Uniform` storage (or `NonWritable` `buffer_reference`
/// chains when `func` performs no non-local memory writes, atomics, barriers, or calls).
pub(crate) fn find_immutable_ptrs(func: &Func, module: &Module) -> BTreeSet<u32> {
    let mut immut = BTreeSet::new();
    for g in &module.globals {
        if g.storage == spirv::SC_PUSH_CONSTANT || g.storage == spirv::SC_UNIFORM {
            immut.insert(g.id);
        }
    }
    let mut local_ptrs = BTreeSet::new();
    if let Some(entry) = func.blocks.first() {
        for inst in &entry.insts {
            if inst.op == spirv::OP_VARIABLE && inst.ops.first() == Some(&spirv::SC_FUNCTION) {
                local_ptrs.insert(inst.id);
            }
        }
    }
    let mut changed_local = true;
    while changed_local {
        changed_local = false;
        for b in &func.blocks {
            for inst in &b.insts {
                if matches!(inst.op, spirv::OP_ACCESS_CHAIN | spirv::OP_IN_BOUNDS_ACCESS_CHAIN)
                    && inst.ops.first().is_some_and(|p| local_ptrs.contains(p))
                    && local_ptrs.insert(inst.id)
                {
                    changed_local = true;
                }
            }
        }
    }
    let may_alias_write = func.blocks.iter().flat_map(|b| &b.insts).any(|inst| match inst.op {
        spirv::OP_STORE => inst.ops.first().is_none_or(|p| !local_ptrs.contains(p)),
        spirv::OP_CONTROL_BARRIER
        | spirv::OP_MEMORY_BARRIER
        | spirv::OP_FUNCTION_CALL
        | spirv::OP_ATOMIC_STORE
        | spirv::OP_ATOMIC_EXCHANGE
        | spirv::OP_ATOMIC_COMPARE_EXCHANGE
        | spirv::OP_ATOMIC_I_ADD
        | spirv::OP_ATOMIC_I_SUB
        | spirv::OP_ATOMIC_S_MIN
        | spirv::OP_ATOMIC_U_MIN
        | spirv::OP_ATOMIC_S_MAX
        | spirv::OP_ATOMIC_U_MAX
        | spirv::OP_ATOMIC_AND
        | spirv::OP_ATOMIC_OR
        | spirv::OP_ATOMIC_XOR => true,
        _ => false,
    });
    let mut nw_members = BTreeSet::new();
    if !may_alias_write {
        for md in &module.member_decorations {
            if md.dec == spirv::DEC_NON_WRITABLE {
                nw_members.insert((md.struct_id, md.member));
            }
        }
    }
    let const_u32: BTreeMap<u32, u32> = module
        .consts
        .iter()
        .filter_map(|(id, c)| match c {
            ConstDef::Scalar { lo, wide: false, .. } => Some((*id, *lo)),
            _ => None,
        })
        .collect();
    let mut non_writable_psb = BTreeSet::new();
    let mut grew = true;
    while grew {
        grew = false;
        for b in &func.blocks {
            for inst in &b.insts {
                if !matches!(inst.op, spirv::OP_ACCESS_CHAIN | spirv::OP_IN_BOUNDS_ACCESS_CHAIN) {
                    continue;
                }
                let Some(&base) = inst.ops.first() else { continue };
                if immut.contains(&base) {
                    if immut.insert(inst.id) {
                        grew = true;
                    }
                    continue;
                }
                if !may_alias_write && inst.ops.len() >= 2 {
                    let Some(TypeDef::Pointer { storage: spirv::SC_PHYSICAL_STORAGE_BUFFER, .. }) =
                        module.type_by_id.get(&inst.ty)
                    else {
                        continue;
                    };
                    if let Some(mut cur_ty) = ptr_pointee(module, func, base) {
                        let mut ok = true;
                        for &idx_id in &inst.ops[1..] {
                            match module.type_by_id.get(&cur_ty).cloned() {
                                Some(TypeDef::Struct { id_tag, members }) => {
                                    let Some(&mi) = const_u32.get(&idx_id) else {
                                        ok = false;
                                        break;
                                    };
                                    if !nw_members.contains(&(id_tag, mi)) {
                                        ok = false;
                                        break;
                                    }
                                    cur_ty = match members.get(mi as usize) {
                                        Some(&m) => m,
                                        None => {
                                            ok = false;
                                            break;
                                        }
                                    };
                                }
                                Some(TypeDef::Array { elem, .. })
                                | Some(TypeDef::RuntimeArray { elem, .. }) => {
                                    ok = ok && non_writable_psb.contains(&base);
                                    cur_ty = elem;
                                }
                                Some(TypeDef::Vector { elem, .. }) => {
                                    cur_ty = elem;
                                }
                                Some(TypeDef::Matrix { col_ty, .. }) => {
                                    cur_ty = col_ty;
                                }
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if ok {
                            non_writable_psb.insert(inst.id);
                            if immut.insert(inst.id) {
                                grew = true;
                            }
                        }
                    }
                }
            }
        }
    }
    immut
}

fn ptr_pointee(module: &Module, func: &Func, ptr_id: u32) -> Option<u32> {
    for b in &func.blocks {
        for inst in &b.insts {
            if inst.id == ptr_id {
                return module.type_of_ptr_pointee(inst.ty);
            }
        }
    }
    None
}
