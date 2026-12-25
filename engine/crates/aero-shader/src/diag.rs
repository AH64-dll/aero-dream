//! Source locations, source file table, and multi-error compiler diagnostics.
use std::fmt;

/// Byte-free position pointing into a `SourceTable` file, 1-based line and column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub file: u32,
    pub line: u32,
    pub col: u32,
}

impl Span {
    pub const fn new(file: u32, line: u32, col: u32) -> Self {
        Self { file, line, col }
    }
}

/// Stores original file names and lines so diagnostics can quote source accurately.
#[derive(Clone, Debug, Default)]
pub struct SourceTable {
    files: Vec<SourceFile>,
}

#[derive(Clone, Debug)]
struct SourceFile {
    name: String,
    lines: Vec<String>,
}

impl SourceTable {
    pub fn new() -> Self {
        Self { files: Vec::new() }
    }

    pub fn add_file(&mut self, name: &str, text: &str) -> u32 {
        let id = self.files.len() as u32;
        let mut lines = Vec::new();
        for line in text.split('\n') {
            let trimmed = line.strip_suffix('\r').unwrap_or(line);
            lines.push(trimmed.to_string());
        }
        self.files.push(SourceFile { name: name.to_string(), lines });
        id
    }

    pub fn file_name(&self, id: u32) -> &str {
        match self.files.get(id as usize) {
            Some(f) => f.name.as_str(),
            None => "<unknown>",
        }
    }

    pub fn line_text(&self, id: u32, line: u32) -> &str {
        if line == 0 {
            return "";
        }
        match self.files.get(id as usize) {
            Some(f) => match f.lines.get((line - 1) as usize) {
                Some(s) => s.as_str(),
                None => "",
            },
            None => "",
        }
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }
}

/// Whether a diagnostic blocks compilation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// A single compiler diagnostic pointing at a file, line, column, and quoted source line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub source_line: String,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        writeln!(f, "{}:{}:{}: {kind}: {}", self.file, self.line, self.column, self.message)?;
        if !self.source_line.is_empty() {
            writeln!(f, "  | {}", self.source_line)?;
            let pad = self.column.saturating_sub(1).min(120) as usize;
            let mut spaces = String::with_capacity(pad);
            let src_bytes = self.source_line.as_bytes();
            for i in 0..pad {
                if src_bytes.get(i) == Some(&b'\t') {
                    spaces.push('\t');
                } else {
                    spaces.push(' ');
                }
            }
            writeln!(f, "  | {spaces}^")?;
        }
        Ok(())
    }
}

/// Collection of errors or warnings produced during compilation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagnostics {
    pub items: Vec<Diagnostic>,
}

const MAX_DIAGNOSTICS: usize = 64;

impl Diagnostics {
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn has_errors(&self) -> bool {
        for item in &self.items {
            if item.severity == Severity::Error {
                return true;
            }
        }
        false
    }

    pub fn push_error(&mut self, sources: &SourceTable, span: Span, msg: String) {
        if self.items.len() >= MAX_DIAGNOSTICS {
            return;
        }
        self.items.push(Diagnostic {
            severity: Severity::Error,
            file: sources.file_name(span.file).to_string(),
            line: span.line,
            column: span.col,
            source_line: sources.line_text(span.file, span.line).to_string(),
            message: msg,
        });
    }

    pub fn push_warning(&mut self, sources: &SourceTable, span: Span, msg: String) {
        if self.items.len() >= MAX_DIAGNOSTICS {
            return;
        }
        self.items.push(Diagnostic {
            severity: Severity::Warning,
            file: sources.file_name(span.file).to_string(),
            line: span.line,
            column: span.col,
            source_line: sources.line_text(span.file, span.line).to_string(),
            message: msg,
        });
    }

    /// Push an error when `#line` overrides the displayed file and line.
    pub fn push_raw(
        &mut self,
        severity: Severity,
        file: String,
        line: u32,
        column: u32,
        source_line: String,
        message: String,
    ) {
        if self.items.len() >= MAX_DIAGNOSTICS {
            return;
        }
        self.items.push(Diagnostic { severity, file, line, column, source_line, message });
    }

    pub fn split_warnings(self) -> (Diagnostics, Diagnostics) {
        let mut errs = Diagnostics::new();
        let mut warns = Diagnostics::new();
        for item in self.items {
            if item.severity == Severity::Error {
                errs.items.push(item);
            } else {
                warns.items.push(item);
            }
        }
        (errs, warns)
    }
}

impl fmt::Display for Diagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for item in &self.items {
            fmt::Display::fmt(item, f)?;
        }
        Ok(())
    }
}
