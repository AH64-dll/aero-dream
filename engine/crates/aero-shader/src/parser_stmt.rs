//! Statement parsing helpers for `parser`.
use crate::ast::*;
use crate::diag::Span;
use crate::lexer::TokKind;
use crate::parser::Parser;

const MAX_STMT_DEPTH: usize = 128;

impl<'a> Parser<'a> {
    pub(crate) fn parse_block_stmts(&mut self) -> Vec<Stmt> {
        self.expect(&TokKind::LBrace, "'{'");
        let mut stmts = Vec::new();
        while !self.eof() && !self.at(&TokKind::RBrace) {
            let before = self.pos;
            if self.looks_like_local_var() {
                stmts.extend(self.parse_local_var_list());
            } else {
                stmts.push(self.parse_stmt());
            }
            if self.pos == before && !self.eof() {
                self.pos += 1;
            }
        }
        self.expect(&TokKind::RBrace, "'}'");
        stmts
    }

    fn parse_stmt(&mut self) -> Stmt {
        self.stmt_depth += 1;
        if self.stmt_depth > MAX_STMT_DEPTH {
            let sp = self.span();
            self.err(sp, "statement nesting limit exceeded".into());
            self.stmt_depth -= 1;
            self.sync_top();
            return Stmt::Empty;
        }
        let s = self.parse_stmt_inner();
        self.stmt_depth -= 1;
        s
    }

    fn parse_stmt_inner(&mut self) -> Stmt {
        let sp = self.span();
        if self.eat(&TokKind::Semi) {
            return Stmt::Empty;
        }
        if self.at(&TokKind::LBrace) {
            return Stmt::Block(self.parse_block_stmts());
        }
        match self.peek().cloned() {
            Some(TokKind::Ident(w)) if w == "if" => {
                self.bump();
                self.expect(&TokKind::LParen, "'(' after if");
                let cond = self.parse_expr();
                self.expect(&TokKind::RParen, "')'");
                let then_body = Box::new(self.parse_stmt());
                let else_body = if self.at_ident("else") {
                    self.bump();
                    Some(Box::new(self.parse_stmt()))
                } else {
                    None
                };
                Stmt::If { cond, then_body, else_body, span: sp }
            }
            Some(TokKind::Ident(w)) if w == "while" => {
                self.bump();
                self.expect(&TokKind::LParen, "'(' after while");
                let cond = self.parse_expr();
                self.expect(&TokKind::RParen, "')'");
                let body = Box::new(self.parse_stmt());
                Stmt::While { cond, body, span: sp }
            }
            Some(TokKind::Ident(w)) if w == "do" => {
                self.bump();
                let body = Box::new(self.parse_stmt());
                if !self.at_ident("while") {
                    self.err(self.span(), "expected 'while' after do body".into());
                } else {
                    self.bump();
                }
                self.expect(&TokKind::LParen, "'(' after while");
                let cond = self.parse_expr();
                self.expect(&TokKind::RParen, "')'");
                self.expect(&TokKind::Semi, "';'");
                Stmt::DoWhile { body, cond, span: sp }
            }
            Some(TokKind::Ident(w)) if w == "for" => self.parse_for(sp),
            Some(TokKind::Ident(w)) if w == "switch" => self.parse_switch(sp),
            Some(TokKind::Ident(w)) if w == "break" => {
                self.bump();
                self.expect(&TokKind::Semi, "';'");
                Stmt::Break(sp)
            }
            Some(TokKind::Ident(w)) if w == "continue" => {
                self.bump();
                self.expect(&TokKind::Semi, "';'");
                Stmt::Continue(sp)
            }
            Some(TokKind::Ident(w)) if w == "discard" => {
                self.bump();
                self.expect(&TokKind::Semi, "';'");
                Stmt::Discard(sp)
            }
            Some(TokKind::Ident(w)) if w == "return" => {
                self.bump();
                let val = if self.at(&TokKind::Semi) { None } else { Some(self.parse_expr()) };
                self.expect(&TokKind::Semi, "';'");
                Stmt::Return(val, sp)
            }
            _ if self.looks_like_local_var() => self.parse_local_var_stmt(),
            _ => {
                let e = self.parse_expr();
                self.expect(&TokKind::Semi, "';'");
                Stmt::Expr(e)
            }
        }
    }

