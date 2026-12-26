//! GLSL preprocessor: `#include`, `#define`, `#if`/`#elif`, `#extension`, `#line`, `#version`.
use crate::diag::{Diagnostics, SourceTable, Span};
use crate::lexer::{lex, token_text, NumSuffix, TokKind, Token};
use crate::pp_expr::{eval_expr, join_tokens, parse_macro_args};
use crate::IncludeFn;
use std::collections::{BTreeMap, BTreeSet};

const MAX_INCLUDE_DEPTH: usize = 32;
const MAX_EXPAND_DEPTH: usize = 64;
const MAX_OUTPUT_TOKENS: usize = 500_000;

/// Preprocessed token stream plus metadata collected from directives.
pub struct PpOutput {
    pub tokens: Vec<Token>,
    pub version: u32,
    pub extensions: Vec<String>,
}

#[derive(Clone)]
struct Macro {
    params: Option<Vec<String>>,
    body: Vec<Token>,
}

#[derive(Clone, Copy)]
struct CondFrame {
    parent_active: bool,
    branch_taken: bool,
    active: bool,
}

/// Preprocess GLSL source with initial defines and an optional include callback.
pub fn preprocess(
    source: &str,
    name: &str,
    defines: &[(&str, &str)],
    include: Option<IncludeFn<'_>>,
    sources: &mut SourceTable,
    diags: &mut Diagnostics,
) -> PpOutput {
    let mut pp = Preprocessor {
        macros: BTreeMap::new(),
        conds: Vec::new(),
        extensions: Vec::new(),
        version: 460,
        include,
        sources,
        diags,
        out: Vec::new(),
        include_depth: 0,
        included: BTreeSet::new(),
        line_override: None,
    };
    pp.seed_builtin_macros(defines);
    let file_id = pp.sources.add_file(name, source);
    let toks = lex(source, file_id, pp.sources, pp.diags);
    pp.process_stream(&toks, name);
    if !pp.conds.is_empty() {
        let span = Span::new(file_id, 1, 1);
        pp.diags.push_error(pp.sources, span, "unterminated #if directive".into());
    }
    PpOutput { tokens: pp.out, version: pp.version, extensions: pp.extensions }
}

struct Preprocessor<'a> {
    macros: BTreeMap<String, Macro>,
    conds: Vec<CondFrame>,
    extensions: Vec<String>,
    version: u32,
    include: Option<IncludeFn<'a>>,
    sources: &'a mut SourceTable,
    diags: &'a mut Diagnostics,
    out: Vec<Token>,
    include_depth: usize,
    /// Each file counts once, whichever way it is reached.
    included: BTreeSet<String>,
    line_override: Option<(u32, u32, u32)>,
}

impl<'a> Preprocessor<'a> {
    fn seed_builtin_macros(&mut self, defines: &[(&str, &str)]) {
        self.define_simple("VULKAN", "100");
        self.define_simple("GL_core_profile", "1");
        for (k, v) in defines {
            self.define_simple(k, v);
        }
    }

    fn define_simple(&mut self, name: &str, body_text: &str) {
        let fid = self.sources.add_file("<command-line>", body_text);
        let body = lex(body_text, fid, self.sources, self.diags);
        self.macros.insert(name.to_string(), Macro { params: None, body });
    }

    fn is_active(&self) -> bool {
        match self.conds.last() {
            Some(c) => c.active,
            None => true,
        }
    }

    fn process_stream(&mut self, toks: &[Token], file_name: &str) {
        let mut i = 0usize;
        while i < toks.len() {
            if self.out.len() >= MAX_OUTPUT_TOKENS {
                let sp = toks[i].span;
                self.diags.push_error(self.sources, sp, "token limit exceeded".into());
                return;
            }
            if toks[i].at_line_start && toks[i].kind == TokKind::Hash {
                let mut end = i + 1;
                while end < toks.len() && !toks[end].at_line_start {
                    end += 1;
                }
                self.handle_directive(toks[i].span, &toks[i + 1..end], file_name);
                i = end;
                continue;
            }
            if !self.is_active() {
                i += 1;
                continue;
            }
            let mut end = i + 1;
            while end < toks.len() && !(toks[end].at_line_start && toks[end].kind == TokKind::Hash) {
                end += 1;
            }
            let expanded = self.expand_slice(&toks[i..end], &mut Vec::new(), 0);
            for mut t in expanded {
                if let Some((src_base, dst_base, file_id)) = self.line_override {
                    if t.span.file == file_id {
                        t.span.line = dst_base.saturating_add(t.span.line.saturating_sub(src_base));
                    }
                }
                self.out.push(t);
            }
            i = end;
        }
    }

