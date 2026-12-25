//! Fast GLSL lexer preserving line starts and exact source spans for preprocessing.
use crate::diag::{Diagnostics, SourceTable, Span};

/// Numeric suffix classifying integer or floating literal width and signedness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumSuffix {
    None,
    U,
    I64,
    U64,
    I16,
    U16,
    I8,
    U8,
    F32,
    F64,
    F16,
}

/// Token payload independent of source position.
#[derive(Clone, Debug, PartialEq)]
pub enum TokKind {
    Ident(String),
    IntLit(u64, NumSuffix),
    FloatLit(f64, NumSuffix),
    StrLit(String),
    Hash,
    HashHash,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Semi,
    Colon,
    Dot,
    Question,
    Tilde,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Amp,
    Pipe,
    Caret,
    Bang,
    Lt,
    Gt,
    Eq,
    PlusPlus,
    MinusMinus,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    Shl,
    Shr,
    LtEq,
    GtEq,
    EqEq,
    NotEq,
    AmpAmp,
    PipePipe,
    CaretCaret,
    Other(char),
}

/// A lexed token carrying its origin span and whether it began a logical line.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokKind,
    pub span: Span,
    pub at_line_start: bool,
    pub space_before: bool,
}

const MAX_TOKENS: usize = 500_000;

/// Tokenize GLSL source text, stripping comments and splicing backslash-newlines.
pub fn lex(
    src: &str,
    file_id: u32,
    sources: &SourceTable,
    diags: &mut Diagnostics,
) -> Vec<Token> {
    let mut lx = Lexer {
        bytes: src.as_bytes(),
        pos: 0,
        line: 1,
        col: 1,
        file_id,
        at_line_start: true,
        space_before: false,
        out: Vec::with_capacity(src.len() / 6 + 16),
    };
    while lx.pos < lx.bytes.len() {
        if lx.out.len() >= MAX_TOKENS {
            diags.push_error(sources, lx.span(), "token limit exceeded".to_string());
            break;
        }
        lx.skip_ws_and_comments(sources, diags);
        if lx.pos >= lx.bytes.len() {
            break;
        }
        let span = lx.span();
        let line_start = lx.at_line_start;
        let space = lx.space_before;
        let b = lx.bytes[lx.pos];
        let kind = if is_ident_start(b) {
            lx.read_ident()
        } else if b.is_ascii_digit() || (b == b'.' && lx.peek_digit(1)) {
            lx.read_number(span, sources, diags)
        } else if b == b'"' {
            lx.read_string(span, sources, diags)
        } else {
            lx.read_punct()
        };
        lx.out.push(Token { kind, span, at_line_start: line_start, space_before: space });
        lx.at_line_start = false;
        lx.space_before = false;
    }
    lx.out
}

