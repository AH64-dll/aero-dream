//! Abstract syntax tree for Vulkan GLSL 4.60 shaders.
use crate::diag::Span;
use crate::lexer::NumSuffix;
use crate::reflect::MemLayout;

/// Top-level translation unit produced by the parser.
#[derive(Clone, Debug, Default)]
pub struct Unit {
    pub items: Vec<Item>,
}

/// Top-level shader declaration.
#[derive(Clone, Debug)]
pub enum Item {
    LayoutOnly { qual: Qualifiers, span: Span },
    Struct(StructDef),
    Block(BlockDef),
    Var(VarDecl),
    Function(FuncDef),
}

/// Parsed `layout(...)` qualifiers and storage/memory/interpolation keywords.
#[derive(Clone, Debug, Default)]
pub struct Qualifiers {
    pub storage: Option<Storage>,
    pub mem_layout: Option<MemLayout>,
    pub set: Option<u32>,
    pub binding: Option<u32>,
    pub location: Option<u32>,
    pub component: Option<u32>,
    pub index: Option<u32>,
    pub offset: Option<u32>,
    pub align: Option<u32>,
    pub constant_id: Option<u32>,
    pub input_attachment_index: Option<u32>,
    pub push_constant: bool,
    pub buffer_reference: bool,
    pub buffer_reference_align: Option<u32>,
    pub row_major: bool,
    pub column_major: bool,
    pub readonly: bool,
    pub writeonly: bool,
    pub coherent: bool,
    pub volatile: bool,
    pub restrict: bool,
    pub is_const: bool,
    pub flat: bool,
    pub noperspective: bool,
    pub centroid: bool,
    pub sample: bool,
    pub patch: bool,
    pub invariant: bool,
    pub per_primitive: bool,
    pub early_fragment_tests: bool,
    pub origin_upper_left: bool,
    pub local_size: [Option<u32>; 3],
    pub local_size_id: [Option<u32>; 3],
    pub max_vertices: Option<u32>,
    pub max_primitives: Option<u32>,
    pub topology: Option<String>,
    pub image_format: Option<String>,
    pub depth_mode: Option<String>,
    pub has_layout: bool,
}

/// GLSL storage qualifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    In,
    Out,
    InOut,
    Uniform,
    Buffer,
    Shared,
    TaskPayloadShared,
}

/// GLSL type specification with optional array dimensions (`None` = unsized `[]`).
#[derive(Clone, Debug)]
pub struct TypeSpec {
    pub name: String,
    pub dims: Vec<Option<Box<Expr>>>,
    pub span: Span,
}

/// User-defined struct type declaration.
#[derive(Clone, Debug)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<FieldDef>,
    pub span: Span,
}

/// Member field inside a struct or buffer/interface block.
#[derive(Clone, Debug)]
pub struct FieldDef {
    pub qual: Qualifiers,
    pub ty: TypeSpec,
    pub name: String,
    pub dims: Vec<Option<Box<Expr>>>,
    pub span: Span,
}

/// Uniform, storage, push-constant, buffer-reference, or stage interface block.
#[derive(Clone, Debug)]
pub struct BlockDef {
    pub qual: Qualifiers,
    pub block_name: String,
    pub fields: Option<Vec<FieldDef>>,
    pub inst_name: Option<String>,
    pub inst_dims: Vec<Option<Box<Expr>>>,
    pub span: Span,
}

/// Variable declaration (global or local), supporting comma-separated declarators.
#[derive(Clone, Debug)]
pub struct VarDecl {
    pub qual: Qualifiers,
    pub ty: TypeSpec,
    pub name: String,
    pub dims: Vec<Option<Box<Expr>>>,
    pub init: Option<Expr>,
    pub span: Span,
}

/// Function parameter definition.
#[derive(Clone, Debug)]
pub struct Param {
    pub qual: Qualifiers,
    pub ty: TypeSpec,
    pub name: String,
    pub dims: Vec<Option<Box<Expr>>>,
    pub span: Span,
}

/// Function prototype or body definition.
#[derive(Clone, Debug)]
pub struct FuncDef {
    pub ret_ty: TypeSpec,
    pub name: String,
    pub params: Vec<Param>,
    pub body: Option<Vec<Stmt>>,
    pub span: Span,
}

/// Executable statement.
#[derive(Clone, Debug)]
pub enum Stmt {
    Empty,
    Block(Vec<Stmt>),
    Var(VarDecl),
    Expr(Expr),
    If {
        cond: Expr,
        then_body: Box<Stmt>,
        else_body: Option<Box<Stmt>>,
        span: Span,
    },
    While {
        cond: Expr,
        body: Box<Stmt>,
        span: Span,
    },
    DoWhile {
        body: Box<Stmt>,
        cond: Expr,
        span: Span,
    },
    For {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        /// `i++, x += 2.0` has two.
        step: Vec<Expr>,
        body: Box<Stmt>,
        span: Span,
    },
    Switch {
        expr: Expr,
        cases: Vec<SwitchCase>,
        span: Span,
    },
    Break(Span),
    Continue(Span),
    Return(Option<Expr>, Span),
    Discard(Span),
}

/// One `case` or `default` arm in a `switch` statement.
#[derive(Clone, Debug)]
pub struct SwitchCase {
    pub value: Option<Expr>,
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

/// Expression node with its origin span.
#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

/// Expression forms in GLSL 4.60.
#[derive(Clone, Debug)]
pub enum ExprKind {
    BoolLit(bool),
    IntLit(u64, NumSuffix),
    FloatLit(f64, NumSuffix),
    Ident(String),
    InitList(Vec<Expr>),
    NonUniform(Box<Expr>),
    Unary { op: UnaryOp, expr: Box<Expr> },
    Postfix { op: UnaryOp, expr: Box<Expr> },
    Binary { op: BinOp, lhs: Box<Expr>, rhs: Box<Expr> },
    Assign { op: AssignOp, lhs: Box<Expr>, rhs: Box<Expr> },
    Ternary { cond: Box<Expr>, then_e: Box<Expr>, else_e: Box<Expr> },
    Index { base: Box<Expr>, index: Box<Expr> },
    Member { base: Box<Expr>, name: String },
    Call { callee: Box<Expr>, args: Vec<Expr> },
    Ctor { ty: TypeSpec, args: Vec<Expr> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Pos,
    Not,
    BitNot,
    Inc,
    Dec,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Shl,
    Shr,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LogAnd,
    LogOr,
    LogXor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Shl,
    Shr,
    And,
    Or,
    Xor,
}
