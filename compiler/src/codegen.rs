use super::ast::*;
use super::error::Diagnostic;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::values::{BasicValueEnum, FunctionValue, PointerValue};
use inkwell::IntPredicate;
use inkwell::targets::{CodeModel, FileType, RelocMode, Target, TargetMachine};
use inkwell::OptimizationLevel;
use std::collections::HashMap;

pub struct CodeGen<'ctx> {
    context: &'ctx Context,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    variables: Vec<HashMap<String, VariableInfo<'ctx>>>,
    current_function: Option<FunctionValue<'ctx>>,
    print_fn: FunctionValue<'ctx>,
    malloc_fn: FunctionValue<'ctx>,
    free_fn: FunctionValue<'ctx>,
}

struct VariableInfo<'ctx> {
    ptr: PointerValue<'ctx>,
    ty: Type,
    kind: VarKind,
}

impl<'ctx> CodeGen<'ctx> {
    pub fn new(context: &'ctx Context, module_name: &str) -> Self {
        let module = context.create_module(module_name);
        let builder = context.create_builder();

        let i32_type = context.i32_type();
        let i8_type = context.i8_type();
        let i64_type = context.i64_type();
        let ptr_type = context.ptr_type(inkwell::AddressSpace::default());

        let printf_type = i32_type.fn_type(&[ptr_type.into()], true);
        let print_fn = module.add_function("printf", printf_type, None);

        let malloc_type = ptr_type.fn_type(&[i64_type.into()], false);
        let malloc_fn = module.add_function("malloc", malloc_type, None);

        let free_type = context.void_type().fn_type(&[ptr_type.into()], false);
        let free_fn = module.add_function("free", free_type, None);

        Self {
            context,
            module,
            builder,
            variables: vec![HashMap::new()],
            current_function: None,
            print_fn,
            malloc_fn,
            free_fn,
        }
    }

    pub fn compile(&mut self, program: &Program) -> Result<(), Vec<Diagnostic>> {
        let mut diagnostics = Vec::new();

        for stmt in &program.stmts {
            self.compile_stmt(stmt);
        }

        if self.module.verify().is_err() {
            diagnostics.push(Diagnostic {
                severity: crate::error::Severity::Error,
                span: (0, 0),
                message: "LLVM module verification failed".to_string(),
            });
        }

        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }

