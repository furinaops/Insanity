use super::ast::*;
use super::error::{Diagnostic, Severity};
use super::symbol::{Symbol, SymbolTable};

pub struct SemanticAnalyzer {
    pub diagnostics: Vec<Diagnostic>,
    symbols: SymbolTable,
    function_count: usize,
}

impl SemanticAnalyzer {
    pub fn new() -> Self {
        Self {
            diagnostics: Vec::new(),
            symbols: SymbolTable::new(),
            function_count: 0,
        }
    }

    pub fn analyze(&mut self, program: &mut Program) {
        for stmt in &program.stmts {
            if matches!(stmt, Stmt::Function { name, .. } if name == "main") {
                program.has_main = true;
            }
        }

        let stmts = std::mem::take(&mut program.stmts);
        program.stmts = self.check_stmts(stmts);

        if !program.has_main {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                span: (0, 0),
                message: "no 'ini main()' function found in program".to_string(),
            });
        }
    }

    fn check_stmts(&mut self, stmts: Vec<Stmt>) -> Vec<Stmt> {
        stmts.into_iter().filter(|stmt| {
            match stmt {
                Stmt::Function { span, name, body } => {
                    self.check_function(*span, &name, body.clone());
                    true
                }
                Stmt::VarBlock { span, kind, vars } => {
                    self.check_var_block(*span, *kind, &vars);
                    true
                }
                Stmt::VarDecl { span, name, ty, init } => {
                    self.check_var_decl(*span, &name, *ty, VarKind::Static, init.as_ref());
                    true
                }
                Stmt::Print { span, args } => {
                    self.check_print(*span, &args);
                    true
                }
                Stmt::If { span, condition, then_block, else_stmt } => {
                    self.check_if(*span, &condition, &then_block, else_stmt.as_ref().map(|s| s.as_ref()));
                    true
                }
                Stmt::Block(stmts) => {
                    self.symbols.enter_scope();
                    let _ = self.check_stmts(stmts.clone());
                    self.symbols.exit_scope();
                    true
                }
                Stmt::MemAlloc { span, target, size, unit } => {
                    self.check_mem_alloc(*span, &target, &size, *unit);
                    true
                }
                Stmt::MemFree { span, priority: _, targets } => {
                    self.check_mem_free(*span, &targets);
                    true
                }
            }
        }).collect()
    }

    fn check_function(&mut self, span: Span, name: &str, body: Vec<Stmt>) {
        if self.function_count > 0 {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                span,
                message: "only one function ('ini main()') is supported".to_string(),
            });
            return;
        }
        self.function_count += 1;

        if name != "main" {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                span,
                message: format!("function must be 'main', got '{}'", name),
            });
            return;
        }

        self.symbols.enter_scope();
        let _ = self.check_stmts(body);
        self.symbols.exit_scope();
    }

    fn check_var_block(&mut self, span: Span, kind: VarKind, vars: &[VarDecl]) {
        for v in vars {
            self.check_var_decl(v.span, &v.name, v.ty, kind, v.init.as_ref());
        }
    }

    fn check_var_decl(&mut self, span: Span, name: &str, ty: Type, kind: VarKind, init: Option<&Expr>) {
        let sym = Symbol {
            ty,
            kind,
            mem_allocated: false,
        };

        if let Err(msg) = self.symbols.declare(name, sym) {
            self.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                span,
                message: msg,
            });
        }

        if let Some(init_expr) = init {
            let init_ty = self.infer_type(init_expr);
            if init_ty != ty && !matches!(init_ty, Type::Void) {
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
                Stmt::If { span: _, condition: eif_cond, then_block: eif_then, else_stmt: eif_else } => {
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

    fn check_mem_alloc(&mut self, span: Span, target: &str, size: &Expr, unit: Option<MemUnit>) {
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

    fn infer_type(&self, expr: &Expr) -> Type {
        match expr {
            Expr::IntLiteral(_) => Type::Int,
            Expr::FloatLiteral(_) => Type::Float,
            Expr::StringLiteral(_) => Type::Str,
            Expr::BoolLiteral(_) => Type::Bool,
            Expr::Identifier(name) => {
                self.symbols.lookup(name).map(|s| s.ty).unwrap_or(Type::Void)
            }
            Expr::BinaryOp { op, lhs, rhs } => {
                let lhs_ty = self.infer_type(lhs);
                let rhs_ty = self.infer_type(rhs);
                match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                        if lhs_ty == Type::Int && rhs_ty == Type::Int {
                            Type::Int
                        } else if lhs_ty == Type::Float || rhs_ty == Type::Float {
                            Type::Float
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
                }
            }
        }
    }
}
