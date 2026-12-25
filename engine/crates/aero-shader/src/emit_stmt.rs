//! Structured control-flow statement lowering (`if`, `while`, `do`, `for`, `switch`, locals).
use crate::ast::{Stmt, VarDecl};
use crate::const_eval::eval_const;
use crate::emit::{Emitter, LoopTarget, VarSym};
use crate::reflect::ScalarKind;
use crate::spirv;
use crate::types::SemType;

impl<'a> Emitter<'a> {
    pub fn emit_stmt(&mut self, stmt: &Stmt) {
        if !self.has_open_block() {
            return;
        }
        match stmt {
            Stmt::Empty => {}
            Stmt::Block(stmts) => {
                self.push_scope();
                for s in stmts {
                    self.emit_stmt(s);
                }
                self.pop_scope();
            }
            Stmt::Var(v) => self.emit_local_var(v),
            Stmt::Expr(e) => {
                let _ = self.emit_expr(e);
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                let cval = self.emit_rvalue(cond);
                let cbool = self.coerce_bool(cval);
                let then_bb = self.new_block();
                let merge_bb = self.new_block();
                let else_bb = if else_body.is_some() { self.new_block() } else { merge_bb };
                let merge_id = self.block_id(merge_bb);
                let then_id = self.block_id(then_bb);
                let else_id = self.block_id(else_bb);
                self.emit_void(spirv::OP_SELECTION_MERGE, vec![merge_id, 0]);
                self.emit_void(spirv::OP_BRANCH_CONDITIONAL, vec![cbool, then_id, else_id]);

                self.switch_block(then_bb);
                self.emit_stmt(then_body);
                if self.has_open_block() {
                    self.emit_void(spirv::OP_BRANCH, vec![merge_id]);
                }

                if let Some(eb) = else_body {
                    self.switch_block(else_bb);
                    self.emit_stmt(eb);
                    if self.has_open_block() {
                        self.emit_void(spirv::OP_BRANCH, vec![merge_id]);
                    }
                }
                self.switch_block(merge_bb);
            }
            Stmt::While { cond, body, .. } => {
                let header_bb = self.new_block();
                let body_bb = self.new_block();
                let cont_bb = self.new_block();
                let merge_bb = self.new_block();
                let (hid, bid, cid, mid) = (
                    self.block_id(header_bb),
                    self.block_id(body_bb),
                    self.block_id(cont_bb),
                    self.block_id(merge_bb),
                );
                self.emit_void(spirv::OP_BRANCH, vec![hid]);
                self.switch_block(header_bb);
                self.emit_void(spirv::OP_LOOP_MERGE, vec![mid, cid, 0]);
                let check_bb = self.new_block();
                let check_id = self.block_id(check_bb);
                self.emit_void(spirv::OP_BRANCH, vec![check_id]);

                self.switch_block(check_bb);
                let cval = self.emit_rvalue(cond);
                let cbool = self.coerce_bool(cval);
                self.emit_void(spirv::OP_BRANCH_CONDITIONAL, vec![cbool, bid, mid]);

                self.loops.push(LoopTarget { merge_bb, cont_bb: Some(cont_bb) });
                self.switch_block(body_bb);
                self.emit_stmt(body);
                if self.has_open_block() {
                    self.emit_void(spirv::OP_BRANCH, vec![cid]);
                }
                self.loops.pop();

                self.switch_block(cont_bb);
                self.emit_void(spirv::OP_BRANCH, vec![hid]);
                self.switch_block(merge_bb);
            }
            Stmt::DoWhile { body, cond, .. } => {
                let header_bb = self.new_block();
                let body_bb = self.new_block();
                let cont_bb = self.new_block();
                let merge_bb = self.new_block();
                let (hid, bid, cid, mid) = (
                    self.block_id(header_bb),
                    self.block_id(body_bb),
                    self.block_id(cont_bb),
                    self.block_id(merge_bb),
                );
                self.emit_void(spirv::OP_BRANCH, vec![hid]);
                self.switch_block(header_bb);
                self.emit_void(spirv::OP_LOOP_MERGE, vec![mid, cid, 0]);
                self.emit_void(spirv::OP_BRANCH, vec![bid]);

                self.loops.push(LoopTarget { merge_bb, cont_bb: Some(cont_bb) });
                self.switch_block(body_bb);
                self.emit_stmt(body);
                if self.has_open_block() {
                    self.emit_void(spirv::OP_BRANCH, vec![cid]);
                }
                self.loops.pop();

                self.switch_block(cont_bb);
                let cval = self.emit_rvalue(cond);
                let cbool = self.coerce_bool(cval);
                self.emit_void(spirv::OP_BRANCH_CONDITIONAL, vec![cbool, hid, mid]);
                self.switch_block(merge_bb);
            }
            Stmt::For { init, cond, step, body, .. } => {
                self.push_scope();
                if let Some(i) = init {
                    self.emit_stmt(i);
                }
                let header_bb = self.new_block();
                let check_bb = self.new_block();
                let body_bb = self.new_block();
                let cont_bb = self.new_block();
                let merge_bb = self.new_block();
                let (hid, chkid, bid, cid, mid) = (
                    self.block_id(header_bb),
                    self.block_id(check_bb),
                    self.block_id(body_bb),
                    self.block_id(cont_bb),
                    self.block_id(merge_bb),
                );
                self.emit_void(spirv::OP_BRANCH, vec![hid]);
                self.switch_block(header_bb);
                self.emit_void(spirv::OP_LOOP_MERGE, vec![mid, cid, 0]);
                self.emit_void(spirv::OP_BRANCH, vec![chkid]);

                self.switch_block(check_bb);
                if let Some(c) = cond {
                    let cval = self.emit_rvalue(c);
                    let cbool = self.coerce_bool(cval);
                    self.emit_void(spirv::OP_BRANCH_CONDITIONAL, vec![cbool, bid, mid]);
                } else {
                    self.emit_void(spirv::OP_BRANCH, vec![bid]);
                }

                self.loops.push(LoopTarget { merge_bb, cont_bb: Some(cont_bb) });
                self.switch_block(body_bb);
                self.emit_stmt(body);
                if self.has_open_block() {
                    self.emit_void(spirv::OP_BRANCH, vec![cid]);
                }
                self.loops.pop();

                self.switch_block(cont_bb);
                if let Some(st) = step {
                    let _ = self.emit_expr(st);
                }
                if self.has_open_block() {
                    self.emit_void(spirv::OP_BRANCH, vec![hid]);
                }
                self.switch_block(merge_bb);
                self.pop_scope();
            }
            Stmt::Switch { expr, cases, span } => {
                let sel = self.emit_rvalue(expr);
                let merge_bb = self.new_block();
                let merge_id = self.block_id(merge_bb);
                let mut case_bbs = Vec::with_capacity(cases.len());
                let mut default_bb = merge_bb;
                let mut targets = Vec::new();
                for c in cases {
                    let bb = self.new_block();
                    let bid = self.block_id(bb);
                    case_bbs.push(bb);
                    match &c.value {
                        None => default_bb = bb,
                        Some(val_e) => {
                            let lit = eval_const(val_e, &self.const_env)
                                .and_then(|v| v.as_u32())
                                .unwrap_or_else(|| {
                                    self.err(*span, "switch case must be constant int".into());
                                    0
                                });
                            targets.push(lit);
                            targets.push(bid);
                        }
                    }
                }
                let mut ops = vec![sel.id, self.block_id(default_bb)];
                ops.extend_from_slice(&targets);
                self.emit_void(spirv::OP_SELECTION_MERGE, vec![merge_id, 0]);
                self.emit_void(spirv::OP_SWITCH, ops);

                let prev_cont = self.loops.last().and_then(|l| l.cont_bb);
                self.loops.push(LoopTarget { merge_bb, cont_bb: prev_cont });
                self.push_scope();
                for (i, c) in cases.iter().enumerate() {
                    self.switch_block(case_bbs[i]);
                    for s in &c.stmts {
                        self.emit_stmt(s);
                    }
                    if self.has_open_block() {
                        let next = if i + 1 < case_bbs.len() {
                            self.block_id(case_bbs[i + 1])
                        } else {
                            merge_id
                        };
                        self.emit_void(spirv::OP_BRANCH, vec![next]);
                    }
                }
                self.pop_scope();
                self.loops.pop();
                self.switch_block(merge_bb);
            }
            Stmt::Break(sp) => {
                if let Some(target) = self.loops.last() {
                    let mid = self.block_id(target.merge_bb);
                    self.emit_void(spirv::OP_BRANCH, vec![mid]);
                } else {
                    self.err(*sp, "'break' outside loop or switch".into());
                }
            }
            Stmt::Continue(sp) => {
                if let Some(cont) = self.loops.last().and_then(|l| l.cont_bb) {
                    let cid = self.block_id(cont);
                    self.emit_void(spirv::OP_BRANCH, vec![cid]);
                } else {
                    self.err(*sp, "'continue' outside loop".into());
                }
            }
            Stmt::Return(expr, _) => {
                if let Some(e) = expr {
                    let val = self.emit_rvalue(e);
                    let ret_ty = self.cur_ret_ty.clone();
                    let coerced = self.coerce_to(val, &ret_ty);
                    self.emit_void(spirv::OP_RETURN_VALUE, vec![coerced]);
                } else {
                    self.emit_void(spirv::OP_RETURN, Vec::new());
                }
            }
            Stmt::Discard(_) => {
                self.emit_void(spirv::OP_KILL, Vec::new());
            }
        }
    }

