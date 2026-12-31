//! Syntax trees borrow identifiers and literal spellings from the source.
//! Spans include delimiters. No widths or constant values are inferred here.
use crate::{Literal, SourceSpan};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spanned<T> {
    pub kind: T,
    pub span: SourceSpan,
}

pub type Name<'a> = Spanned<&'a str>;
pub type Ast<'a> = SourceFile<'a>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile<'a> {
    pub path: Arc<str>,
    pub items: Vec<FileItem<'a>>,
    pub span: SourceSpan,
}

impl Default for SourceFile<'_> {
    fn default() -> Self {
        let span = SourceSpan::start("<input>");
        Self {
            path: span.file.clone(),
            items: vec![],
            span,
        }
    }
}

pub type FileItem<'a> = Spanned<FileItemKind<'a>>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileItemKind<'a> {
    Timescale(&'a str),
    DefaultNettypeNone,
    DefaultNettypeWire,
    ResetAll,
    Module(ModuleDecl<'a>),
    Parameter(ParamDecl<'a>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleDecl<'a> {
    pub name: Name<'a>,
    pub params: Vec<ParamDecl<'a>>,
    pub ports: Vec<PortDecl<'a>>,
    pub items: Vec<ModuleItem<'a>>,
    pub span: SourceSpan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetKind {
    Wire,
    Reg,
    Logic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataKind {
    Net(NetKind),
    Int,
    Integer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackedRange<'a> {
    pub left: Expr<'a>,
    pub right: Expr<'a>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataType<'a> {
    pub kind: Option<DataKind>,
    /// None preserves omitted signedness.
    pub signed: Option<bool>,
    pub dimensions: Arc<[PackedRange<'a>]>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortDecl<'a> {
    pub name: Name<'a>,
    pub direction: Direction,
    pub ty: Option<DataType<'a>>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamDecl<'a> {
    pub name: Name<'a>,
    pub is_local: bool,
    pub ty: Option<DataType<'a>>,
    pub value_expr: Expr<'a>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeclAssignment<'a> {
    Continuous(Box<Expr<'a>>),
    Initial(Box<Expr<'a>>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetDecl<'a> {
    pub assignment: Option<DeclAssignment<'a>>,
    pub unpacked: Option<Box<PackedRange<'a>>>,
    pub name: Name<'a>,
    pub net_kind: NetKind,
    pub signed: Option<bool>,
    pub dimensions: Arc<[PackedRange<'a>]>,
    pub span: SourceSpan,
}

pub type ModuleItem<'a> = Spanned<ModuleItemKind<'a>>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleItemKind<'a> {
    Error(&'a str),
    Net(NetDecl<'a>),
    Parameter(ParamDecl<'a>),
    Genvar(Name<'a>),
    Assign(ContinuousAssign<'a>),
    Always(Always<'a>),
    Instance(Instance<'a>),
    Generate(Box<Generate<'a>>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContinuousAssign<'a> {
    pub lhs: Expr<'a>,
    pub rhs: Expr<'a>,
    pub span: SourceSpan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Posedge,
    Negedge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlwaysKind<'a> {
    Comb,
    Latch,
    /// Legacy always @* or @(*), with no implicit time-zero event.
    Wildcard,
    Ff {
        edge: Spanned<Edge>,
        sensitivity: Expr<'a>,
        /// Second event in source order. The outer guard identifies which
        /// event is the asynchronous reset during elaboration.
        async_reset: Option<Box<AsyncEvent<'a>>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsyncEvent<'a> {
    pub edge: Spanned<Edge>,
    pub signal: Name<'a>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Always<'a> {
    pub kind: AlwaysKind<'a>,
    pub body: Box<Stmt<'a>>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForLoop<'a> {
    pub index: Name<'a>,
    pub initial: Expr<'a>,
    pub condition: Expr<'a>,
    pub step: Spanned<GenerateStep<'a>>,
    pub body: Stmt<'a>,
}

pub type Stmt<'a> = Spanned<StmtKind<'a>>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StmtKind<'a> {
    For(Box<ForLoop<'a>>),
    Block(Vec<Stmt<'a>>),
    Assign {
        lhs: Expr<'a>,
        nonblocking: bool,
        rhs: Expr<'a>,
    },
    If {
        condition: Expr<'a>,
        then_branch: Box<Stmt<'a>>,
        else_branch: Option<Box<Stmt<'a>>>,
    },
    Case {
        selector: Expr<'a>,
        items: Vec<CaseItem<'a>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseItem<'a> {
    /// None denotes the default arm.
    pub patterns: Option<Vec<Expr<'a>>>,
    pub body: Stmt<'a>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection<'a> {
    /// None denotes an ordered connection.
    pub name: Option<Name<'a>>,
    pub value: Expr<'a>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance<'a> {
    pub module_name: Name<'a>,
    pub instance_name: Name<'a>,
    pub params: Vec<Connection<'a>>,
    pub connections: Vec<Connection<'a>>,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerateBlock<'a> {
    pub label: Option<Name<'a>>,
    pub items: Vec<ModuleItem<'a>>,
    pub span: SourceSpan,
}

pub type Generate<'a> = Spanned<GenerateKind<'a>>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenerateKind<'a> {
    Region(Vec<ModuleItem<'a>>),
    If {
        condition: Expr<'a>,
        then_branch: GenerateBlock<'a>,
        else_branch: Option<GenerateBlock<'a>>,
    },
    For {
        declares_genvar: bool,
        index: Name<'a>,
        initial: Expr<'a>,
        condition: Expr<'a>,
        step: Box<Spanned<GenerateStep<'a>>>,
        body: GenerateBlock<'a>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenerateStep<'a> {
    Assign(Name<'a>, Expr<'a>),
    AddAssign(Name<'a>, Expr<'a>),
    SubAssign(Name<'a>, Expr<'a>),
    PrefixIncrement(Name<'a>),
    PrefixDecrement(Name<'a>),
    Increment(Name<'a>),
    Decrement(Name<'a>),
}

pub type Expr<'a> = Spanned<ExprKind<'a>>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprKind<'a> {
    Literal(Literal<'a>),
    Ident(&'a str),
    Paren(Box<Expr<'a>>),
    Clog2(Box<Expr<'a>>),
    SignCast {
        signed: bool,
        operand: Box<Expr<'a>>,
    },
    Unary {
        op: Spanned<UnaryOp>,
        operand: Box<Expr<'a>>,
    },
    Binary {
        op: Spanned<BinaryOp>,
        lhs: Box<Expr<'a>>,
        rhs: Box<Expr<'a>>,
    },
    Ternary {
        condition: Box<Expr<'a>>,
        then_expr: Box<Expr<'a>>,
        else_expr: Box<Expr<'a>>,
    },
    Concat(Vec<Expr<'a>>),
    Replicate {
        count: Box<Expr<'a>>,
        body: Box<Expr<'a>>,
    },
    Select {
        value: Box<Expr<'a>>,
        select: Spanned<SelectKind<'a>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectKind<'a> {
    Bit(Box<Expr<'a>>),
    Part {
        left: Box<Expr<'a>>,
        right: Box<Expr<'a>>,
    },
    Indexed {
        base: Box<Expr<'a>>,
        ascending: bool,
        width: Box<Expr<'a>>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Plus,
    Minus,
    LogicalNot,
    BitNot,
    ReduceAnd,
    ReduceNand,
    ReduceOr,
    ReduceNor,
    ReduceXor,
    ReduceXnor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Mul,
    Div,
    Pow,
    Add,
    Sub,
    Shl,
    Shr,
    ArithmeticShl,
    ArithmeticShr,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    BitAnd,
    BitXor,
    BitXnor,
    BitOr,
    LogicalAnd,
    LogicalOr,
}
