//! Error types shared across all codec, image, audio, and texture decoders.
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    InvalidData,
    UnexpectedEof,
    OutputTooLarge,
    ChecksumMismatch,
    Unsupported,
    DepthLimit,
    Syntax,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecError {
    pub kind: ErrorKind,
    pub offset: Option<usize>,
    pub line: Option<u32>,
    pub col: Option<u32>,
    pub message: String,
}

impl CodecError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, offset: None, line: None, col: None, message: message.into() }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidData, message)
    }

    pub fn eof(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::UnexpectedEof, message)
    }

    pub fn limit(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::OutputTooLarge, message)
    }

    pub fn checksum(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::ChecksumMismatch, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unsupported, message)
    }

    pub fn at(mut self, offset: usize) -> Self {
        self.offset = Some(offset);
        self
    }

    pub fn syntax(line: u32, col: u32, offset: usize, message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Syntax,
            offset: Some(offset),
            line: Some(line),
            col: Some(col),
            message: message.into(),
        }
    }

    pub fn depth(line: u32, col: u32, offset: usize, limit: usize) -> Self {
        Self {
            kind: ErrorKind::DepthLimit,
            offset: Some(offset),
            line: Some(line),
            col: Some(col),
            message: format!("nesting exceeds depth limit {limit}"),
        }
    }
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let (Some(line), Some(col)) = (self.line, self.col) {
            write!(f, "{}:{}: {}", line, col, self.message)
        } else if let Some(off) = self.offset {
            write!(f, "@{}: {}", off, self.message)
        } else {
            write!(f, "{}", self.message)
        }
    }
}

impl std::error::Error for CodecError {}

pub type Result<T> = std::result::Result<T, CodecError>;
