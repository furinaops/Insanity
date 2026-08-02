use super::ast::*;
use super::error::{Diagnostic, Severity};
use super::symbol::{Symbol, SymbolTable};

use std::collections::HashMap;

pub struct SemanticAnalyzer {
    pub diagnostics: Vec<Diagnostic>,
    symbols: SymbolTable,
    current_function: Option<(String, Type)>,
    struct_defs: HashMap<String, Vec<StructField>>,
}

impl SemanticAnalyzer {
    pub fn new() -> Self {
        Self {
            diagnostics: Vec::new(),
            symbols: SymbolTable::new(),
            current_function: None,
            struct_defs: HashMap::new(),
        }
    }

    pub fn analyze(&mut self, program: &mut Program) {
        // First pass: collect struct definitions
        for stmt in &program.stmts {
            if let Stmt::StructDef { name, fields, .. } = stmt {
                if self.struct_defs.contains_key(name) {
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span: (0, 0),
                        message: format!("duplicate struct definition '{}'", name),
                    });
                }
                // Validate field types don't reference undefined structs
                self.struct_defs.insert(name.clone(), Vec::new());
                for f in fields {
                    self.validate_struct_type(&f.ty, name);
                }
                self.struct_defs.insert(name.clone(), fields.clone());
            }
        }

        // Register all function declarations first
        for stmt in &program.stmts {
            if let Stmt::FunDecl(f) = stmt {
                let sym = Symbol::new_func(f.return_ty.clone());
                if let Err(msg) = self.symbols.declare(&f.name, sym) {
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span: f.span,
                        message: msg,
                    });
                }
            }
        }

        let has_entry = program.stmts.iter().any(|stmt| {
            match stmt {
                Stmt::FunDecl(f) => f.name == "main" || f.name == "_start",
                Stmt::Function { name, .. } => name == "main" || name == "_start",
                _ => false,
            }
        });

        let stmts = std::mem::take(&mut program.stmts);
        program.stmts = self.check_stmts(stmts);

        if !has_entry {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                span: (0, 0),
                message: "no entry point found: define 'fun main()' or 'fun _start()'".to_string(),
            });
        }
    }

    fn validate_struct_type(&mut self, ty: &Type, in_struct: &str) {
        match ty {
            Type::Struct(name) => {
                if !self.struct_defs.contains_key(name) && !Self::builtin_type(name) {
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span: (0, 0),
                        message: format!("struct '{}' used in struct '{}' is not defined", name, in_struct),
                    });
                }
            }
            Type::Ptr(inner) | Type::PtrVolatile(inner) => self.validate_struct_type(inner, in_struct),
            _ => {}
        }
    }

    fn builtin_type(name: &str) -> bool {
        matches!(name, "int" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64"
                      | "usize" | "float" | "f32" | "f64" | "str" | "bool" | "char" | "mem" | "void")
    }

    fn check_stmts(&mut self, stmts: Vec<Stmt>) -> Vec<Stmt> {
        stmts.into_iter().filter(|stmt| {
            match stmt {
                Stmt::StructDef { span, name, fields, .. } => {
                    self.check_struct_def(*span, &name, fields);
                    true
                }
                Stmt::FunDecl(f) => {
                    self.check_fun_decl(f);
                    true
                }
                Stmt::Function { span, name, body } => {
                    self.check_function(*span, &name, body.clone());
                    true
                }
                Stmt::VarBlock { span, kind, vars } => {
                    self.check_var_block(*span, *kind, vars);
                    true
                }
                Stmt::VarDecl { span, name, ty, init, .. } => {
                    self.check_var_decl(*span, &name, ty.clone(), VarKind::Static, init.as_ref());
                    true
                }
                Stmt::Print { span, args } => {
                    self.check_print(*span, args);
                    true
                }
                Stmt::If { span, condition, then_block, else_stmt } => {
                    self.check_if(*span, &condition, then_block, else_stmt.as_ref().map(|s| s.as_ref()));
                    true
                }
                Stmt::Block(stmts) => {
                    self.symbols.enter_scope();
                    let _ = self.check_stmts(stmts.clone());
                    self.symbols.exit_scope();
                    true
                }
                Stmt::Return { span, value } => {
                    self.check_return(*span, value.as_ref());
                    true
                }
                Stmt::Assign { span, target, value } => {
                    let target_ty = self.infer_type(target);
                    let val_ty = self.infer_type(value);
                    if target_ty == Type::Void {
                        self.diagnostics.push(Diagnostic {
                            severity: Severity::Error,
                            span: *span,
                            message: "cannot assign to this expression".to_string(),
                        });
                    } else if !Self::types_compatible(&target_ty, &val_ty) && val_ty != Type::Void {
                        self.diagnostics.push(Diagnostic {
                            severity: Severity::Error,
                            span: *span,
                            message: format!("type mismatch: cannot assign '{}' to '{}'", val_ty.as_str(), target_ty.as_str()),
                        });
                    }
                    true
                }
                Stmt::Asm { span, outputs, inputs, .. } => {
                    for op in outputs.iter().chain(inputs.iter()) {
                        self.infer_type(&op.expr);
                    }
                    true
                }
                Stmt::Break { .. } => {
                    true
                }
                Stmt::While { span, condition, body } => {
                    let cond_ty = self.infer_type(condition);
                    if !matches!(cond_ty, Type::Bool) && !Self::is_integer_type(&cond_ty) {
                        self.diagnostics.push(Diagnostic {
                            severity: Severity::Error,
                            span: *span,
                            message: format!("while condition must be boolean or integer, got '{}'", cond_ty.as_str()),
                        });
                    }
                    self.symbols.enter_scope();
                    let _ = self.check_stmts(body.clone());
                    self.symbols.exit_scope();
                    true
                }
                Stmt::Loop { span: _, body } => {
                    self.symbols.enter_scope();
                    let _ = self.check_stmts(body.clone());
                    self.symbols.exit_scope();
                    true
                }
                Stmt::MemAlloc { span, target, size, unit } => {
                    self.check_mem_alloc(*span, &target, &size, *unit);
                    true
                }
                Stmt::MemFree { span, priority: _, targets } => {
                    self.check_mem_free(*span, targets);
                    true
                }
                Stmt::Use { .. } => {
                    true
                }
                Stmt::Expr { expr, .. } => {
                    let _ = self.infer_type(expr);
                    true
                }
            }
        }).collect()
    }

    fn check_fun_decl(&mut self, f: &FunDecl) {
        let return_ty = f.return_ty.clone();

        self.current_function = Some((f.name.clone(), return_ty));

        self.symbols.enter_scope();

        for param in &f.params {
            let sym = Symbol::new_var(param.ty.clone(), VarKind::Static);
            if let Err(msg) = self.symbols.declare(&param.name, sym) {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span: param.span,
                    message: msg,
                });
            }
        }

        let _ = self.check_stmts(f.body.clone());
        self.symbols.exit_scope();
        self.current_function = None;
    }

    fn check_function(&mut self, span: Span, name: &str, body: Vec<Stmt>) {
        if name != "main" {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                span,
                message: format!("legacy 'ini' functions can only be 'main', got '{}'", name),
            });
            return;
        }

        self.current_function = Some((name.to_string(), Type::Int));
        self.symbols.enter_scope();
        let _ = self.check_stmts(body);
        self.symbols.exit_scope();
        self.current_function = None;
    }

    fn check_return(&mut self, span: Span, value: Option<&Expr>) {
        let current = match &self.current_function {
            Some(info) => info.clone(),
            None => {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span,
                    message: "return statement outside of a function".to_string(),
                });
                return;
            }
        };
        let (func_name, ret_ty) = current;

        match (value, &ret_ty) {
            (Some(_expr), Type::Void) => {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span,
                    message: format!("'{}' returns void, but a value is returned", func_name),
                });
            }
            (None, ty) if *ty != Type::Void => {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span,
                    message: format!("'{}' returns '{}', but no value is returned", func_name, ty.as_str()),
                });
            }
            (Some(expr), ty) => {
                let val_ty = self.infer_type(expr);
                if !Self::types_compatible(ty, &val_ty) && val_ty != Type::Void {
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span,
                        message: format!(
                            "return type mismatch: expected '{}', got '{}'",
                            ty.as_str(),
                            val_ty.as_str()
                        ),
                    });
                }
            }
            (None, _) => {}
        }
    }

    fn check_var_block(&mut self, _span: Span, kind: VarKind, vars: &[VarDecl]) {
        for v in vars {
            self.check_var_decl(v.span, &v.name, v.ty.clone(), kind, v.init.as_ref());
        }
    }

    #[allow(dead_code)]
    fn is_numeric(ty: &Type) -> bool {
        Self::is_integer_type(ty) || Self::is_float_type(ty)
    }

    fn check_struct_def(&mut self, span: Span, name: &str, fields: &[StructField]) {
        for f in fields {
            let ty = &f.ty;
            if let Type::Struct(sname) = ty {
                if !self.struct_defs.contains_key(sname) {
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span: f.span,
                        message: format!("struct '{}' not defined", sname),
                    });
                }
            }
        }
    }

    fn types_compatible(expected: &Type, got: &Type) -> bool {
        if expected == got {
            return true;
        }
        if Self::is_integer_type(expected) && Self::is_integer_type(got) {
            return true;
        }
        if Self::is_float_type(expected) && Self::is_float_type(got) {
            return true;
        }
        match (expected, got) {
            (Type::Ptr(_), Type::Ptr(_)) => true,
            (Type::Struct(a), Type::Struct(b)) if a == b => true,
            (Type::Array(a, _), Type::Array(b, _)) if a == b => true,
            (Type::Array(t, _), other) if t.as_ref() == other => true,
            _ => false,
        }
    }

    fn check_var_decl(&mut self, span: Span, name: &str, ty: Type, kind: VarKind, init: Option<&Expr>) {
        let sym = Symbol::new_var(ty.clone(), kind);

        if let Err(msg) = self.symbols.declare(name, sym) {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                span,
                message: msg,
            });
        }

        if let Some(init_expr) = init {
            let init_ty = self.infer_type(init_expr);
            if !Self::types_compatible(&ty, &init_ty) && !matches!(init_ty, Type::Void) {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span,
                    message: format!("type mismatch: expected '{}', got '{}'", ty.as_str(), init_ty.as_str()),
                });
            }
        }
    }

    fn check_print(&mut self, span: Span, args: &[Expr]) {
        for arg in args {
            let ty = self.infer_type(arg);
            if matches!(ty, Type::Void) {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span,
                    message: "cannot print void expression".to_string(),
                });
            }
        }
    }

    fn check_if(&mut self, span: Span, condition: &Expr, then_block: &[Stmt], else_stmt: Option<&Stmt>) {
        let cond_ty = self.infer_type(condition);
        if !matches!(cond_ty, Type::Bool) {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                span,
                message: format!("if condition must be bool, got '{}'", cond_ty.as_str()),
            });
        }

        self.symbols.enter_scope();
        let _ = self.check_stmts(then_block.to_vec());
        self.symbols.exit_scope();

        if let Some(stmt) = else_stmt {
            match stmt {
                Stmt::If { span: eif_span, condition: eif_cond, then_block: eif_then, else_stmt: eif_else } => {
                    let eif_cond_ty = self.infer_type(eif_cond);
                    if !matches!(eif_cond_ty, Type::Bool) {
                        self.diagnostics.push(Diagnostic {
                            severity: Severity::Error,
                            span: *eif_span,
                            message: format!("else if condition must be bool, got '{}'", eif_cond_ty.as_str()),
                        });
                    }
                    self.symbols.enter_scope();
                    let _ = self.check_stmts(eif_then.clone());
                    self.symbols.exit_scope();
                    self.check_else_stmt(eif_else.as_ref().map(|s| s.as_ref()));
                }
                Stmt::Block(block) => {
                    self.symbols.enter_scope();
                    let _ = self.check_stmts(block.clone());
                    self.symbols.exit_scope();
                }
                _ => {
                    self.check_stmts(vec![stmt.clone()]);
                }
            }
        }
    }

    fn check_else_stmt(&mut self, else_stmt: Option<&Stmt>) {
        if let Some(stmt) = else_stmt {
            match stmt {
                Stmt::If { span: _, condition: _eif_cond, then_block: eif_then, else_stmt: eif_else } => {
                    self.symbols.enter_scope();
                    let _ = self.check_stmts(eif_then.clone());
                    self.symbols.exit_scope();
                    self.check_else_stmt(eif_else.as_ref().map(|s| s.as_ref()));
                }
                Stmt::Block(block) => {
                    self.symbols.enter_scope();
                    let _ = self.check_stmts(block.clone());
                    self.symbols.exit_scope();
                }
                _ => {
                    self.check_stmts(vec![stmt.clone()]);
                }
            }
        }
    }

    fn check_mem_alloc(&mut self, span: Span, target: &str, size: &Expr, _unit: Option<MemUnit>) {
        match self.symbols.lookup(target) {
            None => {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span,
                    message: format!("undefined variable '{}'", target),
                });
            }
            Some(s) if s.kind != VarKind::Dynamic => {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span,
                    message: format!("cannot allocate memory to static variable '{}'", target),
                });
            }
            Some(s) if s.ty != Type::Mem => {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span,
                    message: format!("can only allocate memory to 'mem' type variable, '{}' is '{}'", target, s.ty.as_str()),
                });
            }
            Some(_) => {
                let size_ty = self.infer_type(size);
                if !matches!(size_ty, Type::Int) {
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span,
                        message: "memory allocation size must be an integer".to_string(),
                    });
                }
                if let Some(sym) = self.symbols.lookup_mut(target) {
                    sym.mem_allocated = true;
                }
            }
        }
    }

    fn check_mem_free(&mut self, span: Span, targets: &[String]) {
        for target in targets {
            if target == "all" {
                continue;
            }
            match self.symbols.lookup(target) {
                None => {
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span,
                        message: format!("undefined variable '{}'", target),
                    });
                }
                Some(s) if !s.mem_allocated => {
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Warning,
                        span,
                        message: format!("freeing '{}' which was never allocated", target),
                    });
                }
                Some(s) if s.kind != VarKind::Dynamic => {
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span,
                        message: format!("cannot free static variable '{}'", target),
                    });
                }
                Some(_) => {}
            }
        }
    }

    #[allow(dead_code)]
    fn is_integer_type(ty: &Type) -> bool {
        matches!(ty, Type::Int | Type::I8 | Type::I16 | Type::I32 | Type::I64
                     | Type::U8 | Type::U16 | Type::U32 | Type::U64
                     | Type::Usize | Type::Char | Type::Bool)
    }

    fn is_float_type(ty: &Type) -> bool {
        matches!(ty, Type::Float | Type::F32 | Type::F64)
    }

    fn infer_type(&mut self, expr: &Expr) -> Type {
        match expr {
            Expr::IntLiteral(_) => Type::Int,
            Expr::FloatLiteral(_) => Type::Float,
            Expr::StringLiteral(_) => Type::Str,
            Expr::BoolLiteral(_) => Type::Bool,
            Expr::Identifier(name) => {
                self.symbols.lookup(name).map(|s| s.ty.clone()).unwrap_or(Type::Void)
            }
            Expr::AddressOf(inner) => {
                match inner.as_ref() {
                    Expr::Identifier(name) => {
                        match self.symbols.lookup(name) {
                            Some(sym) => Type::Ptr(Box::new(sym.ty.clone())),
                            None => Type::Void,
                        }
                    }
                    Expr::ArrayIndex { expr, index: _ } => {
                        let base_ty = self.infer_type(expr);
                        match &base_ty {
                            Type::Array(t, _) => Type::Ptr(t.clone()),
                            _ => Type::Ptr(Box::new(base_ty)),
                        }
                    }
                    _ => Type::Void,
                }
            }
            Expr::Deref(inner) => {
                let inner_ty = self.infer_type(inner);
                match inner_ty {
                    Type::Ptr(inner) => *inner.clone(),
                    Type::PtrVolatile(inner) => *inner.clone(),
                    _ => Type::Void,
                }
            }
            Expr::FieldAccess { expr, field } => {
                self.infer_field_type(expr, field)
            }
            Expr::Cast { ty, .. } => {
                ty.clone()
            }
            Expr::BinaryOp { op, lhs, rhs } => {
                let lhs_ty = self.infer_type(lhs);
                let rhs_ty = self.infer_type(rhs);
                match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                        if Self::is_integer_type(&lhs_ty) && Self::is_integer_type(&rhs_ty) {
                            lhs_ty
                        } else if Self::is_float_type(&lhs_ty) || Self::is_float_type(&rhs_ty) {
                            if Self::is_float_type(&lhs_ty) { lhs_ty } else { rhs_ty }
                        } else if lhs_ty == Type::Str || rhs_ty == Type::Str {
                            Type::Str
                        } else {
                            Type::Void
                        }
                    }
                    BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge | BinOp::And | BinOp::Or => {
                        if lhs_ty == Type::Void || rhs_ty == Type::Void {
                            Type::Void
                        } else {
                            Type::Bool
                        }
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                        if Self::is_integer_type(&lhs_ty) && Self::is_integer_type(&rhs_ty) {
                            lhs_ty
                        } else {
                            Type::Void
                        }
                    }
                }
            }
            Expr::Not(inner) => {
                let inner_ty = self.infer_type(inner);
                if Self::is_integer_type(&inner_ty) { inner_ty } else { Type::Bool }
            }
            Expr::BitNot(inner) => {
                let inner_ty = self.infer_type(inner);
                if Self::is_integer_type(&inner_ty) { inner_ty } else { Type::Void }
            }
            Expr::ArrayIndex { expr, index } => {
                let base_ty = self.infer_type(expr);
                let _index_ty = self.infer_type(index);
                match &base_ty {
                    Type::Array(element_ty, _) => *element_ty.clone(),
                    Type::Ptr(element_ty) => *element_ty.clone(),
                    Type::PtrVolatile(element_ty) => *element_ty.clone(),
                    _ => Type::Void,
                }
            }
            Expr::SizeOf(_) => Type::Usize,
            Expr::Call { name, args } => {
                match self.symbols.lookup(name) {
                    Some(sym) => sym.return_ty.clone().unwrap_or(Type::Void),
                    None => Type::Void,
                }
            }
        }
    }

    fn infer_field_type(&mut self, expr: &Expr, field: &str) -> Type {
        let base_ty = self.infer_type(expr);
        let struct_ty = match &base_ty {
            Type::Ptr(inner) | Type::PtrVolatile(inner) => inner.as_ref().clone(),
            _ => base_ty.clone(),
        };
        match &struct_ty {
            Type::Struct(name) => {
                match self.struct_defs.get(name) {
                    Some(fields) => {
                        fields.iter()
                            .find(|f| f.name == *field)
                            .map(|f| f.ty.clone())
                            .unwrap_or_else(|| {
                                self.diagnostics.push(Diagnostic {
                                    severity: Severity::Error,
                                    span: (0, 0),
                                    message: format!("struct '{}' has no field '{}'", name, field),
                                });
                                Type::Void
                            })
                    }
                    None => Type::Void,
                }
            }
            _ => {
                self.diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    span: (0, 0),
                    message: format!("cannot access field on non-struct type '{}'", base_ty.as_str()),
                });
                Type::Void
            }
        }
    }
}