    fn handle_directive(&mut self, sp: Span, rest: &[Token], file_name: &str) {
        let Some(first) = rest.first() else { return };
        let TokKind::Ident(dir) = &first.kind else {
            if self.is_active() {
                self.diags.push_error(self.sources, first.span, "expected directive name".into());
            }
            return;
        };
        let args = &rest[1..];
        match dir.as_str() {
            "ifdef" => self.dir_ifdef(sp, args, false),
            "ifndef" => self.dir_ifdef(sp, args, true),
            "if" => self.dir_if(sp, args),
            "elif" => self.dir_elif(sp, args),
            "else" => self.dir_else(sp),
            "endif" => self.dir_endif(sp),
            _ if !self.is_active() => {}
            "define" => self.dir_define(sp, args),
            "undef" => self.dir_undef(sp, args),
            "include" => self.dir_include(sp, args, file_name),
            "version" => self.dir_version(sp, args),
            "extension" => self.dir_extension(sp, args),
            "line" => self.dir_line(sp, args),
            "error" => {
                let msg = join_tokens(args);
                self.diags.push_error(self.sources, sp, format!("#error {msg}"));
            }
            "pragma" => {}
            other => {
                let msg = format!("ignoring unknown directive '#{other}'");
                self.diags.push_warning(self.sources, first.span, msg);
            }
        }
    }

    fn dir_ifdef(&mut self, sp: Span, args: &[Token], negate: bool) {
        let parent = self.is_active();
        let mut cond = false;
        if parent {
            match args.first().map(|t| &t.kind) {
                Some(TokKind::Ident(name)) => {
                    cond = self.macros.contains_key(name);
                    if negate {
                        cond = !cond;
                    }
                }
                _ => self.diags.push_error(self.sources, sp, "expected macro name".into()),
            }
        }
        self.conds.push(CondFrame { parent_active: parent, branch_taken: cond, active: parent && cond });
    }

    fn dir_if(&mut self, sp: Span, args: &[Token]) {
        let parent = self.is_active();
        let cond = if parent { self.eval_pp_expr(sp, args) != 0 } else { false };
        self.conds.push(CondFrame { parent_active: parent, branch_taken: cond, active: parent && cond });
    }

    fn dir_elif(&mut self, sp: Span, args: &[Token]) {
        let Some(f) = self.conds.pop() else {
            self.diags.push_error(self.sources, sp, "unmatched #elif".into());
            return;
        };
        let cond = if f.parent_active && !f.branch_taken {
            self.eval_pp_expr(sp, args) != 0
        } else {
            false
        };
        let active = f.parent_active && !f.branch_taken && cond;
        self.conds.push(CondFrame {
            parent_active: f.parent_active,
            branch_taken: f.branch_taken || cond,
            active,
        });
    }

    fn dir_else(&mut self, sp: Span) {
        let Some(f) = self.conds.pop() else {
            self.diags.push_error(self.sources, sp, "unmatched #else".into());
            return;
        };
        let active = f.parent_active && !f.branch_taken;
        self.conds.push(CondFrame { parent_active: f.parent_active, branch_taken: true, active });
    }

    fn dir_endif(&mut self, sp: Span) {
        if self.conds.pop().is_none() {
            self.diags.push_error(self.sources, sp, "unmatched #endif".into());
        }
    }

    fn dir_define(&mut self, sp: Span, args: &[Token]) {
        let Some(name_tok) = args.first() else {
            self.diags.push_error(self.sources, sp, "expected macro name after #define".into());
            return;
        };
        let TokKind::Ident(name) = &name_tok.kind else {
            self.diags.push_error(self.sources, name_tok.span, "expected macro identifier".into());
            return;
        };
        let mut body_start = 1usize;
        let mut params: Option<Vec<String>> = None;
        if args.len() > 1 && args[1].kind == TokKind::LParen && !args[1].space_before {
            let mut list = Vec::new();
            let mut idx = 2usize;
            while idx < args.len() && args[idx].kind != TokKind::RParen {
                match &args[idx].kind {
                    TokKind::Ident(p) => {
                        list.push(p.clone());
                        idx += 1;
                    }
                    TokKind::Comma => idx += 1,
                    _ => {
                        self.diags.push_error(
                            self.sources,
                            args[idx].span,
                            "expected macro parameter name".into(),
                        );
                        break;
                    }
                }
            }
            if idx < args.len() && args[idx].kind == TokKind::RParen {
                body_start = idx + 1;
            } else {
                self.diags.push_error(self.sources, sp, "unterminated macro params".into());
                return;
            }
            params = Some(list);
        }
        self.macros.insert(name.clone(), Macro { params, body: args[body_start..].to_vec() });
    }

    fn dir_undef(&mut self, sp: Span, args: &[Token]) {
        match args.first().map(|t| &t.kind) {
            Some(TokKind::Ident(name)) => {
                self.macros.remove(name);
            }
            _ => self.diags.push_error(self.sources, sp, "expected macro name after #undef".into()),
        }
    }

