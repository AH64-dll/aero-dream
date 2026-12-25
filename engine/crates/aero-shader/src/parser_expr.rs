//! Precedence-climbing expression parser for GLSL 4.60.
use crate::ast::*;
use crate::lexer::{token_text, TokKind};
use crate::parser::Parser;

const MAX_EXPR_DEPTH: usize = 128;

impl<'a> Parser<'a> {
    pub(crate) fn parse_expr(&mut self) -> Expr {
        self.parse_assign(0)
    }

    pub(crate) fn parse_init_expr(&mut self) -> Expr {
        if self.at(&TokKind::LBrace) {
            let sp = self.span();
            self.bump();
            let mut items = Vec::new();
            while !self.eof() && !self.at(&TokKind::RBrace) {
                items.push(self.parse_init_expr());
                if !self.eat(&TokKind::Comma) {
                    break;
                }
            }
            self.expect(&TokKind::RBrace, "'}' closing initializer list");
            return Expr { kind: ExprKind::InitList(items), span: sp };
        }
        self.parse_assign(0)
    }

    fn parse_assign(&mut self, depth: usize) -> Expr {
        if depth > MAX_EXPR_DEPTH {
            let sp = self.span();
            self.err(sp, "expression nesting limit exceeded".into());
            return Expr { kind: ExprKind::IntLit(0, crate::lexer::NumSuffix::None), span: sp };
        }
        let lhs = self.parse_ternary(depth + 1);
        let op = match self.peek() {
            Some(TokKind::Eq) => Some(AssignOp::Set),
            Some(TokKind::PlusEq) => Some(AssignOp::Add),
            Some(TokKind::MinusEq) => Some(AssignOp::Sub),
            Some(TokKind::StarEq) => Some(AssignOp::Mul),
            Some(TokKind::SlashEq) => Some(AssignOp::Div),
            Some(TokKind::PercentEq) => Some(AssignOp::Mod),
            Some(TokKind::ShlEq) => Some(AssignOp::Shl),
            Some(TokKind::ShrEq) => Some(AssignOp::Shr),
            Some(TokKind::AmpEq) => Some(AssignOp::And),
            Some(TokKind::PipeEq) => Some(AssignOp::Or),
            Some(TokKind::CaretEq) => Some(AssignOp::Xor),
            _ => None,
        };
        if let Some(op) = op {
            let sp = self.span();
            self.bump();
            let rhs = self.parse_assign(depth + 1);
            return Expr {
                kind: ExprKind::Assign { op, lhs: Box::new(lhs), rhs: Box::new(rhs) },
                span: sp,
            };
        }
        lhs
    }

    fn parse_ternary(&mut self, depth: usize) -> Expr {
        let cond = self.parse_bin(depth, 1);
        if self.at(&TokKind::Question) {
            let sp = self.span();
            self.bump();
            let then_e = self.parse_assign(depth + 1);
            self.expect(&TokKind::Colon, "':' in ternary expression");
            let else_e = self.parse_ternary(depth + 1);
            return Expr {
                kind: ExprKind::Ternary {
                    cond: Box::new(cond),
                    then_e: Box::new(then_e),
                    else_e: Box::new(else_e),
                },
                span: sp,
            };
        }
        cond
    }

    fn parse_bin(&mut self, depth: usize, min_prec: u8) -> Expr {
        if depth > MAX_EXPR_DEPTH {
            let sp = self.span();
            self.err(sp, "expression nesting limit exceeded".into());
            return Expr { kind: ExprKind::IntLit(0, crate::lexer::NumSuffix::None), span: sp };
        }
        let mut lhs = self.parse_unary(depth + 1);
        while let Some((op, prec)) = bin_op_prec(self.peek()) {
            if prec < min_prec {
                break;
            }
            let sp = self.span();
            self.bump();
            let rhs = self.parse_bin(depth + 1, prec + 1);
            lhs = Expr {
                kind: ExprKind::Binary { op, lhs: Box::new(lhs), rhs: Box::new(rhs) },
                span: sp,
            };
        }
        lhs
    }

    fn parse_unary(&mut self, depth: usize) -> Expr {
        let sp = self.span();
        let op = match self.peek() {
            Some(TokKind::Plus) => Some(UnaryOp::Pos),
            Some(TokKind::Minus) => Some(UnaryOp::Neg),
            Some(TokKind::Bang) => Some(UnaryOp::Not),
            Some(TokKind::Tilde) => Some(UnaryOp::BitNot),
            Some(TokKind::PlusPlus) => Some(UnaryOp::Inc),
            Some(TokKind::MinusMinus) => Some(UnaryOp::Dec),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            let inner = self.parse_unary(depth + 1);
            return Expr { kind: ExprKind::Unary { op, expr: Box::new(inner) }, span: sp };
        }
        self.parse_postfix(depth)
    }

