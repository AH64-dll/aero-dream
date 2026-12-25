//! Compile-time constant expression evaluation for GLSL array sizes, `const`, and switch labels.
use crate::ast::{BinOp, Expr, ExprKind, UnaryOp};
use crate::reflect::ScalarKind;
use crate::types::SemType;
use std::collections::BTreeMap;

/// Evaluated compile-time constant value.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstVal {
    Bool(bool),
    Int(i64, ScalarKind),
    Uint(u64, ScalarKind),
    Float(f64, ScalarKind),
}

impl ConstVal {
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            ConstVal::Int(v, _) => Some(*v),
            ConstVal::Uint(v, _) => Some(*v as i64),
            ConstVal::Bool(b) => Some(if *b { 1 } else { 0 }),
            ConstVal::Float(f, _) => Some(*f as i64),
        }
    }

    pub fn as_u32(&self) -> Option<u32> {
        self.as_i64().map(|v| v as u32)
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            ConstVal::Float(f, _) => Some(*f),
            ConstVal::Int(v, _) => Some(*v as f64),
            ConstVal::Uint(v, _) => Some(*v as f64),
            ConstVal::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        }
    }
}

/// Evaluate a GLSL AST expression using known compile-time constants.
pub fn eval_const(expr: &Expr, env: &BTreeMap<String, ConstVal>) -> Option<ConstVal> {
    match &expr.kind {
        ExprKind::BoolLit(b) => Some(ConstVal::Bool(*b)),
        ExprKind::IntLit(v, suf) => {
            use crate::lexer::NumSuffix::*;
            match suf {
                U => Some(ConstVal::Uint(*v, ScalarKind::U32)),
                U64 => Some(ConstVal::Uint(*v, ScalarKind::U64)),
                I64 => Some(ConstVal::Int(*v as i64, ScalarKind::I64)),
                U16 => Some(ConstVal::Uint(*v, ScalarKind::U16)),
                I16 => Some(ConstVal::Int(*v as i64, ScalarKind::I16)),
                U8 => Some(ConstVal::Uint(*v, ScalarKind::U8)),
                I8 => Some(ConstVal::Int(*v as i64, ScalarKind::I8)),
                _ => Some(ConstVal::Int(*v as i64, ScalarKind::I32)),
            }
        }
        ExprKind::FloatLit(f, suf) => {
            use crate::lexer::NumSuffix::*;
            let sk = match suf {
                F64 => ScalarKind::F64,
                F16 => ScalarKind::F16,
                _ => ScalarKind::F32,
            };
            Some(ConstVal::Float(*f, sk))
        }
        ExprKind::Ident(name) => env.get(name).cloned(),
        ExprKind::Unary { op, expr } => {
            let v = eval_const(expr, env)?;
            eval_unary(*op, v)
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let a = eval_const(lhs, env)?;
            let b = eval_const(rhs, env)?;
            eval_binary(*op, a, b)
        }
        ExprKind::Ternary { cond, then_e, else_e } => {
            let c = eval_const(cond, env)?;
            if c.as_i64()? != 0 {
                eval_const(then_e, env)
            } else {
                eval_const(else_e, env)
            }
        }
        ExprKind::Ctor { ty, args } => {
            let sem = SemType::from_builtin(&ty.name, None)?;
            match (sem, args.len()) {
                (SemType::Scalar(sk), 1) => {
                    let v = eval_const(&args[0], env)?;
                    cast_scalar(&v, sk)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn cast_scalar(v: &ConstVal, sk: ScalarKind) -> Option<ConstVal> {
    match sk {
        ScalarKind::Bool => Some(ConstVal::Bool(v.as_i64()? != 0)),
        ScalarKind::I8 | ScalarKind::I16 | ScalarKind::I32 | ScalarKind::I64 => {
            Some(ConstVal::Int(v.as_i64()?, sk))
        }
        ScalarKind::U8 | ScalarKind::U16 | ScalarKind::U32 | ScalarKind::U64 => {
            Some(ConstVal::Uint(v.as_i64()? as u64, sk))
        }
        ScalarKind::F16 | ScalarKind::F32 | ScalarKind::F64 => {
            Some(ConstVal::Float(v.as_f64()?, sk))
        }
    }
}

fn eval_unary(op: UnaryOp, v: ConstVal) -> Option<ConstVal> {
    match op {
        UnaryOp::Pos => Some(v),
        UnaryOp::Neg => match v {
            ConstVal::Int(x, sk) => Some(ConstVal::Int(x.wrapping_neg(), sk)),
            ConstVal::Uint(x, sk) => Some(ConstVal::Uint(x.wrapping_neg(), sk)),
            ConstVal::Float(x, sk) => Some(ConstVal::Float(-x, sk)),
            _ => None,
        },
        UnaryOp::Not => Some(ConstVal::Bool(v.as_i64()? == 0)),
        UnaryOp::BitNot => match v {
            ConstVal::Int(x, sk) => Some(ConstVal::Int(!x, sk)),
            ConstVal::Uint(x, sk) => Some(ConstVal::Uint(!x, sk)),
            _ => None,
        },
        _ => None,
    }
}

fn eval_binary(op: BinOp, a: ConstVal, b: ConstVal) -> Option<ConstVal> {
    if matches!(a, ConstVal::Float(_, _)) || matches!(b, ConstVal::Float(_, _)) {
        let (x, y) = (a.as_f64()?, b.as_f64()?);
        let sk = match (&a, &b) {
            (ConstVal::Float(_, s), _) | (_, ConstVal::Float(_, s)) => *s,
            _ => ScalarKind::F32,
        };
        return match op {
            BinOp::Add => Some(ConstVal::Float(x + y, sk)),
            BinOp::Sub => Some(ConstVal::Float(x - y, sk)),
            BinOp::Mul => Some(ConstVal::Float(x * y, sk)),
            BinOp::Div => Some(ConstVal::Float(x / y, sk)),
            BinOp::Eq => Some(ConstVal::Bool(x == y)),
            BinOp::Ne => Some(ConstVal::Bool(x != y)),
            BinOp::Lt => Some(ConstVal::Bool(x < y)),
            BinOp::Le => Some(ConstVal::Bool(x <= y)),
            BinOp::Gt => Some(ConstVal::Bool(x > y)),
            BinOp::Ge => Some(ConstVal::Bool(x >= y)),
            _ => None,
        };
    }
    let unsigned = matches!(a, ConstVal::Uint(_, _)) || matches!(b, ConstVal::Uint(_, _));
    let (x, y) = (a.as_i64()?, b.as_i64()?);
    let sk = match (&a, &b) {
        (ConstVal::Uint(_, s), _) | (_, ConstVal::Uint(_, s)) => *s,
        (ConstVal::Int(_, s), _) => *s,
        _ => ScalarKind::I32,
    };
    let wrap_i = |v: i64| {
        if unsigned { ConstVal::Uint(v as u64, sk) } else { ConstVal::Int(v, sk) }
    };
    match op {
        BinOp::Add => Some(wrap_i(x.wrapping_add(y))),
        BinOp::Sub => Some(wrap_i(x.wrapping_sub(y))),
        BinOp::Mul => Some(wrap_i(x.wrapping_mul(y))),
        BinOp::Div if y != 0 => {
            if unsigned {
                Some(ConstVal::Uint((x as u64) / (y as u64), sk))
            } else {
                Some(ConstVal::Int(x.wrapping_div(y), sk))
            }
        }
        BinOp::Mod if y != 0 => {
            if unsigned {
                Some(ConstVal::Uint((x as u64) % (y as u64), sk))
            } else {
                Some(ConstVal::Int(x.wrapping_rem(y), sk))
            }
        }
        BinOp::Shl => Some(wrap_i(x.wrapping_shl(y as u32))),
        BinOp::Shr => {
            if unsigned {
                Some(ConstVal::Uint((x as u64).wrapping_shr(y as u32), sk))
            } else {
                Some(ConstVal::Int(x.wrapping_shr(y as u32), sk))
            }
        }
        BinOp::BitAnd => Some(wrap_i(x & y)),
        BinOp::BitOr => Some(wrap_i(x | y)),
        BinOp::BitXor => Some(wrap_i(x ^ y)),
        BinOp::Eq => Some(ConstVal::Bool(x == y)),
        BinOp::Ne => Some(ConstVal::Bool(x != y)),
        BinOp::Lt => Some(ConstVal::Bool(if unsigned { (x as u64) < (y as u64) } else { x < y })),
        BinOp::Le => Some(ConstVal::Bool(if unsigned { (x as u64) <= (y as u64) } else { x <= y })),
        BinOp::Gt => Some(ConstVal::Bool(if unsigned { (x as u64) > (y as u64) } else { x > y })),
        BinOp::Ge => Some(ConstVal::Bool(if unsigned { (x as u64) >= (y as u64) } else { x >= y })),
        BinOp::LogAnd => Some(ConstVal::Bool(x != 0 && y != 0)),
        BinOp::LogOr => Some(ConstVal::Bool(x != 0 || y != 0)),
        BinOp::LogXor => Some(ConstVal::Bool((x != 0) != (y != 0))),
        _ => None,
    }
}