/// Convert a token back to source spelling for `#` stringification and error messages.
pub fn token_text(kind: &TokKind) -> String {
    match kind {
        TokKind::Ident(s) => s.clone(),
        TokKind::IntLit(v, _) => format!("{v}"),
        TokKind::FloatLit(v, _) => format!("{v}"),
        TokKind::StrLit(s) => format!("\"{s}\""),
        TokKind::Hash => "#".into(),
        TokKind::HashHash => "##".into(),
        TokKind::LParen => "(".into(),
        TokKind::RParen => ")".into(),
        TokKind::LBracket => "[".into(),
        TokKind::RBracket => "]".into(),
        TokKind::LBrace => "{".into(),
        TokKind::RBrace => "}".into(),
        TokKind::Comma => ",".into(),
        TokKind::Semi => ";".into(),
        TokKind::Colon => ":".into(),
        TokKind::Dot => ".".into(),
        TokKind::Question => "?".into(),
        TokKind::Tilde => "~".into(),
        TokKind::Plus => "+".into(),
        TokKind::Minus => "-".into(),
        TokKind::Star => "*".into(),
        TokKind::Slash => "/".into(),
        TokKind::Percent => "%".into(),
        TokKind::Amp => "&".into(),
        TokKind::Pipe => "|".into(),
        TokKind::Caret => "^".into(),
        TokKind::Bang => "!".into(),
        TokKind::Lt => "<".into(),
        TokKind::Gt => ">".into(),
        TokKind::Eq => "=".into(),
        TokKind::PlusPlus => "++".into(),
        TokKind::MinusMinus => "--".into(),
        TokKind::PlusEq => "+=".into(),
        TokKind::MinusEq => "-=".into(),
        TokKind::StarEq => "*=".into(),
        TokKind::SlashEq => "/=".into(),
        TokKind::PercentEq => "%=".into(),
        TokKind::AmpEq => "&=".into(),
        TokKind::PipeEq => "|=".into(),
        TokKind::CaretEq => "^=".into(),
        TokKind::ShlEq => "<<=".into(),
        TokKind::ShrEq => ">>=".into(),
        TokKind::Shl => "<<".into(),
        TokKind::Shr => ">>".into(),
        TokKind::LtEq => "<=".into(),
        TokKind::GtEq => ">=".into(),
        TokKind::EqEq => "==".into(),
        TokKind::NotEq => "!=".into(),
        TokKind::AmpAmp => "&&".into(),
        TokKind::PipePipe => "||".into(),
        TokKind::CaretCaret => "^^".into(),
        TokKind::Other(c) => c.to_string(),
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

struct Lexer<'a> {
    bytes: &'a [u8],
    pos: usize,
    line: u32,
    col: u32,
    file_id: u32,
    at_line_start: bool,
    space_before: bool,
    out: Vec<Token>,
}

impl<'a> Lexer<'a> {
    fn span(&self) -> Span {
        Span::new(self.file_id, self.line, self.col)
    }

    fn peek(&self, off: usize) -> u8 {
        match self.bytes.get(self.pos + off) {
            Some(&b) => b,
            None => 0,
        }
    }

    fn peek_digit(&self, off: usize) -> bool {
        self.peek(off).is_ascii_digit()
    }

    fn bump(&mut self) -> u8 {
        let b = self.bytes[self.pos];
        self.pos += 1;
        if b == b'\n' {
            self.line += 1;
            self.col = 1;
            self.at_line_start = true;
        } else {
            self.col += 1;
        }
        b
    }

    fn skip_ws_and_comments(&mut self, sources: &SourceTable, diags: &mut Diagnostics) {
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b' ' || b == b'\t' || b == b'\r' || b == b'\x0b' || b == b'\x0c' {
                self.space_before = true;
                self.bump();
            } else if b == b'\n' {
                self.space_before = true;
                self.bump();
            } else if b == b'\\' && (self.peek(1) == b'\n' || (self.peek(1) == b'\r' && self.peek(2) == b'\n')) {
                self.bump();
                if self.peek(0) == b'\r' {
                    self.bump();
                }
                let prev_start = self.at_line_start;
                self.bump();
                self.at_line_start = prev_start;
            } else if b == b'/' && self.peek(1) == b'/' {
                self.space_before = true;
                while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                    if self.bytes[self.pos] == b'\\' && self.peek(1) == b'\n' {
                        self.bump();
                    }
                    self.bump();
                }
            } else if b == b'/' && self.peek(1) == b'*' {
                let start = self.span();
                self.space_before = true;
                self.bump();
                self.bump();
                let mut closed = false;
                while self.pos < self.bytes.len() {
                    if self.bytes[self.pos] == b'*' && self.peek(1) == b'/' {
                        self.bump();
                        self.bump();
                        closed = true;
                        break;
                    }
                    self.bump();
                }
                if !closed {
                    diags.push_error(sources, start, "unterminated block comment".into());
                }
            } else {
                break;
            }
        }
    }

    fn read_ident(&mut self) -> TokKind {
        let start = self.pos;
        while self.pos < self.bytes.len() && is_ident_cont(self.bytes[self.pos]) {
            self.bump();
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("");
        TokKind::Ident(s.to_string())
    }

    fn read_string(&mut self, span: Span, sources: &SourceTable, diags: &mut Diagnostics) -> TokKind {
        self.bump();
        let mut s = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bump();
            if b == b'"' {
                return TokKind::StrLit(s);
            }
            if b == b'\n' {
                diags.push_error(sources, span, "unterminated string literal".into());
                return TokKind::StrLit(s);
            }
            if b == b'\\' && self.pos < self.bytes.len() {
                let next = self.bump();
                match next {
                    b'n' => s.push('\n'),
                    b't' => s.push('\t'),
                    b'\\' => s.push('\\'),
                    b'"' => s.push('"'),
                    other => s.push(other as char),
                }
            } else {
                s.push(b as char);
            }
        }
        diags.push_error(sources, span, "unterminated string literal".into());
        TokKind::StrLit(s)
    }

    fn read_number(&mut self, span: Span, sources: &SourceTable, diags: &mut Diagnostics) -> TokKind {
        let start = self.pos;
        if self.peek(0) == b'0' && (self.peek(1) == b'x' || self.peek(1) == b'X') {
            self.bump();
            self.bump();
            let digits_start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_hexdigit() {
                self.bump();
            }
            let hex = std::str::from_utf8(&self.bytes[digits_start..self.pos]).unwrap_or("");
            if hex.is_empty() {
                diags.push_error(sources, span, "expected hex digits after 0x".into());
            }
            let val = u64::from_str_radix(hex, 16).unwrap_or(0);
            let suf = self.read_int_suffix();
            return TokKind::IntLit(val, suf);
        }
        let mut is_float = false;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.bump();
        }
        if self.peek(0) == b'.' {
            is_float = true;
            self.bump();
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.bump();
            }
        }
        if self.peek(0) == b'e' || self.peek(0) == b'E' {
            is_float = true;
            self.bump();
            if self.peek(0) == b'+' || self.peek(0) == b'-' {
                self.bump();
            }
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.bump();
            }
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("0");
        if is_float {
            let suf = self.read_float_suffix();
            let val = raw.parse::<f64>().unwrap_or(0.0);
            TokKind::FloatLit(val, suf)
        } else {
            let suf = self.read_float_or_int_suffix();
            match suf {
                NumSuffix::F32 | NumSuffix::F64 | NumSuffix::F16 => {
                    TokKind::FloatLit(raw.parse::<f64>().unwrap_or(0.0), suf)
                }
                _ => {
                    let val = if raw.len() > 1 && raw.starts_with('0') {
                        u64::from_str_radix(&raw[1..], 8).unwrap_or_else(|_| {
                            diags.push_error(sources, span, format!("invalid octal literal '{raw}'"));
                            0
                        })
                    } else {
                        raw.parse::<u64>().unwrap_or(0)
                    };
                    TokKind::IntLit(val, suf)
                }
            }
        }
    }

    fn read_float_suffix(&mut self) -> NumSuffix {
        let a = self.peek(0);
        let b = self.peek(1);
        if (a == b'l' || a == b'L') && (b == b'f' || b == b'F') {
            self.bump();
            self.bump();
            NumSuffix::F64
        } else if (a == b'h' || a == b'H') && (b == b'f' || b == b'F') {
            self.bump();
            self.bump();
            NumSuffix::F16
        } else if a == b'f' || a == b'F' {
            self.bump();
            NumSuffix::F32
        } else {
            NumSuffix::None
        }
    }

    fn read_float_or_int_suffix(&mut self) -> NumSuffix {
        let a = self.peek(0);
        let b = self.peek(1);
        if a == b'f' || a == b'F' || ((a == b'l' || a == b'L' || a == b'h' || a == b'H') && (b == b'f' || b == b'F')) {
            self.read_float_suffix()
        } else {
            self.read_int_suffix()
        }
    }

    fn read_int_suffix(&mut self) -> NumSuffix {
        let start = self.pos;
        while self.pos < self.bytes.len() && is_ident_cont(self.bytes[self.pos]) {
            self.bump();
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("");
        match s {
            "" => NumSuffix::None,
            "u" | "U" => NumSuffix::U,
            "l" | "L" | "ll" | "LL" => NumSuffix::I64,
            "ul" | "UL" | "uL" | "Ul" | "lu" | "LU" | "ull" | "ULL" => NumSuffix::U64,
            "s" | "S" => NumSuffix::I16,
            "us" | "US" | "uS" | "Us" => NumSuffix::U16,
            "c" | "C" => NumSuffix::I8,
            "uc" | "UC" => NumSuffix::U8,
            _ => NumSuffix::None,
        }
    }

    fn read_punct(&mut self) -> TokKind {
        let a = self.bump();
        let b = self.peek(0);
        let c = self.peek(1);
        match (a, b, c) {
            (b'<', b'<', b'=') => { self.bump(); self.bump(); TokKind::ShlEq }
            (b'>', b'>', b'=') => { self.bump(); self.bump(); TokKind::ShrEq }
            (b'#', b'#', _) => { self.bump(); TokKind::HashHash }
            (b'+', b'+', _) => { self.bump(); TokKind::PlusPlus }
            (b'-', b'-', _) => { self.bump(); TokKind::MinusMinus }
            (b'+', b'=', _) => { self.bump(); TokKind::PlusEq }
            (b'-', b'=', _) => { self.bump(); TokKind::MinusEq }
            (b'*', b'=', _) => { self.bump(); TokKind::StarEq }
            (b'/', b'=', _) => { self.bump(); TokKind::SlashEq }
            (b'%', b'=', _) => { self.bump(); TokKind::PercentEq }
            (b'&', b'=', _) => { self.bump(); TokKind::AmpEq }
            (b'|', b'=', _) => { self.bump(); TokKind::PipeEq }
            (b'^', b'=', _) => { self.bump(); TokKind::CaretEq }
            (b'<', b'<', _) => { self.bump(); TokKind::Shl }
            (b'>', b'>', _) => { self.bump(); TokKind::Shr }
            (b'<', b'=', _) => { self.bump(); TokKind::LtEq }
            (b'>', b'=', _) => { self.bump(); TokKind::GtEq }
            (b'=', b'=', _) => { self.bump(); TokKind::EqEq }
            (b'!', b'=', _) => { self.bump(); TokKind::NotEq }
            (b'&', b'&', _) => { self.bump(); TokKind::AmpAmp }
            (b'|', b'|', _) => { self.bump(); TokKind::PipePipe }
            (b'^', b'^', _) => { self.bump(); TokKind::CaretCaret }
            (b'#', _, _) => TokKind::Hash,
            (b'(', _, _) => TokKind::LParen,
            (b')', _, _) => TokKind::RParen,
            (b'[', _, _) => TokKind::LBracket,
            (b']', _, _) => TokKind::RBracket,
            (b'{', _, _) => TokKind::LBrace,
            (b'}', _, _) => TokKind::RBrace,
            (b',', _, _) => TokKind::Comma,
            (b';', _, _) => TokKind::Semi,
            (b':', _, _) => TokKind::Colon,
            (b'.', _, _) => TokKind::Dot,
            (b'?', _, _) => TokKind::Question,
            (b'~', _, _) => TokKind::Tilde,
            (b'+', _, _) => TokKind::Plus,
            (b'-', _, _) => TokKind::Minus,
            (b'*', _, _) => TokKind::Star,
            (b'/', _, _) => TokKind::Slash,
            (b'%', _, _) => TokKind::Percent,
            (b'&', _, _) => TokKind::Amp,
            (b'|', _, _) => TokKind::Pipe,
            (b'^', _, _) => TokKind::Caret,
            (b'!', _, _) => TokKind::Bang,
            (b'<', _, _) => TokKind::Lt,
            (b'>', _, _) => TokKind::Gt,
            (b'=', _, _) => TokKind::Eq,
            (other, _, _) => TokKind::Other(other as char),
        }
    }
}