    fn dir_include(&mut self, sp: Span, args: &[Token], file_name: &str) {
        if self.include_depth >= MAX_INCLUDE_DEPTH {
            self.diags.push_error(self.sources, sp, "include depth limit exceeded".into());
            return;
        }
        let Some(resolver) = self.include else {
            self.diags.push_error(self.sources, sp, "#include without callback".into());
            return;
        };
        let (path, is_system) = match args.first().map(|t| &t.kind) {
            Some(TokKind::StrLit(s)) => (s.clone(), false),
            Some(TokKind::Lt) => {
                let mut p = String::new();
                let mut closed = false;
                for t in &args[1..] {
                    if t.kind == TokKind::Gt {
                        closed = true;
                        break;
                    }
                    p.push_str(&token_text(&t.kind));
                }
                if !closed {
                    self.diags.push_error(self.sources, sp, "unterminated #include <...>".into());
                    return;
                }
                (p, true)
            }
            _ => {
                self.diags.push_error(self.sources, sp, "expected include path string".into());
                return;
            }
        };
        if !self.included.insert(path.clone()) {
            return;
        }
        match resolver(&path, file_name, is_system) {
            Ok(text) => {
                let prev = self.line_override;
                self.line_override = None;
                self.include_depth += 1;
                let fid = self.sources.add_file(&path, &text);
                let toks = lex(&text, fid, self.sources, self.diags);
                self.process_stream(&toks, &path);
                self.include_depth -= 1;
                self.line_override = prev;
            }
            Err(err) => {
                let msg = format!("failed to include '{path}': {err}");
                self.diags.push_error(self.sources, sp, msg);
            }
        }
    }

    fn dir_version(&mut self, sp: Span, args: &[Token]) {
        match args.first().map(|t| &t.kind) {
            Some(TokKind::IntLit(v, _)) => self.version = *v as u32,
            _ => self.diags.push_error(self.sources, sp, "expected version number".into()),
        }
    }

    fn dir_extension(&mut self, sp: Span, args: &[Token]) {
        if args.len() < 3 || args[1].kind != TokKind::Colon {
            self.diags.push_error(self.sources, sp, "expected '#extension NAME : BEHAVIOR'".into());
            return;
        }
        let (TokKind::Ident(ext), TokKind::Ident(beh)) = (&args[0].kind, &args[2].kind) else {
            self.diags.push_error(self.sources, sp, "invalid #extension syntax".into());
            return;
        };
        if (beh == "enable" || beh == "require" || beh == "warn")
            && !self.extensions.iter().any(|e| e == ext)
        {
            self.extensions.push(ext.clone());
        }
    }

    fn dir_line(&mut self, sp: Span, args: &[Token]) {
        let Some(TokKind::IntLit(line_num, _)) = args.first().map(|t| &t.kind) else {
            self.diags.push_error(self.sources, sp, "expected line number after #line".into());
            return;
        };
        self.line_override = Some((sp.line + 1, *line_num as u32, sp.file));
    }

    fn expand_slice(&mut self, toks: &[Token], hide: &mut Vec<String>, depth: usize) -> Vec<Token> {
        if depth >= MAX_EXPAND_DEPTH {
            if let Some(t) = toks.first() {
                self.diags.push_error(self.sources, t.span, "macro expansion limit exceeded".into());
            }
            return Vec::new();
        }
        let mut res = Vec::with_capacity(toks.len());
        let mut i = 0usize;
        while i < toks.len() {
            let tok = &toks[i];
            let TokKind::Ident(name) = &tok.kind else {
                res.push(tok.clone());
                i += 1;
                continue;
            };
            if hide.iter().any(|h| h == name) {
                res.push(tok.clone());
                i += 1;
                continue;
            }
            let Some(mac) = self.macros.get(name).cloned() else {
                res.push(tok.clone());
                i += 1;
                continue;
            };
            match &mac.params {
                None => {
                    hide.push(name.clone());
                    let body = stamp_slice(&mac.body, tok.span);
                    let mut exp = self.expand_slice(&body, hide, depth + 1);
                    hide.pop();
                    res.append(&mut exp);
                    i += 1;
                }
                Some(params) => {
                    if i + 1 >= toks.len() || toks[i + 1].kind != TokKind::LParen {
                        res.push(tok.clone());
                        i += 1;
                        continue;
                    }
                    let Some((call_args, next_i)) = parse_macro_args(toks, i + 1) else {
                        let msg = format!("unterminated invocation of macro '{name}'");
                        self.diags.push_error(self.sources, tok.span, msg);
                        return res;
                    };
                    let empty_ok = params.is_empty() && call_args.len() == 1 && call_args[0].is_empty();
                    if call_args.len() != params.len() && !empty_ok {
                        let msg = format!(
                            "macro '{name}' expects {} arguments, got {}",
                            params.len(),
                            call_args.len()
                        );
                        self.diags.push_error(self.sources, tok.span, msg);
                        i = next_i;
                        continue;
                    }
                    let subst = self.substitute(&mac.body, params, &call_args, tok.span, hide, depth);
                    hide.push(name.clone());
                    let mut exp = self.expand_slice(&subst, hide, depth + 1);
                    hide.pop();
                    res.append(&mut exp);
                    i = next_i;
                }
            }
        }
        res
    }

