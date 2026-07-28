pub type Span = (usize, usize);

#[derive(Debug, Clone)]
pub struct Program {
    pub stmts: Vec<Stmt>,
    pub has_main: bool,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Function {
        span: Span,
        name: String,
        body: Vec<Stmt>,
    },
    VarBlock {
        span: Span,
        kind: VarKind,
        vars: Vec<VarDecl>,
    },
    VarDecl {
        span: Span,
        name: String,
        ty: Type,
        init: Option<Expr>,
    },
    Print {
        span: Span,
        args: Vec<Expr>,
    },
    If {
        span: Span,
        condition: Expr,
        then_block: Vec<Stmt>,
        else_stmt: Option<Box<Stmt>>,
    },
    Block(Vec<Stmt>),
    MemAlloc {
        span: Span,
        target: String,
        size: Expr,
        unit: Option<MemUnit>,
    },
    MemFree {
        span: Span,
        priority: u8,
        targets: Vec<String>,
    },
}

#[derive(Debug, Clone)]
pub struct VarDecl {
    pub span: Span,
    pub name: String,
    pub ty: Type,
    pub init: Option<Expr>,
}

#[derive(Debug, Clone)]
pub enum Expr {
    IntLiteral(i64),
    FloatLiteral(f64),
    StringLiteral(String),
    BoolLiteral(bool),
    Identifier(String),
    BinaryOp {
        lhs: Box<Expr>,
        op: BinOp,
        rhs: Box<Expr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VarKind {
    Static,
    Dynamic,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Type {
    Int,
    Float,
    Str,
    Bool,
    Mem,
    Void,
}

impl Type {
    pub fn from_str(s: &str) -> Option<Type> {
        match s {
            "int" => Some(Type::Int),
            "float" => Some(Type::Float),
            "str" => Some(Type::Str),
            "bool" => Some(Type::Bool),
            "mem" => Some(Type::Mem),
            "void" => Some(Type::Void),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Type::Int => "int",
            Type::Float => "float",
            Type::Str => "str",
            Type::Bool => "bool",
            Type::Mem => "mem",
            Type::Void => "void",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MemUnit {
    B,
    K,
    M,
    G,
}

impl MemUnit {
    pub fn multiplier(&self) -> u64 {
        match self {
            MemUnit::B => 1,
            MemUnit::K => 1024,
            MemUnit::M => 1024 * 1024,
            MemUnit::G => 1024 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Neq,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
}
