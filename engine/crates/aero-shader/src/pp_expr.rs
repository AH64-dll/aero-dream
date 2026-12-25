//! Expression evaluator and macro argument utilities for the GLSL preprocessor.
use crate::diag::{Diagnostics, SourceTable, Span};
use crate::lexer::{token_text, TokKind, Token};

/// Split macro invocation arguments starting at the `(` token index.
pub fn parse_macro_args(toks: &[Token], lparen: usize) -> Option<(Vec<Vec<Token>>, usize)> {
    let mut args = Vec::new();
    let mut cur = Vec::new();
    let mut depth = 0i32;
    let mut i = lparen + 1;
    while i < toks.len() {
        match toks[i].kind {
            TokKind::LParen => {
                depth += 1;
                cur.push(toks[i].clone());
            }
            TokKind::RParen => {
                if depth == 0 {
                    args.push(cur);
                    return Some((args, i + 1));
                }
                depth -= 1;
                cur.push(toks[i].clone());
            }
            TokKind::Comma if depth == 0 => {
                args.push(cur);
                cur = Vec::new();
            }
            _ => cur.push(toks[i].clone()),
        }
        i += 1;
    }
    None
}

/// Join tokens with single spaces where the source had whitespace before them.
pub fn join_tokens(toks: &[Token]) -> String {
    let mut s = String::new();
    for (i, t) in toks.iter().enumerate() {
        if i > 0 && t.space_before {
            s.push(' ');
        }
        s.push_str(&token_text(&t.kind));
    }
    s
}

/// Evaluate a macro-expanded `#if`/`#elif` integer constant expression.
pub fn eval_expr(toks: &[Token], sp: Span, sources: &SourceTable, diags: &mut Diagnostics) -> i64 {
    let mut p = PpExpr { toks, pos: 0, sp, sources, diags };
    p.parse_or()
}

struct PpExpr<'a, 'b> {
    toks: &'a [Token],
    pos: usize,
    sp: Span,
    sources: &'b SourceTable,
    diags: &'b mut Diagnostics,
}

impl<'a, 'b> PpExpr<'a, 'b> {
    fn peek(&self) -> Option<&TokKind> {
        self.toks.get(self.pos).map(|t| &t.kind)
    }

    fn parse_or(&mut self) -> i64 {
        let mut v = self.parse_and();
        while self.peek() == Some(&TokKind::PipePipe) {
            self.pos += 1;
            let r = self.parse_and();
            v = if v != 0 || r != 0 { 1 } else { 0 };
        }
        v
    }

    fn parse_and(&mut self) -> i64 {
        let mut v = self.parse_bitor();
        while self.peek() == Some(&TokKind::AmpAmp) {
            self.pos += 1;
            let r = self.parse_bitor();
            v = if v != 0 && r != 0 { 1 } else { 0 };
        }
        v
    }

    fn parse_bitor(&mut self) -> i64 {
        let mut v = self.parse_bitxor();
        while self.peek() == Some(&TokKind::Pipe) {
            self.pos += 1;
            v |= self.parse_bitxor();
        }
        v
    }

    fn parse_bitxor(&mut self) -> i64 {
        let mut v = self.parse_bitand();
        while self.peek() == Some(&TokKind::Caret) {
            self.pos += 1;
            v ^= self.parse_bitand();
        }
        v
    }

    fn parse_bitand(&mut self) -> i64 {
        let mut v = self.parse_eq();
        while self.peek() == Some(&TokKind::Amp) {
            self.pos += 1;
            v &= self.parse_eq();
        }
        v
    }

    fn parse_eq(&mut self) -> i64 {
        let mut v = self.parse_rel();
        loop {
            match self.peek() {
                Some(TokKind::EqEq) => {
                    self.pos += 1;
                    v = if v == self.parse_rel() { 1 } else { 0 };
                }
                Some(TokKind::NotEq) => {
                    self.pos += 1;
                    v = if v != self.parse_rel() { 1 } else { 0 };
                }
                _ => break,
            }
        }
        v
    }

    fn parse_rel(&mut self) -> i64 {
        let mut v = self.parse_shift();
        loop {
            match self.peek() {
                Some(TokKind::Lt) => {
                    self.pos += 1;
                    v = if v < self.parse_shift() { 1 } else { 0 };
                }
                Some(TokKind::Gt) => {
                    self.pos += 1;
                    v = if v > self.parse_shift() { 1 } else { 0 };
                }
                Some(TokKind::LtEq) => {
                    self.pos += 1;
                    v = if v <= self.parse_shift() { 1 } else { 0 };
                }
                Some(TokKind::GtEq) => {
                    self.pos += 1;
                    v = if v >= self.parse_shift() { 1 } else { 0 };
                }
                _ => break,
            }
        }
        v
    }

    fn parse_shift(&mut self) -> i64 {
        let mut v = self.parse_add();
        loop {
            match self.peek() {
                Some(TokKind::Shl) => {
                    self.pos += 1;
                    let r = self.parse_add();
                    v = v.wrapping_shl(r as u32);
                }
                Some(TokKind::Shr) => {
                    self.pos += 1;
                    let r = self.parse_add();
                    v = v.wrapping_shr(r as u32);
                }
                _ => break,
            }
        }
        v
    }

    fn parse_add(&mut self) -> i64 {
        let mut v = self.parse_mul();
        loop {
            match self.peek() {
                Some(TokKind::Plus) => {
                    self.pos += 1;
                    v = v.wrapping_add(self.parse_mul());
                }
                Some(TokKind::Minus) => {
                    self.pos += 1;
                    v = v.wrapping_sub(self.parse_mul());
                }
                _ => break,
            }
        }
        v
    }

    fn parse_mul(&mut self) -> i64 {
        let mut v = self.parse_unary();
        loop {
            match self.peek() {
                Some(TokKind::Star) => {
                    self.pos += 1;
                    v = v.wrapping_mul(self.parse_unary());
                }
                Some(TokKind::Slash) => {
                    self.pos += 1;
                    let r = self.parse_unary();
                    v = if r == 0 { 0 } else { v.wrapping_div(r) };
                }
                Some(TokKind::Percent) => {
                    self.pos += 1;
                    let r = self.parse_unary();
                    v = if r == 0 { 0 } else { v.wrapping_rem(r) };
                }
                _ => break,
            }
        }
        v
    }

    fn parse_unary(&mut self) -> i64 {
        match self.peek() {
            Some(TokKind::Plus) => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(TokKind::Minus) => {
                self.pos += 1;
                self.parse_unary().wrapping_neg()
            }
            Some(TokKind::Tilde) => {
                self.pos += 1;
                !self.parse_unary()
            }
            Some(TokKind::Bang) => {
                self.pos += 1;
                if self.parse_unary() == 0 { 1 } else { 0 }
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> i64 {
        match self.peek().cloned() {
            Some(TokKind::LParen) => {
                self.pos += 1;
                let v = self.parse_or();
                if self.peek() == Some(&TokKind::RParen) {
                    self.pos += 1;
                } else {
                    self.diags.push_error(self.sources, self.sp, "expected ')' in #if".into());
                }
                v
            }
            Some(TokKind::IntLit(v, _)) => {
                self.pos += 1;
                v as i64
            }
            Some(TokKind::Ident(_)) => {
                self.pos += 1;
                0
            }
            _ => 0,
        }
    }
}
