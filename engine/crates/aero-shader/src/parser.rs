//! Recursive-descent parser for Vulkan GLSL 4.60 declarations, blocks, and statements.
use crate::ast::*;
use crate::diag::{Diagnostics, SourceTable, Span};
use crate::lexer::{token_text, TokKind, Token};
use crate::parser_qual::is_builtin_type;
use std::collections::BTreeSet;

/// Parse a preprocessed GLSL token stream into an AST, collecting multiple errors.
pub fn parse(tokens: &[Token], sources: &SourceTable, diags: &mut Diagnostics) -> Unit {
    let mut p = Parser {
        toks: tokens,
        pos: 0,
        sources,
        diags,
        known_types: BTreeSet::new(),
        stmt_depth: 0,
    };
    let mut items = Vec::new();
    while !p.eof() {
        if p.eat(&TokKind::Semi) {
            continue;
        }
        let before = p.pos;
        p.parse_top_item(&mut items);
        if p.pos == before && !p.eof() {
            p.sync_top();
        }
    }
    Unit { items }
}

pub(crate) struct Parser<'a> {
    pub(crate) toks: &'a [Token],
    pub(crate) pos: usize,
    pub(crate) sources: &'a SourceTable,
    pub(crate) diags: &'a mut Diagnostics,
    pub(crate) known_types: BTreeSet<String>,
    pub(crate) stmt_depth: usize,
}