    fn emit_local_var(&mut self, v: &VarDecl) {
        let mut sem = self.resolve_type_spec(&v.ty, &v.dims, &v.qual);
        if let Some(init) = &v.init {
            sem = crate::emit_decl::infer_array_len(sem, init);
        }
        if v.qual.is_const {
            if let Some(init) = &v.init {
                if let Some(cv) = eval_const(init, &self.const_env) {
                    self.const_env.insert(v.name.clone(), cv.clone());
                    let cid = self.emit_const_val(&sem, &cv);
                    self.define_var(
                        v.name.clone(),
                        VarSym {
                            ty: sem,
                            ptr_id: 0,
                            ptr_ty: 0,
                            storage: spirv::SC_FUNCTION,
                            const_id: Some(cid),
                            align: 0,
                            non_uniform: false,
                        },
                    );
                    return;
                }
                if let Some(cid) = self.try_emit_const_expr(&sem, init) {
                    self.define_var(
                        v.name.clone(),
                        VarSym {
                            ty: sem,
                            ptr_id: 0,
                            ptr_ty: 0,
                            storage: spirv::SC_FUNCTION,
                            const_id: Some(cid),
                            align: 0,
                            non_uniform: false,
                        },
                    );
                    return;
                }
            }
        }
        if matches!(
            sem,
            SemType::AccelStruct | SemType::Sampler { .. } | SemType::SampledImage { .. } | SemType::Image { .. }
        ) {
            if let Some(init) = &v.init {
                let (rv, nu) = self.emit_init_value(init, &sem);
                self.define_var(
                    v.name.clone(),
                    VarSym {
                        ty: sem,
                        ptr_id: 0,
                        ptr_ty: 0,
                        storage: spirv::SC_FUNCTION,
                        const_id: Some(rv),
                        align: 0,
                        non_uniform: nu,
                    },
                );
                return;
            }
        }
        let spv_ty = self.lower_type(&sem, None);
        let (ptr_id, ptr_ty) = self.alloc_local(spv_ty, &v.name);
        let mut non_uniform = false;
        if let Some(init) = &v.init {
            let (rv, nu) = self.emit_init_value(init, &sem);
            non_uniform = nu;
            let adapted = self.adapt_composite_type(rv, &sem, spv_ty);
            self.emit_void(spirv::OP_STORE, vec![ptr_id, adapted]);
        }
        self.define_var(
            v.name.clone(),
            VarSym {
                ty: sem,
                ptr_id,
                ptr_ty,
                storage: spirv::SC_FUNCTION,
                const_id: None,
                align: 0,
                non_uniform,
            },
        );
    }