    fn parse_for(&mut self, sp: Span) -> Stmt {
        self.bump();
        self.expect(&TokKind::LParen, "'(' after for");
        let init = if self.eat(&TokKind::Semi) {
            None
        } else if self.looks_like_local_var() {
            Some(Box::new(self.parse_local_var_stmt()))
        } else {
            let e = self.parse_expr();
            self.expect(&TokKind::Semi, "';' in for");
            Some(Box::new(Stmt::Expr(e)))
        };
        let cond = if self.at(&TokKind::Semi) { None } else { Some(self.parse_expr()) };
        self.expect(&TokKind::Semi, "';' in for");
        let mut step = Vec::new();
        while !self.at(&TokKind::RParen) {
            step.push(self.parse_expr());
            if !self.eat(&TokKind::Comma) {
                break;
            }
        }
        self.expect(&TokKind::RParen, "')'");
        let body = Box::new(self.parse_stmt());
        Stmt::For { init, cond, step, body, span: sp }
    }

    fn parse_switch(&mut self, sp: Span) -> Stmt {
        self.bump();
        self.expect(&TokKind::LParen, "'(' after switch");
        let expr = self.parse_expr();
        self.expect(&TokKind::RParen, "')'");
        self.expect(&TokKind::LBrace, "'{' after switch");
        let mut cases = Vec::new();
        while !self.eof() && !self.at(&TokKind::RBrace) {
            let csp = self.span();
            let value = if self.at_ident("case") {
                self.bump();
                let e = self.parse_expr();
                self.expect(&TokKind::Colon, "':' after case");
                Some(e)
            } else if self.at_ident("default") {
                self.bump();
                self.expect(&TokKind::Colon, "':' after default");
                None
            } else {
                self.err(csp, "expected 'case' or 'default' in switch".into());
                self.bump();
                continue;
            };
            let mut stmts = Vec::new();
            while !self.eof()
                && !self.at(&TokKind::RBrace)
                && !self.at_ident("case")
                && !self.at_ident("default")
            {
                let before = self.pos;
                if self.looks_like_local_var() {
                    stmts.extend(self.parse_local_var_list());
                } else {
                    stmts.push(self.parse_stmt());
                }
                if self.pos == before && !self.eof() {
                    self.pos += 1;
                }
            }
            cases.push(SwitchCase { value, stmts, span: csp });
        }
        self.expect(&TokKind::RBrace, "'}'");
        Stmt::Switch { expr, cases, span: sp }
    }

    fn looks_like_local_var(&self) -> bool {
        let Some(TokKind::Ident(w)) = self.peek() else { return false };
        if w == "const" || w == "highp" || w == "mediump" || w == "lowp" || w == "precise" {
            return true;
        }
        if !self.is_type_name(w) {
            return false;
        }
        let mut i = 1usize;
        while self.peek_at(i) == Some(&TokKind::LBracket) {
            let mut depth = 1i32;
            i += 1;
            while i < 1024 && depth > 0 {
                match self.peek_at(i) {
                    Some(TokKind::LBracket) => depth += 1,
                    Some(TokKind::RBracket) => depth -= 1,
                    None => return false,
                    _ => {}
                }
                i += 1;
            }
        }
        matches!(self.peek_at(i), Some(TokKind::Ident(_)))
    }

    fn parse_local_var_stmt(&mut self) -> Stmt {
        let mut decls = self.parse_local_var_list();
        if decls.len() == 1 { decls.remove(0) } else { Stmt::Block(decls) }
    }

    fn parse_local_var_list(&mut self) -> Vec<Stmt> {
        let qual = self.parse_qualifiers();
        let ty = self.parse_type_spec();
        let mut decls = Vec::new();
        loop {
            let sp = self.span();
            let name = self.expect_ident("variable name");
            let dims = self.parse_array_dims();
            let init = if self.eat(&TokKind::Eq) { Some(self.parse_init_expr()) } else { None };
            decls.push(Stmt::Var(VarDecl {
                qual: qual.clone(),
                ty: ty.clone(),
                name,
                dims,
                init,
                span: sp,
            }));
            if !self.eat(&TokKind::Comma) {
                break;
            }
        }
        self.expect(&TokKind::Semi, "';'");
        decls
    }
}