impl<'a> Parser<'a> {
    pub(crate) fn eof(&self) -> bool {
        self.pos >= self.toks.len()
    }
    pub(crate) fn peek(&self) -> Option<&TokKind> {
        self.toks.get(self.pos).map(|t| &t.kind)
    }
    pub(crate) fn peek_at(&self, off: usize) -> Option<&TokKind> {
        self.toks.get(self.pos + off).map(|t| &t.kind)
    }
    pub(crate) fn span(&self) -> Span {
        match self.toks.get(self.pos).or_else(|| self.toks.last()) {
            Some(t) => t.span,
            None => Span::new(0, 1, 1),
        }
    }
    pub(crate) fn at(&self, k: &TokKind) -> bool {
        self.peek() == Some(k)
    }
    pub(crate) fn at_ident(&self, s: &str) -> bool {
        matches!(self.peek(), Some(TokKind::Ident(n)) if n == s)
    }
    pub(crate) fn bump(&mut self) -> Option<&Token> {
        let t = self.toks.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }
    pub(crate) fn eat(&mut self, k: &TokKind) -> bool {
        if self.at(k) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    pub(crate) fn err(&mut self, sp: Span, msg: String) {
        self.diags.push_error(self.sources, sp, msg);
    }
    pub(crate) fn expect(&mut self, k: &TokKind, what: &str) -> bool {
        if self.eat(k) {
            return true;
        }
        let sp = self.span();
        let found = self.peek().map(token_text).unwrap_or_else(|| "end of file".into());
        self.err(sp, format!("expected {what}, found '{found}'"));
        false
    }
    pub(crate) fn expect_ident(&mut self, what: &str) -> String {
        let sp = self.span();
        match self.peek().cloned() {
            Some(TokKind::Ident(s)) => {
                self.pos += 1;
                s
            }
            Some(other) => {
                let found = token_text(&other);
                self.err(sp, format!("expected {what}, found '{found}'"));
                String::new()
            }
            None => {
                self.err(sp, format!("expected {what}, found end of file"));
                String::new()
            }
        }
    }
    pub(crate) fn is_type_name(&self, name: &str) -> bool {
        is_builtin_type(name) || self.known_types.contains(name)
    }

    pub(crate) fn sync_top(&mut self) {
        while !self.eof() {
            if self.eat(&TokKind::Semi) {
                return;
            }
            if self.eat(&TokKind::RBrace) {
                return;
            }
            self.pos += 1;
        }
    }

    fn parse_top_item(&mut self, items: &mut Vec<Item>) {
        let sp = self.span();
        let qual = self.parse_qualifiers();
        if self.eat(&TokKind::Semi) {
            items.push(Item::LayoutOnly { qual, span: sp });
            return;
        }
        if self.at_ident("struct") {
            let sdef = self.parse_struct_def();
            let sname = sdef.name.clone();
            items.push(Item::Struct(sdef));
            if self.at(&TokKind::Semi) {
                self.bump();
                return;
            }
            let ty = TypeSpec { name: sname, dims: Vec::new(), span: sp };
            self.parse_var_list(qual, ty, items);
            return;
        }
        if qual.storage.is_some()
            && matches!(self.peek(), Some(TokKind::Ident(_)))
            && (self.peek_at(1) == Some(&TokKind::LBrace)
                || (qual.buffer_reference && self.peek_at(1) == Some(&TokKind::Semi)))
        {
            let bdef = self.parse_block_def(qual);
            items.push(Item::Block(bdef));
            return;
        }
        let ty = self.parse_type_spec();
        if ty.name.is_empty() {
            self.sync_top();
            return;
        }
        let name_sp = self.span();
        let name = self.expect_ident("declaration name");
        if name.is_empty() {
            self.sync_top();
            return;
        }
        if self.at(&TokKind::LParen) {
            let func = self.parse_func_def(ty, name, name_sp);
            items.push(Item::Function(func));
            return;
        }
        let dims = self.parse_array_dims();
        let init = if self.eat(&TokKind::Eq) { Some(self.parse_init_expr()) } else { None };
        items.push(Item::Var(VarDecl {
            qual: qual.clone(),
            ty: ty.clone(),
            name,
            dims,
            init,
            span: name_sp,
        }));
        while self.eat(&TokKind::Comma) {
            let sp2 = self.span();
            let n2 = self.expect_ident("variable name");
            let d2 = self.parse_array_dims();
            let i2 = if self.eat(&TokKind::Eq) { Some(self.parse_init_expr()) } else { None };
            items.push(Item::Var(VarDecl {
                qual: qual.clone(),
                ty: ty.clone(),
                name: n2,
                dims: d2,
                init: i2,
                span: sp2,
            }));
        }
        self.expect(&TokKind::Semi, "';'");
    }

    fn parse_var_list(&mut self, qual: Qualifiers, ty: TypeSpec, items: &mut Vec<Item>) {
        loop {
            let sp = self.span();
            let name = self.expect_ident("variable name");
            let dims = self.parse_array_dims();
            let init = if self.eat(&TokKind::Eq) { Some(self.parse_init_expr()) } else { None };
            items.push(Item::Var(VarDecl {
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
    }

    fn parse_struct_def(&mut self) -> StructDef {
        let sp = self.span();
        self.bump();
        let name = if matches!(self.peek(), Some(TokKind::Ident(_))) {
            self.expect_ident("struct name")
        } else {
            String::new()
        };
        if !name.is_empty() {
            self.known_types.insert(name.clone());
        }
        let fields = self.parse_field_block();
        StructDef { name, fields, span: sp }
    }

    fn parse_block_def(&mut self, qual: Qualifiers) -> BlockDef {
        let sp = self.span();
        let block_name = self.expect_ident("block name");
        if qual.buffer_reference && !block_name.is_empty() {
            self.known_types.insert(block_name.clone());
        }
        if qual.buffer_reference && self.eat(&TokKind::Semi) {
            return BlockDef {
                qual,
                block_name,
                fields: None,
                inst_name: None,
                inst_dims: Vec::new(),
                span: sp,
            };
        }
        let fields = Some(self.parse_field_block());
        let (inst_name, inst_dims) = if matches!(self.peek(), Some(TokKind::Ident(_))) {
            let n = self.expect_ident("block instance name");
            let d = self.parse_array_dims();
            (Some(n), d)
        } else {
            (None, Vec::new())
        };
        self.expect(&TokKind::Semi, "';' after block declaration");
        BlockDef { qual, block_name, fields, inst_name, inst_dims, span: sp }
    }

    fn parse_field_block(&mut self) -> Vec<FieldDef> {
        self.expect(&TokKind::LBrace, "'{'");
        let mut fields = Vec::new();
        while !self.eof() && !self.at(&TokKind::RBrace) {
            let qual = self.parse_qualifiers();
            let ty = self.parse_type_spec();
            if ty.name.is_empty() {
                self.sync_top();
                break;
            }
            loop {
                let sp = self.span();
                let name = self.expect_ident("field name");
                let dims = self.parse_array_dims();
                fields.push(FieldDef { qual: qual.clone(), ty: ty.clone(), name, dims, span: sp });
                if !self.eat(&TokKind::Comma) {
                    break;
                }
            }
            self.expect(&TokKind::Semi, "';' after field");
        }
        self.expect(&TokKind::RBrace, "'}'");
        fields
    }

    fn parse_func_def(&mut self, ret_ty: TypeSpec, name: String, span: Span) -> FuncDef {
        self.expect(&TokKind::LParen, "'('");
        let mut params = Vec::new();
        while !self.eof() && !self.at(&TokKind::RParen) {
            if self.at_ident("void") && self.peek_at(1) == Some(&TokKind::RParen) {
                self.bump();
                break;
            }
            let qual = self.parse_qualifiers();
            let ty = self.parse_type_spec();
            let psp = self.span();
            let pname = if matches!(self.peek(), Some(TokKind::Ident(_))) {
                self.expect_ident("parameter name")
            } else {
                String::new()
            };
            let dims = self.parse_array_dims();
            params.push(Param { qual, ty, name: pname, dims, span: psp });
            if !self.eat(&TokKind::Comma) {
                break;
            }
        }
        self.expect(&TokKind::RParen, "')'");
        let body = if self.at(&TokKind::LBrace) {
            Some(self.parse_block_stmts())
        } else {
            self.expect(&TokKind::Semi, "';' or '{'");
            None
        };
        FuncDef { ret_ty, name, params, body, span }
    }

    pub(crate) fn parse_type_spec(&mut self) -> TypeSpec {
        let sp = self.span();
        let name = self.expect_ident("type name");
        let dims = self.parse_array_dims();
        TypeSpec { name, dims, span: sp }
    }

    pub(crate) fn parse_array_dims(&mut self) -> Vec<Option<Box<Expr>>> {
        let mut dims = Vec::new();
        while self.eat(&TokKind::LBracket) {
            if self.eat(&TokKind::RBracket) {
                dims.push(None);
            } else {
                let e = self.parse_expr();
                self.expect(&TokKind::RBracket, "']'");
                dims.push(Some(Box::new(e)));
            }
        }
        dims
    }
}