    fn emit_init_value(&mut self, init: &crate::ast::Expr, expected: &SemType) -> (u32, bool) {
        if let crate::ast::ExprKind::InitList(items) = &init.kind {
            let mut ids = Vec::with_capacity(items.len());
            match expected {
                SemType::Array { elem, .. } => {
                    for it in items {
                        ids.push(self.emit_init_value(it, elem).0);
                    }
                }
                SemType::Struct(idx) => {
                    let fields = self.structs[*idx].fields.clone();
                    for (i, it) in items.iter().enumerate() {
                        let fty = fields.get(i).map(|f| f.ty.clone()).unwrap_or(SemType::Scalar(ScalarKind::F32));
                        ids.push(self.emit_init_value(it, &fty).0);
                    }
                }
                SemType::Vec { scalar, .. } => {
                    let elem = SemType::Scalar(*scalar);
                    for it in items {
                        ids.push(self.emit_init_value(it, &elem).0);
                    }
                }
                _ => {
                    if let Some(first) = items.first() {
                        return self.emit_init_value(first, expected);
                    }
                }
            }
            let ty_id = self.lower_type(expected, None);
            return (self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, ty_id, ids), false);
        }
        let val = self.emit_rvalue(init);
        let nu = val.non_uniform;
        (self.coerce_to(val, expected), nu)
    }

    fn coerce_bool(&mut self, val: crate::emit::Val) -> u32 {
        if val.ty == SemType::Scalar(ScalarKind::Bool) {
            val.id
        } else {
            self.coerce_to(val, &SemType::Scalar(ScalarKind::Bool))
        }
    }
}