    fn parse_postfix(&mut self, depth: usize) -> Expr {
        let mut expr = self.parse_primary(depth);
        loop {
            match self.peek() {
                Some(TokKind::LParen) => {
                    let sp = self.span();
                    let args = self.parse_call_args();
                    expr = Expr { kind: ExprKind::Call { callee: Box::new(expr), args }, span: sp };
                }
                Some(TokKind::LBracket) => {
                    let sp = self.span();
                    self.bump();
                    let index = self.parse_expr();
                    self.expect(&TokKind::RBracket, "']'");
                    expr = Expr {
                        kind: ExprKind::Index { base: Box::new(expr), index: Box::new(index) },
                        span: sp,
                    };
                }
                Some(TokKind::Dot) => {
                    let sp = self.span();
                    self.bump();
                    let name = self.expect_ident("member name after '.'");
                    expr = Expr { kind: ExprKind::Member { base: Box::new(expr), name }, span: sp };
                }
                Some(TokKind::PlusPlus) => {
                    let sp = self.span();
                    self.bump();
                    expr = Expr {
                        kind: ExprKind::Postfix { op: UnaryOp::Inc, expr: Box::new(expr) },
                        span: sp,
                    };
                }
                Some(TokKind::MinusMinus) => {
                    let sp = self.span();
                    self.bump();
                    expr = Expr {
                        kind: ExprKind::Postfix { op: UnaryOp::Dec, expr: Box::new(expr) },
                        span: sp,
                    };
                }
                _ => break,
            }
        }
        expr
    }

    fn parse_primary(&mut self, depth: usize) -> Expr {
        let sp = self.span();
        match self.peek().cloned() {
            Some(TokKind::IntLit(v, suf)) => {
                self.bump();
                Expr { kind: ExprKind::IntLit(v, suf), span: sp }
            }
            Some(TokKind::FloatLit(v, suf)) => {
                self.bump();
                Expr { kind: ExprKind::FloatLit(v, suf), span: sp }
            }
            Some(TokKind::LParen) => {
                self.bump();
                let inner = self.parse_assign(depth + 1);
                self.expect(&TokKind::RParen, "')'");
                inner
            }
            Some(TokKind::Ident(name)) => {
                if name == "true" {
                    self.bump();
                    return Expr { kind: ExprKind::BoolLit(true), span: sp };
                }
                if name == "false" {
                    self.bump();
                    return Expr { kind: ExprKind::BoolLit(false), span: sp };
                }
                if name == "nonuniformEXT" && self.peek_at(1) == Some(&TokKind::LParen) {
                    self.bump();
                    self.bump();
                    let inner = self.parse_assign(depth + 1);
                    self.expect(&TokKind::RParen, "')' after nonuniformEXT");
                    return Expr { kind: ExprKind::NonUniform(Box::new(inner)), span: sp };
                }
                if self.is_type_name(&name) && self.looks_like_ctor() {
                    let ty = self.parse_type_spec();
                    let args = self.parse_call_args();
                    return Expr { kind: ExprKind::Ctor { ty, args }, span: sp };
                }
                self.bump();
                Expr { kind: ExprKind::Ident(name), span: sp }
            }
            Some(other) => {
                let txt = token_text(&other);
                self.err(sp, format!("expected expression, found '{txt}'"));
                self.bump();
                Expr { kind: ExprKind::IntLit(0, crate::lexer::NumSuffix::None), span: sp }
            }
            None => {
                self.err(sp, "expected expression, found end of file".into());
                Expr { kind: ExprKind::IntLit(0, crate::lexer::NumSuffix::None), span: sp }
            }
        }
    }

    fn looks_like_ctor(&self) -> bool {
        let mut i = 1usize;
        while self.peek_at(i) == Some(&TokKind::LBracket) {
            let mut depth = 1i32;
            i += 1;
            while i < 2048 && depth > 0 {
                match self.peek_at(i) {
                    Some(TokKind::LBracket) => depth += 1,
                    Some(TokKind::RBracket) => depth -= 1,
                    None => return false,
                    _ => {}
                }
                i += 1;
            }
        }
        self.peek_at(i) == Some(&TokKind::LParen)
    }

    pub(crate) fn parse_call_args(&mut self) -> Vec<Expr> {
        self.expect(&TokKind::LParen, "'('");
        let mut args = Vec::new();
        while !self.eof() && !self.at(&TokKind::RParen) {
            args.push(self.parse_assign(0));
            if !self.eat(&TokKind::Comma) {
                break;
            }
        }
        self.expect(&TokKind::RParen, "')'");
        args
    }
}

fn bin_op_prec(tok: Option<&TokKind>) -> Option<(BinOp, u8)> {
    match tok {
        Some(TokKind::PipePipe) => Some((BinOp::LogOr, 1)),
        Some(TokKind::CaretCaret) => Some((BinOp::LogXor, 2)),
        Some(TokKind::AmpAmp) => Some((BinOp::LogAnd, 3)),
        Some(TokKind::Pipe) => Some((BinOp::BitOr, 4)),
        Some(TokKind::Caret) => Some((BinOp::BitXor, 5)),
        Some(TokKind::Amp) => Some((BinOp::BitAnd, 6)),
        Some(TokKind::EqEq) => Some((BinOp::Eq, 7)),
        Some(TokKind::NotEq) => Some((BinOp::Ne, 7)),
        Some(TokKind::Lt) => Some((BinOp::Lt, 8)),
        Some(TokKind::Gt) => Some((BinOp::Gt, 8)),
        Some(TokKind::LtEq) => Some((BinOp::Le, 8)),
        Some(TokKind::GtEq) => Some((BinOp::Ge, 8)),
        Some(TokKind::Shl) => Some((BinOp::Shl, 9)),
        Some(TokKind::Shr) => Some((BinOp::Shr, 9)),
        Some(TokKind::Plus) => Some((BinOp::Add, 10)),
        Some(TokKind::Minus) => Some((BinOp::Sub, 10)),
        Some(TokKind::Star) => Some((BinOp::Mul, 11)),
        Some(TokKind::Slash) => Some((BinOp::Div, 11)),
        Some(TokKind::Percent) => Some((BinOp::Mod, 11)),
        _ => None,
    }
}
