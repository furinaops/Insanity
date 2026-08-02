pub type Span = (usize, usize);

#[derive(Debug, Clone)]
pub struct Program {
    pub stmts: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub struct StructField {
    pub span: Span,
    pub name: String,
    pub ty: Type,
}

#[derive(Debug, Clone)]
pub struct AsmOperand {
    pub constraint: String,
    pub expr: Expr,
}

#[derive(Debug, Clone)]
pub struct FunDecl {
    pub span: Span,
    pub name: String,
    pub params: Vec<Param>,
    pub return_ty: Type,
    pub body: Vec<Stmt>,
    pub attributes: Vec<Attribute>,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub span: Span,
    pub name: String,
    pub ty: Type,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Attribute {
    Packed,
    Aligned(u64),
    Section(String),
    Interrupt,
    Naked,
    Volatile,
    Used,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    StructDef {
        span: Span,
        name: String,
        fields: Vec<StructField>,
        attributes: Vec<Attribute>,
    },
    FunDecl(FunDecl),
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
        attributes: Vec<Attribute>,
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
    Return {
        span: Span,
        value: Option<Expr>,
    },
    Assign {
        span: Span,
        target: Expr,
        value: Expr,
    },
    Asm {
        span: Span,
        code: String,
        volatile: bool,
        outputs: Vec<AsmOperand>,
        inputs: Vec<AsmOperand>,
    },
    While {
        span: Span,
        condition: Expr,
        body: Vec<Stmt>,
    },
    Loop {
        span: Span,
        body: Vec<Stmt>,
    },
    Break {
        span: Span,
    },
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
    Use {
        span: Span,
        path: String,
        alias: Option<String>,
        imports: Option<Vec<String>>,
    },
    Expr {
        span: Span,
        expr: Expr,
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
    AddressOf(Box<Expr>),
    Deref(Box<Expr>),
    Not(Box<Expr>),
    BitNot(Box<Expr>),
    FieldAccess {
        expr: Box<Expr>,
        field: String,
    },
    ArrayIndex {
        expr: Box<Expr>,
        index: Box<Expr>,
    },
    Cast {
        expr: Box<Expr>,
        ty: Type,
    },
    SizeOf(Type),
    Call {
        name: String,
        args: Vec<Expr>,
    },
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

#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Int,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    Usize,
    Float,
    F32,
    F64,
    Str,
    Bool,
    Char,
    Mem,
    Void,
    Ptr(Box<Type>),
    PtrVolatile(Box<Type>),
    Struct(String),
    Array(Box<Type>, u64),
}

impl Type {
    pub fn from_str(s: &str) -> Option<Type> {
        match s {
            "int" => Some(Type::Int),
            "i8" => Some(Type::I8),
            "i16" => Some(Type::I16),
            "i32" => Some(Type::I32),
            "i64" => Some(Type::I64),
            "u8" => Some(Type::U8),
            "u16" => Some(Type::U16),
            "u32" => Some(Type::U32),
            "u64" => Some(Type::U64),
            "usize" => Some(Type::Usize),
            "float" => Some(Type::Float),
            "f32" => Some(Type::F32),
            "f64" => Some(Type::F64),
            "str" => Some(Type::Str),
            "bool" => Some(Type::Bool),
            "char" => Some(Type::Char),
            "mem" => Some(Type::Mem),
            "void" => Some(Type::Void),
            _ => None,
        }
    }

    pub fn as_str(&self) -> String {
        match self {
            Type::Int => "int".to_string(),
            Type::I8 => "i8".to_string(),
            Type::I16 => "i16".to_string(),
            Type::I32 => "i32".to_string(),
            Type::I64 => "i64".to_string(),
            Type::U8 => "u8".to_string(),
            Type::U16 => "u16".to_string(),
            Type::U32 => "u32".to_string(),
            Type::U64 => "u64".to_string(),
            Type::Usize => "usize".to_string(),
            Type::Float => "float".to_string(),
            Type::F32 => "f32".to_string(),
            Type::F64 => "f64".to_string(),
            Type::Str => "str".to_string(),
            Type::Bool => "bool".to_string(),
            Type::Char => "char".to_string(),
            Type::Mem => "mem".to_string(),
            Type::Void => "void".to_string(),
            Type::Ptr(t) => format!("*{}", t.as_str()),
            Type::PtrVolatile(t) => format!("*volatile {}", t.as_str()),
            Type::Struct(s) => s.clone(),
            Type::Array(t, n) => format!("[{}; {}]", t.as_str(), n),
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
    Rem,
    Eq,
    Neq,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}