    fn substitute(
        &mut self,
        body: &[Token],
        params: &[String],
        args: &[Vec<Token>],
        call_span: Span,
        hide: &mut Vec<String>,
        depth: usize,
    ) -> Vec<Token> {
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < body.len() {
            if body[i].kind == TokKind::Hash && i + 1 < body.len() {
                if let TokKind::Ident(pname) = &body[i + 1].kind {
                    if let Some(pos) = params.iter().position(|p| p == pname) {
                        out.push(Token {
                            kind: TokKind::StrLit(join_tokens(&args[pos])),
                            span: call_span,
                            at_line_start: false,
                            space_before: body[i].space_before,
                        });
                        i += 2;
                        continue;
                    }
                }
            }
            let paste = i + 2 < body.len() && body[i + 1].kind == TokKind::HashHash;
            let mut cur = match &body[i].kind {
                TokKind::Ident(pname) => match params.iter().position(|p| p == pname) {
                    Some(pos) if paste => args[pos].clone(),
                    Some(pos) => self.expand_slice(&args[pos], hide, depth + 1),
                    None => vec![stamp_one(&body[i], call_span)],
                },
                _ => vec![stamp_one(&body[i], call_span)],
            };
            if paste {
                let rhs = match &body[i + 2].kind {
                    TokKind::Ident(pname) => match params.iter().position(|p| p == pname) {
                        Some(pos) => args[pos].clone(),
                        None => vec![stamp_one(&body[i + 2], call_span)],
                    },
                    _ => vec![stamp_one(&body[i + 2], call_span)],
                };
                if let (Some(l), Some(r)) = (cur.last().cloned(), rhs.first().cloned()) {
                    let pasted = format!("{}{}", token_text(&l.kind), token_text(&r.kind));
                    cur.pop();
                    let mut lexed = lex(&pasted, call_span.file, self.sources, self.diags);
                    for t in &mut lexed {
                        t.span = call_span;
                        t.at_line_start = false;
                    }
                    cur.append(&mut lexed);
                    cur.extend_from_slice(&rhs[1..]);
                } else {
                    cur.extend_from_slice(&rhs);
                }
                out.append(&mut cur);
                i += 3;
                continue;
            }
            out.append(&mut cur);
            i += 1;
        }
        out
    }

    fn eval_pp_expr(&mut self, sp: Span, raw: &[Token]) -> i64 {
        let mut prep = Vec::with_capacity(raw.len());
        let mut i = 0usize;
        while i < raw.len() {
            if let TokKind::Ident(s) = &raw[i].kind {
                if s == "defined" {
                    let (name, next) = if i + 1 < raw.len() && raw[i + 1].kind == TokKind::LParen {
                        match raw.get(i + 2).map(|t| &t.kind) {
                            Some(TokKind::Ident(n)) => (Some(n.as_str()), i + 4),
                            _ => (None, i + 2),
                        }
                    } else {
                        match raw.get(i + 1).map(|t| &t.kind) {
                            Some(TokKind::Ident(n)) => (Some(n.as_str()), i + 2),
                            _ => (None, i + 1),
                        }
                    };
                    let val = match name {
                        Some(n) if self.macros.contains_key(n) => 1u64,
                        _ => 0u64,
                    };
                    prep.push(Token {
                        kind: TokKind::IntLit(val, NumSuffix::None),
                        span: raw[i].span,
                        at_line_start: false,
                        space_before: false,
                    });
                    i = next;
                    continue;
                }
            }
            prep.push(raw[i].clone());
            i += 1;
        }
        let expanded = self.expand_slice(&prep, &mut Vec::new(), 0);
        eval_expr(&expanded, sp, self.sources, self.diags)
    }
}

fn stamp_one(t: &Token, span: Span) -> Token {
    Token { kind: t.kind.clone(), span, at_line_start: false, space_before: t.space_before }
}

fn stamp_slice(toks: &[Token], span: Span) -> Vec<Token> {
    let mut out = Vec::with_capacity(toks.len());
    for t in toks {
        out.push(stamp_one(t, span));
    }
    out
}
