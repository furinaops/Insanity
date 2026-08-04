use super::ast::*;
use std::collections::HashMap;

pub struct IrEmitter {
    out: String,
    scopes: Vec<HashMap<String, Type>>,
    struct_defs: HashMap<String, Vec<StructField>>,
    func_returns: HashMap<String, Type>,
    indent: usize,
}

impl IrEmitter {
    pub fn new() -> Self {
        Self {
            out: String::new(),
            scopes: vec![HashMap::new()],
            struct_defs: HashMap::new(),
            func_returns: HashMap::new(),
            indent: 0,
        }
    }

    pub fn emit(program: &Program, freestanding: bool) -> String {
        let mut e = Self::new();
        e.collect(program);

        e.push_line(&format!(
            "module insanity_program\nfreestanding {}",
            if freestanding { "true" } else { "false" }
        ));
        e.out.push('\n');

        for stmt in &program.stmts {
            match stmt {
                Stmt::StructDef { name, fields, attributes, .. } => {
                    e.emit_struct(name, fields, attributes);
                }
                Stmt::FunDecl(f) => e.emit_function(f),
                Stmt::Function { name, body, .. } => {
                    if name == "main" {
                        e.emit_function(&FunDecl {
                            span: (0, 0),
                            name: name.clone(),
                            params: vec![],
                            return_ty: Type::Int,
                            body: body.clone(),
                            attributes: vec![],
                        });
                    }
                }
                Stmt::VarDecl { name, ty, init, attributes, .. } => {
                    e.emit_global(name, ty, init.as_ref(), attributes);
                }
                _ => {}
            }
        }

        e.out
    }

    fn collect(&mut self, program: &Program) {
        for stmt in &program.stmts {
            match stmt {
                Stmt::StructDef { name, fields, .. } => {
                    self.struct_defs.insert(name.clone(), fields.clone());
                }
                Stmt::FunDecl(f) => {
                    self.func_returns.insert(f.name.clone(), f.return_ty.clone());
                }
                Stmt::VarDecl { name, ty, .. } => {
                    self.declare(name, ty.clone());
                }
                _ => {}
            }
        }
    }