        Ok(())
    }

    pub fn emit_object(&self, output_path: &str) -> Result<(), String> {
        Target::initialize_native(&inkwell::targets::InitializationConfig::default())
            .map_err(|e| format!("target init error: {}", e))?;

        let target_triple = TargetMachine::get_default_triple();
        let target = Target::from_triple(&target_triple)
            .map_err(|e| format!("target lookup error: {}", e))?;

        let target_machine = target
            .create_target_machine(
                &target_triple,
                "generic",
                "",
                OptimizationLevel::Default,
                RelocMode::Default,
                CodeModel::Default,
            )
            .ok_or("failed to create target machine")?;

        self.module.set_data_layout(&target_machine.get_target_data().get_data_layout());
        self.module.set_triple(&target_triple);

        target_machine
            .write_to_file(&self.module, FileType::Object, std::path::Path::new(output_path))
            .map_err(|e| format!("failed to write object file: {}", e))
    }

    pub fn emit_ir(&self) -> String {
        self.module.print_to_string().to_string()
    }

    fn enter_scope(&mut self) {
        self.variables.push(HashMap::new());
    }

    fn exit_scope(&mut self) {
        self.variables.pop();
    }

    fn lookup_variable(&self, name: &str) -> Option<&VariableInfo<'ctx>> {
        for scope in self.variables.iter().rev() {
            if let Some(info) = scope.get(name) {
                return Some(info);
            }
        }
        None
    }

    fn declare_variable(&mut self, name: &str, info: VariableInfo<'ctx>) {
        if let Some(scope) = self.variables.last_mut() {
            scope.insert(name.to_string(), info);
        }
    }

    fn compile_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Function { name, body, .. } => {
                self.compile_function(name, body);
            }
            Stmt::VarBlock { kind, vars, .. } => {
                for v in vars {
                    self.compile_var_decl(v, *kind);
                }
            }
            Stmt::VarDecl { name, ty, init, .. } => {
                self.compile_var_decl_single(name, *ty, init.as_ref());
            }
            Stmt::Print { args, .. } => {
                self.compile_print(args);
            }
            Stmt::If { condition, then_block, else_stmt, .. } => {
                self.compile_if(condition, then_block, else_stmt.as_ref().map(|s| s.as_ref()));
            }
            Stmt::Block(stmts) => {
                self.enter_scope();
                for s in stmts {
                    self.compile_stmt(s);
                }
                self.exit_scope();
            }
            Stmt::MemAlloc { target, size, unit, .. } => {
                self.compile_mem_alloc(target, size, *unit);
            }
            Stmt::MemFree { targets, .. } => {
                self.compile_mem_free(targets);
            }
        }
    }

    fn compile_function(&mut self, name: &str, body: &[Stmt]) {
        let i32_type = self.context.i32_type();
        let fn_type = i32_type.fn_type(&[], false);
        let function = self.module.add_function(name, fn_type, None);
        let entry = self.context.append_basic_block(function, "entry");
        self.builder.position_at_end(entry);

        self.current_function = Some(function);
        self.enter_scope();

        for stmt in body {
            self.compile_stmt(stmt);
        }

        self.builder.build_return(Some(&i32_type.const_zero())).unwrap();
        self.exit_scope();
        self.current_function = None;
    }

    fn compile_var_decl(&mut self, decl: &VarDecl, kind: VarKind) {
        let ptr = match decl.ty {
            Type::Int | Type::Bool => {
                self.builder.build_alloca(self.context.i32_type(), &decl.name).unwrap()
            }
            Type::Float => {
                self.builder.build_alloca(self.context.f64_type(), &decl.name).unwrap()
            }
            Type::Str | Type::Mem => {
                let ptr_type = self.context.ptr_type(inkwell::AddressSpace::default());
                self.builder.build_alloca(ptr_type, &decl.name).unwrap()
            }
            Type::Void => unreachable!(),
        };

        self.declare_variable(&decl.name, VariableInfo {
            ptr,
            ty: decl.ty,
            kind,
        });

        if let Some(ref init) = decl.init {
            let store_val = self.compile_expr(init);
            self.builder.build_store(ptr, store_val).unwrap();
        } else if matches!(decl.ty, Type::Mem) {
            let ptr_type = self.context.ptr_type(inkwell::AddressSpace::default());
            self.builder.build_store(ptr, ptr_type.const_zero()).unwrap();
        }
    }

    fn compile_var_decl_single(&mut self, name: &str, ty: Type, init: Option<&Expr>) {
        let ptr = match ty {
            Type::Int | Type::Bool => {
                self.builder.build_alloca(self.context.i32_type(), name).unwrap()
            }
            Type::Float => {
                self.builder.build_alloca(self.context.f64_type(), name).unwrap()
            }
            Type::Str | Type::Mem => {
                let ptr_type = self.context.ptr_type(inkwell::AddressSpace::default());
                self.builder.build_alloca(ptr_type, name).unwrap()
            }
            Type::Void => unreachable!(),
        };

        self.declare_variable(name, VariableInfo {
            ptr,
            ty,
            kind: VarKind::Static,
        });

        if let Some(expr) = init {
            let val = self.compile_expr(expr);
            self.builder.build_store(ptr, val).unwrap();
        }
    }

    fn compile_print(&mut self, args: &[Expr]) {
        for arg in args {
            let val = self.compile_expr(arg);
            match val {
                BasicValueEnum::IntValue(v) => {
                    let fmt = self.builder.build_global_string_ptr("%d", "fmt_int").unwrap();
                    self.builder.build_call(
                        self.print_fn,
                        &[fmt.as_pointer_value().into(), v.into()],
                        "print_call",
                    ).unwrap();
                }
                BasicValueEnum::FloatValue(v) => {
                    let fmt = self.builder.build_global_string_ptr("%f", "fmt_float").unwrap();
                    self.builder.build_call(
                        self.print_fn,
                        &[fmt.as_pointer_value().into(), v.into()],
                        "print_call",
                    ).unwrap();
                }
                BasicValueEnum::PointerValue(v) => {
                    let fmt = self.builder.build_global_string_ptr("%s", "fmt_str").unwrap();
                    self.builder.build_call(
                        self.print_fn,
                        &[fmt.as_pointer_value().into(), v.into()],
                        "print_call",
                    ).unwrap();
                }
                _ => {}
            }
        }
    }

    fn compile_if(&mut self, condition: &Expr, then_block: &[Stmt], else_stmt: Option<&Stmt>) {
        let function = self.current_function.unwrap();
        let i32_type = self.context.i32_type();

        let cond_val = self.compile_expr(condition);
        let cond_i1 = match cond_val {
            BasicValueEnum::IntValue(v) => {
                self.builder.build_int_compare(IntPredicate::NE, v, i32_type.const_zero(), "ifcond").unwrap()
            }
            _ => return,
        };

        let then_bb = self.context.append_basic_block(function, "if_then");
        let else_bb = self.context.append_basic_block(function, "if_else");
        let merge_bb = self.context.append_basic_block(function, "if_merge");

        self.builder.build_conditional_branch(cond_i1, then_bb, else_bb).unwrap();

        self.builder.position_at_end(then_bb);
        self.enter_scope();
        for stmt in then_block {
            self.compile_stmt(stmt);
        }
        self.exit_scope();
        self.builder.build_unconditional_branch(merge_bb).unwrap();

        self.builder.position_at_end(else_bb);
        match else_stmt {
            Some(Stmt::If { condition: eif_cond, then_block: eif_then, else_stmt: eif_else, .. }) => {
                self.compile_if(eif_cond, eif_then, eif_else.as_ref().map(|s| s.as_ref()));
            }
            Some(Stmt::Block(block)) => {
                self.enter_scope();
                for s in block {
                    self.compile_stmt(s);
                }
                self.exit_scope();
                self.builder.build_unconditional_branch(merge_bb).unwrap();
            }
            Some(stmt) => {
                self.enter_scope();
                self.compile_stmt(stmt);
                self.exit_scope();
                self.builder.build_unconditional_branch(merge_bb).unwrap();
            }
            None => {
                self.builder.build_unconditional_branch(merge_bb).unwrap();
            }
        }

        self.builder.position_at_end(merge_bb);
    }

    fn compile_mem_alloc(&mut self, target: &str, size: &Expr, unit: Option<MemUnit>) {
        let var_info = match self.lookup_variable(target) {
            Some(info) => info,
            None => return,
        };

        let size_val = self.compile_expr(size);
        let size_i64 = match size_val {
            BasicValueEnum::IntValue(v) => {
                let multiplier = unit.map(|u| u.multiplier()).unwrap_or(1);
                let mult_val = self.context.i64_type().const_int(multiplier, false);
                let ext = self.builder.build_int_z_extend(v, self.context.i64_type(), "size_ext").unwrap();
                self.builder.build_int_mul(ext, mult_val, "alloc_size").unwrap()
            }
            _ => return,
        };

        let result = self.builder.build_call(
            self.malloc_fn,
            &[size_i64.into()],
            "malloc_result",
        ).unwrap();

        let result_ptr = result.try_as_basic_value().unwrap_basic().into_pointer_value();
        self.builder.build_store(var_info.ptr, result_ptr).unwrap();
    }

    fn compile_mem_free(&mut self, targets: &[String]) {
        let ptr_type = self.context.ptr_type(inkwell::AddressSpace::default());

        for target in targets {
            if target == "all" {
                let vars_to_free: Vec<PointerValue> = self.variables.iter()
                    .flat_map(|scope| scope.values())
                    .filter(|info| matches!(info.kind, VarKind::Dynamic) && matches!(info.ty, Type::Mem))
                    .map(|info| info.ptr)
                    .collect();

                for ptr in vars_to_free {
                    let loaded = self.builder.build_load(
                        ptr_type,
                        ptr,
                        "loaded_ptr",
                    ).unwrap();
                    self.builder.build_call(self.free_fn, &[loaded.into()], "free_call").unwrap();
                    self.builder.build_store(ptr, ptr_type.const_zero()).unwrap();
                }
                continue;
            }

            let var_info = match self.lookup_variable(target) {
                Some(info) => info,
                None => continue,
            };

            let loaded = self.builder.build_load(
                ptr_type,
                var_info.ptr,
                "loaded_ptr",
            ).unwrap();
            self.builder.build_call(self.free_fn, &[loaded.into()], "free_call").unwrap();
            self.builder.build_store(var_info.ptr, ptr_type.const_zero()).unwrap();
        }
    }

    fn compile_expr(&self, expr: &Expr) -> BasicValueEnum<'ctx> {
        match expr {
            Expr::IntLiteral(v) => {
                self.context.i32_type().const_int(*v as u64, false).into()
            }
            Expr::FloatLiteral(v) => {
                self.context.f64_type().const_float(*v).into()
            }
            Expr::StringLiteral(s) => {
                let global = self.builder.build_global_string_ptr(s, "str").unwrap();
                global.as_pointer_value().into()
            }
            Expr::BoolLiteral(v) => {
                self.context.bool_type().const_int(if *v { 1 } else { 0 }, false).into()
            }
            Expr::Identifier(name) => {
                match self.lookup_variable(name) {
                    Some(info) => {
                        let loaded = match info.ty {
                            Type::Int | Type::Bool => {
                                self.builder.build_load(self.context.i32_type(), info.ptr, name).unwrap()
                            }
                            Type::Float => {
                                self.builder.build_load(self.context.f64_type(), info.ptr, name).unwrap()
                            }
                            Type::Str | Type::Mem => {
                                let ptr_ty = self.context.ptr_type(inkwell::AddressSpace::default());
                                self.builder.build_load(ptr_ty, info.ptr, name).unwrap()
                            }
                            Type::Void => unreachable!(),
                        };
                        loaded
                    }
                    None => self.context.i32_type().const_zero().into(),
                }
            }
            Expr::BinaryOp { lhs, op, rhs } => {
                self.compile_binary_op(lhs, *op, rhs)
            }
        }
    }

    fn compile_binary_op(&self, lhs: &Expr, op: BinOp, rhs: &Expr) -> BasicValueEnum<'ctx> {
        let i32_type = self.context.i32_type();
        let lhs_val = self.compile_expr(lhs);
        let rhs_val = self.compile_expr(rhs);

        match op {
            BinOp::Add => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_int_add(l, r, "addtmp").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Sub => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_int_sub(l, r, "subtmp").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Mul => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_int_mul(l, r, "multmp").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Div => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_int_signed_div(l, r, "divtmp").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Eq => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        let cmp = self.builder.build_int_compare(IntPredicate::EQ, l, r, "cmpeq").unwrap();
                        self.builder.build_int_z_extend(cmp, i32_type, "bool_ext").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Neq => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        let cmp = self.builder.build_int_compare(IntPredicate::NE, l, r, "cmpne").unwrap();
                        self.builder.build_int_z_extend(cmp, i32_type, "bool_ext").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Lt => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        let cmp = self.builder.build_int_compare(IntPredicate::SLT, l, r, "cmplt").unwrap();
                        self.builder.build_int_z_extend(cmp, i32_type, "bool_ext").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Gt => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        let cmp = self.builder.build_int_compare(IntPredicate::SGT, l, r, "cmpgt").unwrap();
                        self.builder.build_int_z_extend(cmp, i32_type, "bool_ext").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Le => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        let cmp = self.builder.build_int_compare(IntPredicate::SLE, l, r, "cmple").unwrap();
                        self.builder.build_int_z_extend(cmp, i32_type, "bool_ext").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Ge => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        let cmp = self.builder.build_int_compare(IntPredicate::SGE, l, r, "cmpge").unwrap();
                        self.builder.build_int_z_extend(cmp, i32_type, "bool_ext").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::And => {
                let zero = i32_type.const_zero();
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        let l_b = self.builder.build_int_compare(IntPredicate::NE, l, zero, "lbool").unwrap();
                        let r_b = self.builder.build_int_compare(IntPredicate::NE, r, zero, "rbool").unwrap();
                        let and = self.builder.build_and(l_b, r_b, "andtmp").unwrap();
                        self.builder.build_int_z_extend(and, i32_type, "bool_ext").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Or => {
                let zero = i32_type.const_zero();
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        let l_b = self.builder.build_int_compare(IntPredicate::NE, l, zero, "lbool").unwrap();
                        let r_b = self.builder.build_int_compare(IntPredicate::NE, r, zero, "rbool").unwrap();
                        let or = self.builder.build_or(l_b, r_b, "ortmp").unwrap();
                        self.builder.build_int_z_extend(or, i32_type, "bool_ext").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
        }
    }
}