    fn declare(&mut self, name: &str, ty: Type) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), ty);
        }
    }

    fn var_type(&self, name: &str) -> Type {
        for scope in self.scopes.iter().rev() {
            if let Some(ty) = scope.get(name) {
                return ty.clone();
            }
        }
        Type::Void
    }

    fn ty(&self, t: &Type) -> String {
        match t {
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
            Type::Ptr(inner) => format!("ptr {}", self.ty(inner)),
            Type::PtrVolatile(inner) => format!("ptrvolatile {}", self.ty(inner)),
            Type::Struct(name) => format!("struct {}", name),
            Type::Array(inner, n) => format!("array {} {}", self.ty(inner), n),
        }
    }

    fn push_line(&mut self, line: &str) {
        for _ in 0..self.indent {
            self.out.push_str("  ");
        }
        self.out.push_str(line);
        self.out.push('\n');
    }

    // --- top-level items ------------------------------------------------------

    fn emit_struct(&mut self, name: &str, fields: &[StructField], attributes: &[Attribute]) {
        let packed = attributes.iter().any(|a| matches!(a, Attribute::Packed));
        let mut line = format!("type {}", name);
        if packed {
            line.push_str(" packed");
        }
        line.push_str(" {");
        self.push_line(&line);
        self.indent += 1;
        for f in fields {
            self.push_line(&format!("field {} {}", f.name, self.ty(&f.ty)));
        }
        self.indent -= 1;
        self.push_line("}");
        self.out.push('\n');
    }

    fn emit_global(&mut self, name: &str, ty: &Type, init: Option<&Expr>, attributes: &[Attribute]) {
        let mut line = format!("global {} : {}", name, self.ty(ty));
        if let Some(init) = init {
            line.push_str(&format!(" = {}", self.expr(init)));
        }
        for attr in attributes {
            match attr {
                Attribute::Section(s) => line.push_str(&format!(" section \"{}\"", escape(s))),
                Attribute::Aligned(a) => line.push_str(&format!(" align {}", a)),
                Attribute::Used => line.push_str(" used"),
                _ => {}
            }
        }
        line.push(';');
        self.push_line(&line);
        self.out.push('\n');
    }

    fn emit_function(&mut self, f: &FunDecl) {
        self.scopes.push(HashMap::new());
        for p in &f.params {
            self.declare(&p.name, p.ty.clone());
        }

        let mut line = format!("fun {} (", f.name);
        for (i, p) in f.params.iter().enumerate() {
            if i > 0 {
                line.push_str(" , ");
            }
            line.push_str(&format!("param {} : {}", p.name, self.ty(&p.ty)));
        }
        line.push_str(&format!(") : {} {{", self.ty(&f.return_ty)));
        self.push_line(&line);

        self.indent += 1;
        for stmt in &f.body {
            self.emit_stmt(stmt);
        }
        self.indent -= 1;
        self.push_line("}");
        self.out.push('\n');

        self.scopes.pop();
    }

    // --- statements -----------------------------------------------------------

    fn emit_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::StructDef { .. } | Stmt::FunDecl(_) | Stmt::Function { .. } => {}
            Stmt::VarBlock { kind, vars, .. } => {
                for v in vars {
                    self.emit_var_decl(v, *kind);
                }
            }
            Stmt::VarDecl { name, ty, init, .. } => {
                self.emit_var_decl_single(name, ty, init.as_ref());
            }
            Stmt::Print { args, .. } => {
                let mut line = String::from("print (");
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        line.push_str(" , ");
                    }
                    line.push_str(&self.expr(a));
                }
                line.push_str(") ;");
                self.push_line(&line);
            }
            Stmt::If { condition, then_block, else_stmt, .. } => {
                self.push_line(&format!("if ( {} ) {{", self.expr(condition)));
                self.indent += 1;
                for s in then_block {
                    self.emit_stmt(s);
                }
                self.indent -= 1;
                self.push_line("}");
                if let Some(else_stmt) = else_stmt {
                    match else_stmt.as_ref() {
                        Stmt::Block(b) => {
                            self.push_line("else block {");
                            self.indent += 1;
                            for s in b {
                                self.emit_stmt(s);
                            }
                            self.indent -= 1;
                            self.push_line("}");
                        }
                        other => {
                            self.push_line("else");
                            self.emit_stmt(other);
                        }
                    }
                }
            }
            Stmt::Block(stmts) => {
                self.push_line("block {");
                self.indent += 1;
                for s in stmts {
                    self.emit_stmt(s);
                }
                self.indent -= 1;
                self.push_line("}");
            }
            Stmt::Return { value, .. } => {
                match value {
                    Some(v) => self.push_line(&format!("return {} ;", self.expr(v))),
                    None => self.push_line("return ;"),
                }
            }
            Stmt::Assign { target, value, .. } => {
                self.push_line(&format!("assign {} = {} ;", self.expr(target), self.expr(value)));
            }
            Stmt::Asm { code, volatile, outputs, inputs, .. } => {
                let mut line = format!(
                    "asm{} ( \"{}\" )",
                    if *volatile { " volatile" } else { "" },
                    escape(code)
                );
                if !outputs.is_empty() {
                    line.push_str(" :");
                    for (i, o) in outputs.iter().enumerate() {
                        line.push_str(if i == 0 { " " } else { " , " });
                        line.push_str(&format!("\"{}\" ( {} )", escape(&o.constraint), self.expr(&o.expr)));
                    }
                } else if !inputs.is_empty() {
                    line.push_str(" :");
                }
                if !inputs.is_empty() {
                    line.push_str(" :");
                    for (i, o) in inputs.iter().enumerate() {
                        line.push_str(if i == 0 { " " } else { " , " });
                        line.push_str(&format!("\"{}\" ( {} )", escape(&o.constraint), self.expr(&o.expr)));
                    }
                }
                line.push_str(" ;");
                self.push_line(&line);
            }
            Stmt::While { condition, body, .. } => {
                self.push_line(&format!("while ( {} ) {{", self.expr(condition)));
                self.indent += 1;
                for s in body {
                    self.emit_stmt(s);
                }
                self.indent -= 1;
                self.push_line("}");
            }
            Stmt::Loop { body, .. } => {
                self.push_line("loop {");
                self.indent += 1;
                for s in body {
                    self.emit_stmt(s);
                }
                self.indent -= 1;
                self.push_line("}");
            }
            Stmt::Break { .. } => {
                self.push_line("break ;");
            }
            Stmt::MemAlloc { target, size, unit, .. } => {
                let unit = match unit {
                    Some(MemUnit::B) => "B",
                    Some(MemUnit::K) => "K",
                    Some(MemUnit::M) => "M",
                    Some(MemUnit::G) => "G",
                    None => "B",
                };
                self.push_line(&format!("memalloc {} {} {} ;", target, self.expr(size), unit));
            }
            Stmt::MemFree { priority, targets, .. } => {
                let mut line = String::from("memfree");
                for _ in 0..*priority {
                    line.push('!');
                }
                line.push_str(" <");
                for (i, t) in targets.iter().enumerate() {
                    line.push_str(if i == 0 { " " } else { " , " });
                    line.push_str(t);
                }
                line.push_str(" > ;");
                self.push_line(&line);
            }
            Stmt::Expr { expr, .. } => {
                self.push_line(&format!("expr {} ;", self.expr(expr)));
            }
            Stmt::Use { .. } => {}
        }
    }

    fn emit_var_decl(&mut self, v: &VarDecl, kind: VarKind) {
        self.declare(&v.name, v.ty.clone());
        let kind_str = match kind {
            VarKind::Static => "static",
            VarKind::Dynamic => "dynamic",
        };
        let mut line = format!("var {} : {} {}", v.name, self.ty(&v.ty), kind_str);
        if let Some(init) = &v.init {
            line.push_str(&format!(" = {}", self.expr(init)));
        }
        line.push_str(" ;");
        self.push_line(&line);
    }

    fn emit_var_decl_single(&mut self, name: &str, ty: &Type, init: Option<&Expr>) {
        self.declare(name, ty.clone());
        let mut line = format!("var {} : {} static", name, self.ty(ty));
        if let Some(init) = init {
            line.push_str(&format!(" = {}", self.expr(init)));
        }
        line.push_str(" ;");
        self.push_line(&line);
    }

    // --- expressions ----------------------------------------------------------

    fn expr(&self, e: &Expr) -> String {
        match e {
            Expr::IntLiteral(v) => format!("intlit {} : int", v),
            Expr::FloatLiteral(f) => format!("floatlit {} : float", fmt_float(*f)),
            Expr::StringLiteral(s) => format!("strlit \"{}\" : str", escape(s)),
            Expr::BoolLiteral(b) => {
                format!("boollit {} : bool", if *b { "true" } else { "false" })
            }
            Expr::Identifier(name) => format!("ident {} : {}", name, self.ty(&self.var_type(name))),
            Expr::AddressOf(inner) => format!("addr {} : {}", self.expr(inner), self.ty(&self.infer_addr(inner))),
            Expr::Deref(inner) => format!("deref {} : {}", self.expr(inner), self.ty(&self.infer(e))),
            Expr::Not(inner) => format!("not {} : {}", self.expr(inner), self.ty(&self.infer(e))),
            Expr::BitNot(inner) => format!("bnot {} : {}", self.expr(inner), self.ty(&self.infer(e))),
            Expr::FieldAccess { expr, field } => {
                format!("field {} {} : {}", self.expr(expr), field, self.ty(&self.infer(e)))
            }
            Expr::ArrayIndex { expr, index } => {
                format!("index {} {} : {}", self.expr(expr), self.expr(index), self.ty(&self.infer(e)))
            }
            Expr::Cast { expr, ty } => format!("cast {} {} : {}", self.expr(expr), self.ty(ty), self.ty(ty)),
            Expr::SizeOf(ty) => format!("sizeof {} : usize", self.ty(ty)),
            Expr::Call { name, args } => {
                let mut s = format!("call {} (", name);
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        s.push_str(" , ");
                    }
                    s.push_str(&self.expr(a));
                }
                let ret = self.func_returns.get(name).cloned().unwrap_or(Type::Void);
                s.push_str(&format!(") : {}", self.ty(&ret)));
                s
            }
            Expr::BinaryOp { lhs, op, rhs } => {
                format!(
                    "binop {} {} {} : {}",
                    binop_str(*op),
                    self.expr(lhs),
                    self.expr(rhs),
                    self.ty(&self.infer_binop(op, lhs, rhs))
                )
            }
        }
    }

    // --- type inference (mirrors sema.rs, non-diagnostic) ----------------------

    fn infer(&self, e: &Expr) -> Type {
        match e {
            Expr::IntLiteral(_) => Type::Int,
            Expr::FloatLiteral(_) => Type::Float,
            Expr::StringLiteral(_) => Type::Str,
            Expr::BoolLiteral(_) => Type::Bool,
            Expr::Identifier(name) => self.var_type(name),
            Expr::AddressOf(inner) => self.infer_addr(inner),
            Expr::Deref(inner) => match self.infer(inner) {
                Type::Ptr(t) | Type::PtrVolatile(t) => *t,
                _ => Type::Void,
            },
            Expr::FieldAccess { expr, field } => self.infer_field(expr, field),
            Expr::Cast { ty, .. } => ty.clone(),
            Expr::BinaryOp { op, lhs, rhs } => self.infer_binop(op, lhs, rhs),
            Expr::Not(inner) => {
                let t = self.infer(inner);
                if Self::is_integer(&t) {
                    t
                } else {
                    Type::Bool
                }
            }
            Expr::BitNot(inner) => {
                let t = self.infer(inner);
                if Self::is_integer(&t) {
                    t
                } else {
                    Type::Void
                }
            }
            Expr::ArrayIndex { expr, .. } => match self.infer(expr) {
                Type::Array(t, _) | Type::Ptr(t) | Type::PtrVolatile(t) => *t,
                _ => Type::Void,
            },
            Expr::SizeOf(_) => Type::Usize,
            Expr::Call { name, .. } => self.func_returns.get(name).cloned().unwrap_or(Type::Void),
        }
    }

    fn infer_addr(&self, inner: &Expr) -> Type {
        match inner {
            Expr::Identifier(name) => match self.var_type(name) {
                Type::Void => Type::Void,
                t => Type::Ptr(Box::new(t)),
            },
            Expr::ArrayIndex { expr, .. } => {
                let base = self.infer(expr);
                match &base {
                    Type::Array(t, _) => Type::Ptr(t.clone()),
                    _ => Type::Ptr(Box::new(base)),
                }
            }
            _ => Type::Void,
        }
    }

    fn infer_field(&self, expr: &Expr, field: &str) -> Type {
        let base = self.infer(expr);
        let struct_ty = match &base {
            Type::Ptr(t) | Type::PtrVolatile(t) => t.as_ref().clone(),
            _ => base.clone(),
        };
        match &struct_ty {
            Type::Struct(name) => self
                .struct_defs
                .get(name)
                .and_then(|fields| fields.iter().find(|f| f.name == field))
                .map(|f| f.ty.clone())
                .unwrap_or(Type::Void),
            _ => Type::Void,
        }
    }

    fn infer_binop(&self, op: &BinOp, lhs: &Expr, rhs: &Expr) -> Type {
        let lt = self.infer(lhs);
        let rt = self.infer(rhs);
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                if Self::is_integer(&lt) && Self::is_integer(&rt) {
                    lt
                } else if Self::is_float(&lt) || Self::is_float(&rt) {
                    if Self::is_float(&lt) {
                        lt
                    } else {
                        rt
                    }
                } else if lt == Type::Str || rt == Type::Str {
                    Type::Str
                } else {
                    Type::Void
                }
            }
            BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge | BinOp::And | BinOp::Or => {
                if lt == Type::Void || rt == Type::Void {
                    Type::Void
                } else {
                    Type::Bool
                }
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                if Self::is_integer(&lt) && Self::is_integer(&rt) {
                    lt
                } else {
                    Type::Void
                }
            }
        }
    }

    fn is_integer(ty: &Type) -> bool {
        matches!(
            ty,
            Type::Int | Type::I8 | Type::I16 | Type::I32 | Type::I64
                | Type::U8 | Type::U16 | Type::U32 | Type::U64
                | Type::Usize | Type::Char | Type::Bool
        )
    }

    fn is_float(ty: &Type) -> bool {
        matches!(ty, Type::Float | Type::F32 | Type::F64)
    }
}

fn binop_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::Div => "div",
        BinOp::Rem => "rem",
        BinOp::Eq => "eq",
        BinOp::Neq => "neq",
        BinOp::Lt => "lt",
        BinOp::Gt => "gt",
        BinOp::Le => "le",
        BinOp::Ge => "ge",
        BinOp::And => "and",
        BinOp::Or => "or",
        BinOp::BitAnd => "band",
        BinOp::BitOr => "bor",
        BinOp::BitXor => "bxor",
        BinOp::Shl => "shl",
        BinOp::Shr => "shr",
    }
}

fn fmt_float(f: f64) -> String {
    let s = format!("{}", f);
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{}.0", s)
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}
