use super::ast::*;
use super::error::Diagnostic;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::types::{BasicType, BasicTypeEnum, BasicMetadataTypeEnum, IntType, StructType as LLVMStructType};
use inkwell::values::CallSiteValue;
use std::convert::TryFrom;
use inkwell::basic_block::BasicBlock;
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FunctionValue, IntValue, PointerValue};
use inkwell::values::ValueKind;
use inkwell::IntPredicate;
use inkwell::targets::{CodeModel, FileType, RelocMode, Target, TargetMachine};
use inkwell::OptimizationLevel;
use std::collections::HashMap;

struct StructInfo<'ctx> {
    fields: Vec<StructField>,
    llvm_type: LLVMStructType<'ctx>,
}

pub struct CodeGen<'ctx> {
    context: &'ctx Context,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    variables: Vec<HashMap<String, VariableInfo<'ctx>>>,
    current_function: Option<FunctionValue<'ctx>>,
    print_fn: Option<FunctionValue<'ctx>>,
    malloc_fn: Option<FunctionValue<'ctx>>,
    free_fn: Option<FunctionValue<'ctx>>,
    freestanding: bool,
    terminated: bool,
    loop_exits: Vec<BasicBlock<'ctx>>,
    struct_map: HashMap<String, StructInfo<'ctx>>,
}

struct VariableInfo<'ctx> {
    ptr: PointerValue<'ctx>,
    ty: Type,
    kind: VarKind,
}

impl<'ctx> CodeGen<'ctx> {
    pub fn new(context: &'ctx Context, module_name: &str, freestanding: bool) -> Self {
        let module = context.create_module(module_name);
        let builder = context.create_builder();

        // Initialize target and set data layout + triple early so LLVM
        // can properly validate inline asm constraints during IR generation.
        let _ = Target::initialize_native(&inkwell::targets::InitializationConfig::default());
        let target_triple = TargetMachine::get_default_triple();
        if let Ok(target) = Target::from_triple(&target_triple) {
            if let Some(tm) = target.create_target_machine(
                &target_triple, "generic", "",
                OptimizationLevel::Default, RelocMode::Default, CodeModel::Default,
            ) {
                module.set_data_layout(&tm.get_target_data().get_data_layout());
                module.set_triple(&target_triple);
            }
        }

        let (print_fn, malloc_fn, free_fn) = if !freestanding {
            let i32_type = context.i32_type();
            let i64_type = context.i64_type();
            let ptr_type = context.ptr_type(inkwell::AddressSpace::default());

            let printf_type = i32_type.fn_type(&[ptr_type.into()], true);
            let print_fn = module.add_function("printf", printf_type, None);

            let malloc_type = ptr_type.fn_type(&[i64_type.into()], false);
            let malloc_fn = module.add_function("malloc", malloc_type, None);

            let free_type = context.void_type().fn_type(&[ptr_type.into()], false);
            let free_fn = module.add_function("free", free_type, None);

            (Some(print_fn), Some(malloc_fn), Some(free_fn))
        } else {
            (None, None, None)
        };

        Self {
            context,
            module,
            builder,
            variables: vec![HashMap::new()],
            current_function: None,
            print_fn,
            malloc_fn,
            free_fn,
            freestanding,
            terminated: false,
            loop_exits: vec![],
            struct_map: HashMap::new(),
        }
    }

    pub fn compile(&mut self, program: &Program) -> Result<(), Vec<Diagnostic>> {
        let mut diagnostics = Vec::new();

        // First pass: create opaque struct types
        for stmt in &program.stmts {
            if let Stmt::StructDef { name, .. } = stmt {
                let struct_type = self.context.opaque_struct_type(name);
                self.struct_map.insert(name.clone(), StructInfo {
                    fields: vec![],
                    llvm_type: struct_type,
                });
            }
        }

        // Second pass: set struct bodies
        for stmt in &program.stmts {
            if let Stmt::StructDef { name, fields, attributes, .. } = stmt {
                let packed = attributes.iter().any(|a| matches!(a, Attribute::Packed));
                let field_types: Vec<BasicTypeEnum> = fields.iter()
                    .map(|f| self.llvm_type(&f.ty))
                    .collect();
                if let Some(info) = self.struct_map.get_mut(name) {
                    info.llvm_type.set_body(&field_types, packed);
                    info.fields = fields.clone();
                }
            }
        }

        // Process global variable declarations
        for stmt in &program.stmts {
            if let Stmt::VarDecl { name, ty, init, attributes, .. } = stmt {
                self.compile_global_var(name, ty, init.as_ref(), attributes);
            }
        }

        let fun_decls: Vec<FunDecl> = program.stmts.iter().filter_map(|stmt| {
            match stmt {
                Stmt::FunDecl(f) => Some(f.clone()),
                Stmt::Function { name, body, span } => {
                    if name == "main" {
                        Some(FunDecl {
                            span: *span,
                            name: name.clone(),
                            params: vec![],
                            return_ty: Type::Int,
                            body: body.clone(),
                            attributes: vec![],
                        })
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }).collect();

        for f in &fun_decls {
            self.declare_function(f);
        }

        for f in &fun_decls {
            self.compile_function_body(f);
        }

        if let Err(err_msg) = self.module.verify() {
            diagnostics.push(Diagnostic {
                severity: crate::error::Severity::Error,
                span: (0, 0),
                message: format!("LLVM verification failed: {}", err_msg),
            });
        }

        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }

        Ok(())
    }

    fn compile_global_var(&mut self, name: &str, ty: &Type, init: Option<&Expr>, attributes: &[Attribute]) {
        let llvm_ty = self.llvm_type(ty);
        let init_val = match init {
            Some(expr) => {
                let val = match self.const_fold_expr(expr) {
                    Some(v) => v,
                    None => self.compile_expr(expr),
                };
                let val = match (val, llvm_ty) {
                    (BasicValueEnum::IntValue(v), BasicTypeEnum::IntType(t)) => {
                        let vw = v.get_type().get_bit_width();
                        let tw = t.get_bit_width();
                        if vw > tw {
                            v.const_truncate(t).into()
                        } else if vw < tw {
                            v.const_truncate_or_bit_cast(t).into()
                        } else {
                            val
                        }
                    }
                    (BasicValueEnum::FloatValue(v), BasicTypeEnum::FloatType(t)) => {
                        let vw = v.get_type().get_bit_width();
                        let tw = t.get_bit_width();
                        if vw != tw {
                            let f = v.get_constant().map_or(0.0, |(f, _)| f);
                            t.const_float(f).into()
                        } else {
                            val
                        }
                    }
                    (BasicValueEnum::IntValue(v), BasicTypeEnum::FloatType(t)) => {
                        let iv = v.get_sign_extended_constant().unwrap_or(0);
                        t.const_float(iv as f64).into()
                    }
                    (BasicValueEnum::FloatValue(v), BasicTypeEnum::IntType(t)) => {
                        let f = v.get_constant().map_or(0.0, |(f, _)| f);
                        t.const_int(f as i64 as u64, false).into()
                    }
                    _ => val,
                };
                Some(val)
            }
            None => None,
        };

        let global = self.module.add_global(llvm_ty, None, name);
        if let Some(val) = init_val {
            global.set_initializer(&val);
        } else {
            global.set_initializer(&llvm_ty.const_zero());
        }

        if let Some(scope) = self.variables.get_mut(0) {
            scope.insert(name.to_string(), VariableInfo {
                ptr: global.as_pointer_value(),
                ty: ty.clone(),
                kind: VarKind::Static,
            });
        }

        for attr in attributes {
            match attr {
                Attribute::Section(s) => global.set_section(Some(s)),
                Attribute::Aligned(a) => global.set_alignment(*a as u32),
                Attribute::Used => { global.set_linkage(inkwell::module::Linkage::Internal); }
                _ => {}
            }
        }
    }

    // Constant-fold an expression for use as a global initializer. Returns
    // None when the expression cannot be folded into a constant (identifiers,
    // calls, etc.); the caller then falls back to compile_expr. Constant
    // arithmetic mirrors compile_binary_op/compile_expr semantics: literals are
    // i64 (ints) / f64 (floats), arithmetic wraps, comparisons/logical ops
    // widen to i32, and shifts are logical.
    fn const_fold_expr(&self, expr: &Expr) -> Option<BasicValueEnum<'ctx>> {
        match expr {
            Expr::IntLiteral(v) => Some(self.context.i64_type().const_int(*v as u64, false).into()),
            Expr::FloatLiteral(v) => Some(self.context.f64_type().const_float(*v).into()),
            Expr::BoolLiteral(v) => Some(self.context.bool_type().const_int(if *v { 1 } else { 0 }, false).into()),
            Expr::Not(inner) => {
                let v = self.const_fold_int(inner)?;
                let b = if v == 0 { 1i64 } else { 0i64 };
                Some(self.context.i32_type().const_int(b as u64, false).into())
            }
            Expr::BitNot(inner) => {
                let v = self.const_fold_int(inner)?;
                Some(self.context.i64_type().const_int((!v) as u64, false).into())
            }
            Expr::Cast { expr: inner, ty } => {
                let v = self.const_fold_expr(inner)?;
                let target_ty = self.llvm_type(ty);
                match (v, target_ty) {
                    (BasicValueEnum::IntValue(iv), BasicTypeEnum::IntType(t)) => {
                        let src = iv.get_type().get_bit_width();
                        let dst = t.get_bit_width();
                        if src > dst {
                            Some(iv.const_truncate(t).into())
                        } else if src == dst {
                            Some(v)
                        } else {
                            None
                        }
                    }
                    (BasicValueEnum::IntValue(iv), BasicTypeEnum::FloatType(t)) => {
                        let iv = iv.get_sign_extended_constant().unwrap_or(0);
                        Some(t.const_float(iv as f64).into())
                    }
                    (BasicValueEnum::FloatValue(fv), BasicTypeEnum::IntType(t)) => {
                        let f = fv.get_constant().map_or(0.0, |(f, _)| f);
                        Some(t.const_int(f as i64 as u64, false).into())
                    }
                    (BasicValueEnum::FloatValue(fv), BasicTypeEnum::FloatType(t)) => {
                        let f = fv.get_constant().map_or(0.0, |(f, _)| f);
                        Some(t.const_float(f).into())
                    }
                    _ => None,
                }
            }
            Expr::BinaryOp { lhs, op, rhs } => {
                let l = self.const_fold_expr(lhs)?;
                let r = self.const_fold_expr(rhs)?;
                match (l, r) {
                    (BasicValueEnum::IntValue(lv), BasicValueEnum::IntValue(rv)) => {
                        let a = lv.get_sign_extended_constant()?;
                        let b = rv.get_sign_extended_constant()?;
                        let res: i64 = match op {
                            BinOp::Add => a.wrapping_add(b),
                            BinOp::Sub => a.wrapping_sub(b),
                            BinOp::Mul => a.wrapping_mul(b),
                            BinOp::Div => { if b == 0 { return None; } a.wrapping_div(b) }
                            BinOp::Rem => { if b == 0 { return None; } a.wrapping_rem(b) }
                            BinOp::Shl => { if b < 0 || b >= 64 { return None; } a.wrapping_shl(b as u32) }
                            BinOp::Shr => { if b < 0 || b >= 64 { return None; } (a as u64).wrapping_shr(b as u32) as i64 }
                            BinOp::BitAnd => a & b,
                            BinOp::BitOr => a | b,
                            BinOp::BitXor => a ^ b,
                            BinOp::And => ((a != 0) && (b != 0)) as i64,
                            BinOp::Or => ((a != 0) || (b != 0)) as i64,
                            BinOp::Eq => (a == b) as i64,
                            BinOp::Neq => (a != b) as i64,
                            BinOp::Lt => (a < b) as i64,
                            BinOp::Gt => (a > b) as i64,
                            BinOp::Le => (a <= b) as i64,
                            BinOp::Ge => (a >= b) as i64,
                        };
                        let ty = match op {
                            BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge
                            | BinOp::And | BinOp::Or => self.context.i32_type(),
                            _ => self.context.i64_type(),
                        };
                        Some(ty.const_int(res as u64, false).into())
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn const_fold_int(&self, expr: &Expr) -> Option<i64> {
        match self.const_fold_expr(expr)? {
            BasicValueEnum::IntValue(v) => v.get_sign_extended_constant(),
            _ => None,
        }
    }

    pub fn emit_object(&self, output_path: &str) -> Result<(), String> {
        let target_triple = self.module.get_triple();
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

        target_machine
            .write_to_file(&self.module, FileType::Object, std::path::Path::new(output_path))
            .map_err(|e| format!("failed to write object file: {}", e))
    }

    pub fn emit_ir(&self) -> String {
        self.module.print_to_string().to_string()
    }

    fn llvm_type(&self, ty: &Type) -> BasicTypeEnum<'ctx> {
        match ty {
            Type::Int | Type::I32 | Type::U32 => self.context.i32_type().into(),
            Type::I8 | Type::U8 | Type::Char => self.context.i8_type().into(),
            Type::I16 | Type::U16 => self.context.i16_type().into(),
            Type::I64 | Type::U64 | Type::Usize => self.context.i64_type().into(),
            Type::Float | Type::F32 => self.context.f32_type().into(),
            Type::F64 => self.context.f64_type().into(),
            Type::Bool => self.context.i32_type().into(),
            Type::Str | Type::Mem => self.context.ptr_type(inkwell::AddressSpace::default()).into(),
            Type::Ptr(_) | Type::PtrVolatile(_) => self.context.ptr_type(inkwell::AddressSpace::default()).into(),
            Type::Struct(name) => {
                match self.struct_map.get(name) {
                    Some(info) => info.llvm_type.as_basic_type_enum(),
                    None => panic!("unknown struct '{}'", name),
                }
            }
            Type::Array(t, n) => {
                let elem_llvm = self.llvm_type(t);
                elem_llvm.array_type(*n as u32).into()
            }
            Type::Void => panic!("void is not a basic type"),
        }
    }

    fn cast_int_to_type(&self, val: BasicValueEnum<'ctx>, target: BasicTypeEnum<'ctx>) -> BasicValueEnum<'ctx> {
        match (val, target) {
            (BasicValueEnum::IntValue(v), BasicTypeEnum::IntType(t)) => {
                let src = v.get_type().get_bit_width();
                let dst = t.get_bit_width();
                if src < dst {
                    self.builder.build_int_s_extend(v, t, "ext").unwrap().into()
                } else if src > dst {
                    self.builder.build_int_truncate(v, t, "trunc").unwrap().into()
                } else {
                    val
                }
            }
            (BasicValueEnum::FloatValue(v), BasicTypeEnum::FloatType(t)) => {
                let src = v.get_type().get_bit_width();
                let dst = t.get_bit_width();
                if src > dst {
                    self.builder.build_float_trunc(v, t, "ftrunc").unwrap().into()
                } else if src < dst {
                    self.builder.build_float_ext(v, t, "fext").unwrap().into()
                } else {
                    val
                }
            }
            (BasicValueEnum::IntValue(v), BasicTypeEnum::FloatType(t)) => {
                self.builder.build_signed_int_to_float(v, t, "inttofloat").unwrap().into()
            }
            (BasicValueEnum::FloatValue(v), BasicTypeEnum::IntType(t)) => {
                self.builder.build_float_to_signed_int(v, t, "floattoint").unwrap().into()
            }
            _ => val,
        }
    }

    fn compile_cast(&self, val: BasicValueEnum<'ctx>, target_ty: BasicTypeEnum<'ctx>, target: &Type) -> BasicValueEnum<'ctx> {
        match (val, target_ty) {
            (BasicValueEnum::IntValue(v), BasicTypeEnum::PointerType(_)) => {
                let ptr_ty = self.context.ptr_type(inkwell::AddressSpace::default());
                self.builder.build_int_to_ptr(v, ptr_ty, "inttoptr").unwrap().into()
            }
            (BasicValueEnum::PointerValue(p), BasicTypeEnum::IntType(t)) => {
                self.builder.build_ptr_to_int(p, t, "ptrtoint").unwrap().into()
            }
            (BasicValueEnum::IntValue(v), BasicTypeEnum::IntType(t)) => {
                let src = v.get_type().get_bit_width();
                let dst = t.get_bit_width();
                if src < dst {
                    self.builder.build_int_s_extend(v, t, "ext").unwrap().into()
                } else if src > dst {
                    self.builder.build_int_truncate(v, t, "trunc").unwrap().into()
                } else {
                    val
                }
            }
            (BasicValueEnum::IntValue(v), BasicTypeEnum::FloatType(t)) => {
                self.builder.build_signed_int_to_float(v, t, "inttofloat").unwrap().into()
            }
            (BasicValueEnum::FloatValue(v), BasicTypeEnum::IntType(t)) => {
                self.builder.build_float_to_signed_int(v, t, "floattoint").unwrap().into()
            }
            (BasicValueEnum::PointerValue(p), BasicTypeEnum::PointerType(_)) => {
                val
            }
            _ => val,
        }
    }

    fn declare_function(&self, f: &FunDecl) {
        let param_tys: Vec<BasicMetadataTypeEnum> = f.params.iter()
            .map(|p| self.llvm_type(&p.ty).into())
            .collect();

        let fn_type = if f.return_ty == Type::Void {
            self.context.void_type().fn_type(&param_tys, false)
        } else {
            self.llvm_type(&f.return_ty).fn_type(&param_tys, false)
        };

        let linkage = if f.name == "_start" {
            Some(inkwell::module::Linkage::External)
        } else {
            None
        };

        self.module.add_function(&f.name, fn_type, linkage);
    }

    fn compile_function_body(&mut self, f: &FunDecl) {
        let function = match self.module.get_function(&f.name) {
            Some(f) => f,
            None => return,
        };

        let entry = self.context.append_basic_block(function, "entry");
        self.builder.position_at_end(entry);

        self.current_function = Some(function);
        self.terminated = false;
        self.enter_scope();

        for (i, param) in f.params.iter().enumerate() {
            if let Some(llvm_param) = function.get_nth_param(i as u32) {
                let alloca = self.builder.build_alloca(self.llvm_type(&param.ty), &param.name).unwrap();
                self.builder.build_store(alloca, llvm_param).unwrap();
                self.declare_variable(&param.name, VariableInfo {
                    ptr: alloca,
                    ty: param.ty.clone(),
                    kind: VarKind::Static,
                });
            }
        }

        for stmt in &f.body {
            if self.terminated {
                break;
            }
            self.compile_stmt(stmt);
        }

        self.finish_function_body(f.return_ty.clone());
        self.exit_scope();
        self.current_function = None;
    }

    fn finish_function_body(&self, return_ty: Type) {
        if self.terminated {
            return;
        }
        match return_ty {
            Type::Void => {
                let _ = self.builder.build_return(None);
            }
            _ => {
                let llvm_ty = self.llvm_type(&return_ty);
                if let BasicTypeEnum::IntType(int_ty) = llvm_ty {
                    let _ = self.builder.build_return(Some(&int_ty.const_zero()));
                } else if let BasicTypeEnum::FloatType(float_ty) = llvm_ty {
                    let _ = self.builder.build_return(Some(&float_ty.const_zero()));
                } else if let BasicTypeEnum::PointerType(ptr_ty) = llvm_ty {
                    let _ = self.builder.build_return(Some(&ptr_ty.const_zero()));
                }
            }
        }
    }

    pub fn emit_object_to_path(&self, path: &str) -> Result<(), String> {
        self.emit_object(path)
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
            Stmt::StructDef { .. } | Stmt::FunDecl(_) | Stmt::Function { .. } => {}
            Stmt::VarBlock { kind, vars, .. } => {
                for v in vars {
                    self.compile_var_decl(v, *kind);
                }
            }
            Stmt::VarDecl { name, ty, init, .. } => {
                self.compile_var_decl_single(name, ty.clone(), init.as_ref());
            }
            Stmt::Print { args, .. } => {
                if !self.freestanding {
                    self.compile_print(args);
                }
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
            Stmt::Return { value, .. } => {
                self.compile_return(value.as_ref());
            }
            Stmt::Assign { target, value, .. } => {
                self.compile_assign(target, value);
            }
            Stmt::Break { .. } => {
                self.compile_break();
            }
            Stmt::Asm { code, volatile, outputs, inputs, .. } => {
                self.compile_asm(code, *volatile, outputs, inputs);
            }
            Stmt::While { condition, body, .. } => {
                self.compile_while(condition, body);
            }
            Stmt::Loop { body, .. } => {
                self.compile_loop(body);
            }
            Stmt::MemAlloc { target, size, unit, .. } => {
                if !self.freestanding {
                    self.compile_mem_alloc(target, size, *unit);
                }
            }
            Stmt::MemFree { targets, .. } => {
                if !self.freestanding {
                    self.compile_mem_free(targets);
                }
            }
            Stmt::Use { .. } => {}
            Stmt::Expr { expr, .. } => {
                self.compile_expr(expr);
            }
        }
    }

    fn compile_return(&mut self, value: Option<&Expr>) {
        let function = match self.current_function {
            Some(f) => f,
            None => return,
        };

        let ret_ty = function.get_type().get_return_type();
        let is_void = ret_ty.is_none();

        match value {
            Some(expr) if !is_void => {
                let val = self.compile_expr(expr);
                let ret_llvm = ret_ty.unwrap();
                let val = self.cast_int_to_type(val, ret_llvm);
                if self.builder.build_return(Some(&val)).is_ok() {
                    self.terminated = true;
                }
            }
            _ => {
                if self.builder.build_return(None).is_ok() {
                    self.terminated = true;
                }
            }
        }
    }

    fn compile_asm(&self, code: &str, volatile: bool, outputs: &[AsmOperand], inputs: &[AsmOperand]) {
        let asm_code = translate_asm_string(code);
        if outputs.is_empty() && inputs.is_empty() {
            let void_type = self.context.void_type();
            let fn_type = void_type.fn_type(&[], false);
            let asm_ptr = self.context.create_inline_asm(
                fn_type,
                asm_code,
                String::new(),
                volatile,
                false,
                None,
                false,
            );
            self.builder.build_indirect_call(fn_type, asm_ptr, &[], "asm_call").unwrap();
            return;
        }

        let input_vals: Vec<BasicValueEnum> = inputs.iter()
            .map(|op| self.compile_expr(&op.expr))
            .collect();
        let input_types: Vec<BasicMetadataTypeEnum> = input_vals.iter()
            .map(|v| v.get_type().into())
            .collect();

        let out_constraints: Vec<&str> = outputs.iter().map(|o| o.constraint.as_str()).collect();
        let in_constraints: Vec<&str> = inputs.iter().map(|i| i.constraint.as_str()).collect();
        let mut all_parts: Vec<&str> = Vec::new();
        all_parts.extend(&out_constraints);
        all_parts.extend(&in_constraints);
        let constraints = all_parts.join(",");

        if outputs.is_empty() {
            let void_type = self.context.void_type();
            let fn_type = void_type.fn_type(&input_types, false);
            let asm_ptr = self.context.create_inline_asm(
                fn_type,
                asm_code,
                constraints,
                volatile,
                false,
                None,
                false,
            );
            let args: Vec<BasicMetadataValueEnum> = input_vals.iter().map(|v| (*v).into()).collect();
            self.builder.build_indirect_call(fn_type, asm_ptr, &args, "asm_call").unwrap();
        } else if outputs.len() == 1 {
            let out_expr = &outputs[0].expr;
            if let Some(ptr) = self.compile_target_ptr(out_expr) {
                if let Some(target_ty) = self.resolve_target_type(out_expr) {
                    let llvm_out_ty = self.llvm_type(&target_ty);
                    let fn_type = llvm_out_ty.fn_type(&input_types, false);
                    let asm_ptr = self.context.create_inline_asm(
                        fn_type,
                        asm_code,
                        constraints,
                        volatile,
                        false,
                        None,
                        false,
                    );
                    let args: Vec<BasicMetadataValueEnum> = input_vals.iter().map(|v| (*v).into()).collect();
                    let call_val = self.builder.build_indirect_call(fn_type, asm_ptr, &args, "asm_result").unwrap();
                    match call_val.try_as_basic_value() {
                        ValueKind::Basic(result) => {
                            let result = self.cast_int_to_type(result, llvm_out_ty);
                            self.builder.build_store(ptr, result).unwrap();
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn compile_while(&mut self, condition: &Expr, body: &[Stmt]) {
        let function = self.current_function.unwrap();
        let i32_type = self.context.i32_type();

        let cond_bb = self.context.append_basic_block(function, "while_cond");
        let body_bb = self.context.append_basic_block(function, "while_body");
        let exit_bb = self.context.append_basic_block(function, "while_exit");

        self.builder.build_unconditional_branch(cond_bb).unwrap();

        self.builder.position_at_end(cond_bb);
        let cond_val = self.compile_expr(condition);
        match cond_val {
            BasicValueEnum::IntValue(v) => {
                let cond_i1 = self.builder.build_int_compare(IntPredicate::NE, v, i32_type.const_zero(), "whilecond").unwrap();
                self.builder.build_conditional_branch(cond_i1, body_bb, exit_bb).unwrap();
            }
            BasicValueEnum::PointerValue(p) => {
                let cond_i1 = self.builder.build_is_not_null(p, "whilecond").unwrap();
                self.builder.build_conditional_branch(cond_i1, body_bb, exit_bb).unwrap();
            }
            _ => {
                self.builder.build_unconditional_branch(body_bb).unwrap();
            }
        };

        self.builder.position_at_end(body_bb);
        self.enter_scope();
        self.loop_exits.push(exit_bb);
        for stmt in body {
            if self.terminated {
                break;
            }
            self.compile_stmt(stmt);
        }
        self.loop_exits.pop();
        self.exit_scope();
        if !self.terminated {
            self.builder.build_unconditional_branch(cond_bb).unwrap();
        }
        self.terminated = false;

        self.builder.position_at_end(exit_bb);
    }

    fn compile_loop(&mut self, body: &[Stmt]) {
        let function = self.current_function.unwrap();

        let loop_bb = self.context.append_basic_block(function, "loop_body");
        let exit_bb = self.context.append_basic_block(function, "loop_exit");

        self.builder.build_unconditional_branch(loop_bb).unwrap();

        self.builder.position_at_end(loop_bb);
        self.enter_scope();
        self.loop_exits.push(exit_bb);
        for stmt in body {
            if self.terminated {
                break;
            }
            self.compile_stmt(stmt);
        }
        self.loop_exits.pop();
        self.exit_scope();
        if !self.terminated {
            self.builder.build_unconditional_branch(loop_bb).unwrap();
        }
        self.terminated = false;

        self.builder.position_at_end(exit_bb);
    }

    fn compile_break(&mut self) {
        if let Some(exit_bb) = self.loop_exits.last() {
            self.builder.build_unconditional_branch(*exit_bb).unwrap();
            self.terminated = true;
        }
    }

    fn compile_var_decl(&mut self, decl: &VarDecl, kind: VarKind) {
        let ptr = self.build_alloca(&decl.ty, &decl.name);

        self.declare_variable(&decl.name, VariableInfo {
            ptr,
            ty: decl.ty.clone(),
            kind,
        });

        if let Some(ref init) = decl.init {
            let store_val = self.compile_expr(init);
            let decl_llvm = self.llvm_type(&decl.ty);
            let store_val = self.cast_int_to_type(store_val, decl_llvm);
            self.builder.build_store(ptr, store_val).unwrap();
        } else if decl.ty == Type::Mem {
            let ptr_type = self.context.ptr_type(inkwell::AddressSpace::default());
            self.builder.build_store(ptr, ptr_type.const_zero()).unwrap();
        }
    }

    fn build_alloca(&self, ty: &Type, name: &str) -> PointerValue<'ctx> {
        match ty {
            Type::Int | Type::I32 | Type::U32 | Type::Bool => {
                self.builder.build_alloca(self.context.i32_type(), name).unwrap()
            }
            Type::I8 | Type::U8 | Type::Char => {
                self.builder.build_alloca(self.context.i8_type(), name).unwrap()
            }
            Type::I16 | Type::U16 => {
                self.builder.build_alloca(self.context.i16_type(), name).unwrap()
            }
            Type::I64 | Type::U64 | Type::Usize => {
                self.builder.build_alloca(self.context.i64_type(), name).unwrap()
            }
            Type::Float | Type::F32 => {
                self.builder.build_alloca(self.context.f32_type(), name).unwrap()
            }
            Type::F64 => {
                self.builder.build_alloca(self.context.f64_type(), name).unwrap()
            }
            Type::Str | Type::Mem => {
                let ptr_type = self.context.ptr_type(inkwell::AddressSpace::default());
                self.builder.build_alloca(ptr_type, name).unwrap()
            }
            Type::Ptr(_) | Type::PtrVolatile(_) => {
                let ptr_type = self.context.ptr_type(inkwell::AddressSpace::default());
                self.builder.build_alloca(ptr_type, name).unwrap()
            }
            Type::Struct(name) => {
                let struct_ty = self.llvm_type(ty);
                self.builder.build_alloca(struct_ty, name).unwrap()
            }
            Type::Array(_, _) => {
                let array_ty = self.llvm_type(ty);
                self.builder.build_alloca(array_ty, name).unwrap()
            }
            Type::Void => unreachable!(),
        }
    }

    fn compile_var_decl_single(&mut self, name: &str, ty: Type, init: Option<&Expr>) {
        let ptr = self.build_alloca(&ty, name);

        self.declare_variable(name, VariableInfo {
            ptr,
            ty: ty.clone(),
            kind: VarKind::Static,
        });

        if let Some(expr) = init {
            let val = self.compile_expr(expr);
            let target_ty = self.llvm_type(&ty);
            let val = self.cast_int_to_type(val, target_ty);
            self.builder.build_store(ptr, val).unwrap();
        }
    }

    fn compile_print(&self, args: &[Expr]) {
        let print_fn = match self.print_fn {
            Some(f) => f,
            None => return,
        };

        for arg in args {
            let val = self.compile_expr(arg);
            match val {
                BasicValueEnum::IntValue(v) => {
                    let fmt = self.builder.build_global_string_ptr("%d", "fmt_int").unwrap();
                    self.builder.build_call(
                        print_fn,
                        &[fmt.as_pointer_value().into(), v.into()],
                        "print_call",
                    ).unwrap();
                }
                BasicValueEnum::FloatValue(v) => {
                    let fmt = self.builder.build_global_string_ptr("%f", "fmt_float").unwrap();
                    let promoted = if v.get_type().get_bit_width() == 32 {
                        self.builder.build_float_ext(v, self.context.f64_type(), "print_fpext").unwrap()
                    } else {
                        v
                    };
                    self.builder.build_call(
                        print_fn,
                        &[fmt.as_pointer_value().into(), promoted.into()],
                        "print_call",
                    ).unwrap();
                }
                BasicValueEnum::PointerValue(v) => {
                    let fmt = self.builder.build_global_string_ptr("%s", "fmt_str").unwrap();
                    self.builder.build_call(
                        print_fn,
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
            if self.terminated {
                break;
            }
            self.compile_stmt(stmt);
        }
        self.exit_scope();
        if !self.terminated {
            self.builder.build_unconditional_branch(merge_bb).unwrap();
        }
        let then_terminated = self.terminated;
        self.terminated = false;

        self.builder.position_at_end(else_bb);
        self.terminated = false;
        match else_stmt {
            Some(Stmt::If { condition: eif_cond, then_block: eif_then, else_stmt: eif_else, .. }) => {
                self.compile_if(eif_cond, eif_then, eif_else.as_ref().map(|s| s.as_ref()));
            }
            Some(Stmt::Block(block)) => {
                self.enter_scope();
                for s in block {
                    if self.terminated {
                        break;
                    }
                    self.compile_stmt(s);
                }
                self.exit_scope();
                if !self.terminated {
                    self.builder.build_unconditional_branch(merge_bb).unwrap();
                }
            }
            Some(stmt) => {
                self.enter_scope();
                self.compile_stmt(stmt);
                self.exit_scope();
                if !self.terminated {
                    self.builder.build_unconditional_branch(merge_bb).unwrap();
                }
            }
            None => {
                self.builder.build_unconditional_branch(merge_bb).unwrap();
            }
        }

        let else_terminated = self.terminated;
        self.terminated = then_terminated && else_terminated;

        if !self.terminated {
            self.builder.position_at_end(merge_bb);
        }
    }

    fn compile_mem_alloc(&self, target: &str, size: &Expr, unit: Option<MemUnit>) {
        let malloc_fn = match self.malloc_fn {
            Some(f) => f,
            None => return,
        };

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
            malloc_fn,
            &[size_i64.into()],
            "malloc_result",
        ).unwrap();

        let result_ptr = result.try_as_basic_value().unwrap_basic().into_pointer_value();
        self.builder.build_store(var_info.ptr, result_ptr).unwrap();
    }

    fn compile_mem_free(&self, targets: &[String]) {
        let free_fn = match self.free_fn {
            Some(f) => f,
            None => return,
        };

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
                    self.builder.build_call(free_fn, &[loaded.into()], "free_call").unwrap();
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
            self.builder.build_call(free_fn, &[loaded.into()], "free_call").unwrap();
            self.builder.build_store(var_info.ptr, ptr_type.const_zero()).unwrap();
        }
    }

    fn compile_assign(&mut self, target: &Expr, value: &Expr) {
        let val = self.compile_expr(value);
        if let Some(ptr) = self.compile_target_ptr(target) {
            if let Some(target_ty) = self.resolve_target_type(target) {
                let llvm_ty = self.llvm_type(&target_ty);
                let val = self.cast_int_to_type(val, llvm_ty);
                self.builder.build_store(ptr, val).unwrap();
            }
        }
    }

    fn compile_target_ptr(&self, target: &Expr) -> Option<PointerValue<'ctx>> {
        match target {
            Expr::Identifier(name) => {
                self.lookup_variable(name).map(|info| info.ptr)
            }
            Expr::FieldAccess { expr, field } => {
                self.compile_field_ptr(expr, field)
            }
            Expr::Deref(inner) => {
                let ptr_val = self.compile_expr(inner);
                match ptr_val {
                    BasicValueEnum::PointerValue(p) => Some(p),
                    _ => None,
                }
            }
            Expr::ArrayIndex { expr, index } => {
                let base_ptr = self.compile_target_ptr(expr)
                    .or_else(|| {
                        let val = self.compile_expr(expr);
                        match val {
                            BasicValueEnum::PointerValue(p) => Some(p),
                            _ => None,
                        }
                    })?;
                let idx = self.compile_expr(index);
                match idx {
                    BasicValueEnum::IntValue(i) => {
                        let base_ty = self.resolve_expr_type(expr);
                        let i64_zero = self.context.i64_type().const_zero();
                        match &base_ty {
                            Type::Array(_, _) => {
                                let llvm_arr_ty = self.llvm_type(&base_ty);
                                let indices = [i64_zero, i];
                                let gep = unsafe { self.builder.build_gep(llvm_arr_ty, base_ptr, &indices, "array_idx").unwrap() };
                                Some(gep)
                            }
                            Type::Ptr(t) | Type::PtrVolatile(t) => {
                                let llvm_elem_ty = self.llvm_type(t);
                                let indices = [i];
                                let gep = unsafe { self.builder.build_gep(llvm_elem_ty, base_ptr, &indices, "ptr_idx").unwrap() };
                                Some(gep)
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn resolve_target_type(&self, target: &Expr) -> Option<Type> {
        match target {
            Expr::Identifier(name) => {
                self.lookup_variable(name).map(|info| info.ty.clone())
            }
            Expr::FieldAccess { expr, field } => {
                self.resolve_field_type(expr, field)
            }
            Expr::Deref(inner) => {
                let inner_ty = self.resolve_expr_type(inner);
                match inner_ty {
                    Type::Ptr(inner) => Some(*inner.clone()),
                    Type::PtrVolatile(inner) => Some(*inner.clone()),
                    _ => None,
                }
            }
            Expr::ArrayIndex { expr, index: _ } => {
                let base = self.resolve_expr_type(expr);
                match &base {
                    Type::Array(t, _) | Type::Ptr(t) | Type::PtrVolatile(t) => Some(*t.clone()),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn resolve_expr_type(&self, expr: &Expr) -> Type {
        match expr {
            Expr::IntLiteral(_) => Type::Int,
            Expr::FloatLiteral(_) => Type::Float,
            Expr::StringLiteral(_) => Type::Str,
            Expr::BoolLiteral(_) => Type::Bool,
            Expr::Identifier(name) => {
                self.lookup_variable(name).map(|info| info.ty.clone()).unwrap_or(Type::Void)
            }
            Expr::AddressOf(inner) => {
                let inner_ty = self.resolve_expr_type(inner);
                Type::Ptr(Box::new(inner_ty))
            }
            Expr::Deref(inner) => {
                let inner_ty = self.resolve_expr_type(inner);
                match inner_ty {
                    Type::Ptr(t) => *t.clone(),
                    Type::PtrVolatile(t) => *t.clone(),
                    _ => Type::Void,
                }
            }
            Expr::FieldAccess { expr, field } => {
                self.resolve_field_type(expr, field).unwrap_or(Type::Void)
            }
            Expr::Cast { ty, .. } => ty.clone(),
            Expr::Call { name, .. } => {
                Type::Void
            }
            Expr::BinaryOp { lhs, op: _, rhs: _ } => {
                self.resolve_expr_type(lhs)
            }
            Expr::Not(inner) => {
                self.resolve_expr_type(inner)
            }
            Expr::BitNot(inner) => {
                self.resolve_expr_type(inner)
            }
            Expr::ArrayIndex { expr, index: _ } => {
                let base = self.resolve_expr_type(expr);
                match &base {
                    Type::Array(t, _) | Type::Ptr(t) | Type::PtrVolatile(t) => *t.clone(),
                    _ => Type::Void,
                }
            }
            Expr::SizeOf(_) => Type::Usize,
        }
    }

    fn resolve_field_type(&self, expr: &Expr, field: &str) -> Option<Type> {
        let base_ty = self.resolve_expr_type(expr);
        let struct_ty = match &base_ty {
            Type::Ptr(inner) | Type::PtrVolatile(inner) => inner.as_ref(),
            _ => &base_ty,
        };
        match struct_ty {
            Type::Struct(struct_name) => {
                let info = self.struct_map.get(struct_name)?;
                info.fields.iter().find(|f| f.name == *field).map(|f| f.ty.clone())
            }
            _ => None,
        }
    }

    fn compile_field_ptr(&self, base_expr: &Expr, field: &str) -> Option<PointerValue<'ctx>> {
        match base_expr {
            Expr::Identifier(name) => {
                let info = self.lookup_variable(name)?;
                let (base_ptr, base_ty) = match &info.ty {
                    Type::Ptr(inner) | Type::PtrVolatile(inner) => {
                        let ptr_ty = self.context.ptr_type(inkwell::AddressSpace::default());
                        let loaded = self.builder.build_load(ptr_ty, info.ptr, name).unwrap();
                        (loaded.into_pointer_value(), *inner.clone())
                    }
                    ty => (info.ptr, ty.clone()),
                };
                self.gep_field(base_ptr, &base_ty, field)
            }
            Expr::FieldAccess { expr: inner, field: inner_field } => {
                let inner_ptr = self.compile_field_ptr(inner, inner_field)?;
                let inner_ty = self.resolve_field_type(inner, inner_field)?;
                self.gep_field(inner_ptr, &inner_ty, field)
            }
            Expr::Deref(inner) => {
                let ptr_val = self.compile_expr(inner);
                match ptr_val {
                    BasicValueEnum::PointerValue(p) => {
                        let inner_ty = self.resolve_expr_type(inner);
                        let pointee_ty = match &inner_ty {
                            Type::Ptr(t) => *t.clone(),
                            Type::PtrVolatile(t) => *t.clone(),
                            _ => return None,
                        };
                        self.gep_field(p, &pointee_ty, field)
                    }
                    _ => None,
                }
            }
            Expr::ArrayIndex { .. } => {
                let ptr = self.compile_target_ptr(base_expr)?;
                let base_ty = self.resolve_expr_type(base_expr);
                self.gep_field(ptr, &base_ty, field)
            }
            _ => None,
        }
    }

    fn gep_field(&self, base_ptr: PointerValue<'ctx>, base_ty: &Type, field: &str) -> Option<PointerValue<'ctx>> {
        let struct_name = match base_ty {
            Type::Struct(n) => n,
            _ => return None,
        };
        let info = self.struct_map.get(struct_name)?;
        let field_idx = info.fields.iter().position(|f| f.name == *field)?;
        let struct_llvm_ty = info.llvm_type;
        Some(self.builder.build_struct_gep(struct_llvm_ty, base_ptr, field_idx as u32, field).unwrap())
    }

    fn compile_expr(&self, expr: &Expr) -> BasicValueEnum<'ctx> {
        match expr {
            Expr::IntLiteral(v) => {
                self.context.i64_type().const_int(*v as u64, false).into()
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
                            Type::Int | Type::I32 | Type::U32 | Type::Bool => {
                                self.builder.build_load(self.context.i32_type(), info.ptr, name).unwrap()
                            }
                            Type::I8 | Type::U8 | Type::Char => {
                                self.builder.build_load(self.context.i8_type(), info.ptr, name).unwrap()
                            }
                            Type::I16 | Type::U16 => {
                                self.builder.build_load(self.context.i16_type(), info.ptr, name).unwrap()
                            }
                            Type::I64 | Type::U64 | Type::Usize => {
                                self.builder.build_load(self.context.i64_type(), info.ptr, name).unwrap()
                            }
                            Type::Float | Type::F32 => {
                                self.builder.build_load(self.context.f32_type(), info.ptr, name).unwrap()
                            }
                            Type::F64 => {
                                self.builder.build_load(self.context.f64_type(), info.ptr, name).unwrap()
                            }
                            Type::Str | Type::Mem => {
                                let ptr_ty = self.context.ptr_type(inkwell::AddressSpace::default());
                                self.builder.build_load(ptr_ty, info.ptr, name).unwrap()
                            }
                            Type::Ptr(_) | Type::PtrVolatile(_) => {
                                let ptr_ty = self.context.ptr_type(inkwell::AddressSpace::default());
                                self.builder.build_load(ptr_ty, info.ptr, name).unwrap()
                            }
                            Type::Struct(_) => {
                                let struct_ty = self.llvm_type(&info.ty);
                                self.builder.build_load(struct_ty, info.ptr, name).unwrap()
                            }
                            Type::Array(_, _) => {
                                // Array variables decay to pointer to first element
                                info.ptr.into()
                            }
                            Type::Void => unreachable!(),
                        };
                        loaded
                    }
                    None => self.context.i32_type().const_zero().into(),
                }
            }
            Expr::AddressOf(inner) => {
                match inner.as_ref() {
                    Expr::Identifier(name) => {
                        match self.lookup_variable(name) {
                            Some(info) => info.ptr.into(),
                            None => self.context.ptr_type(inkwell::AddressSpace::default()).const_zero().into(),
                        }
                    }
                    _ => {
                        self.compile_target_ptr(inner).map(|p| p.into())
                            .unwrap_or_else(|| self.context.ptr_type(inkwell::AddressSpace::default()).const_zero().into())
                    }
                }
            }
            Expr::Deref(inner) => {
                let ptr_val = self.compile_expr(inner);
                let ptr = match ptr_val {
                    BasicValueEnum::PointerValue(p) => p,
                    _ => return self.context.i32_type().const_zero().into(),
                };
                let inner_ty = self.resolve_expr_type(inner);
                let pointee_ty = match inner_ty {
                    Type::Ptr(t) | Type::PtrVolatile(t) => *t,
                    _ => Type::U8,
                };
                let load_ty = self.llvm_type(&pointee_ty);
                self.builder.build_load(load_ty, ptr, "deref").unwrap()
            }
            Expr::FieldAccess { expr, field } => {
                if let Some(ptr) = self.compile_field_ptr(expr, field) {
                    if let Some(field_ty) = self.resolve_field_type(expr, field) {
                        let llvm_ty = self.llvm_type(&field_ty);
                        return self.builder.build_load(llvm_ty, ptr, field).unwrap();
                    }
                }
                self.context.i32_type().const_zero().into()
            }
            Expr::Cast { expr, ty } => {
                let val = self.compile_expr(expr);
                let target_ty = self.llvm_type(ty);
                self.compile_cast(val, target_ty, ty)
            }
            Expr::BinaryOp { lhs, op, rhs } => {
                self.compile_binary_op(lhs, *op, rhs)
            }
            Expr::Not(inner) => {
                let val = self.compile_expr(inner);
                match val {
                    BasicValueEnum::IntValue(v) => {
                        let zero = v.get_type().const_zero();
                        let cmp = self.builder.build_int_compare(IntPredicate::EQ, v, zero, "not").unwrap();
                        self.builder.build_int_z_extend(cmp, self.context.i32_type(), "not_ext").unwrap().into()
                    }
                    _ => self.context.i32_type().const_zero().into(),
                }
            }
            Expr::BitNot(inner) => {
                let val = self.compile_expr(inner);
                match val {
                    BasicValueEnum::IntValue(v) => {
                        let all_ones = v.get_type().const_all_ones();
                        self.builder.build_xor(v, all_ones, "bnot").unwrap().into()
                    }
                    _ => self.context.i32_type().const_zero().into(),
                }
            }
            Expr::ArrayIndex { expr, index } => {
                let base = match self.compile_expr(expr) {
                    BasicValueEnum::PointerValue(p) => p,
                    _ => {
                        match self.compile_target_ptr(expr) {
                            Some(p) => p,
                            None => return self.context.i32_type().const_zero().into(),
                        }
                    }
                };
                let idx = match self.compile_expr(index) {
                    BasicValueEnum::IntValue(i) => i,
                    _ => return self.context.i32_type().const_zero().into(),
                };
                let base_ty = self.resolve_expr_type(expr);
                let i64_zero = self.context.i64_type().const_zero();
                match &base_ty {
                    Type::Array(_, _) => {
                        let llvm_arr_ty = self.llvm_type(&base_ty);
                        let indices = [i64_zero, idx];
                        let gep = unsafe { self.builder.build_gep(llvm_arr_ty, base, &indices, "arr_idx").unwrap() };
                        let elem_ty = self.resolve_expr_type(&Expr::ArrayIndex { expr: expr.clone(), index: index.clone() });
                        let llvm_elem = self.llvm_type(&elem_ty);
                        self.builder.build_load(llvm_elem, gep, "arr_load").unwrap()
                    }
                    Type::Ptr(t) | Type::PtrVolatile(t) => {
                        let llvm_elem_ty = self.llvm_type(t);
                        let indices = [idx];
                        let gep = unsafe { self.builder.build_gep(llvm_elem_ty, base, &indices, "ptr_idx").unwrap() };
                        self.builder.build_load(llvm_elem_ty, gep, "ptr_load").unwrap()
                    }
                    _ => self.context.i32_type().const_zero().into(),
                }
            }
            Expr::SizeOf(ty) => {
                let llvm_ty = self.llvm_type(ty);
                match llvm_ty.size_of() {
                    Some(size) => size.into(),
                    None => self.context.i64_type().const_zero().into(),
                }
            }
            Expr::Call { name, args } => {
                match self.module.get_function(name) {
                    Some(f) => {
                        let param_types = f.get_type().get_param_types();
                        let arg_vals: Vec<BasicValueEnum> = args.iter()
                            .enumerate()
                            .map(|(i, a)| {
                                let v = self.compile_expr(a);
                                match param_types.get(i) {
                                    Some(BasicMetadataTypeEnum::IntType(t)) => match v {
                                        BasicValueEnum::IntValue(iv) => {
                                            let vw = iv.get_type().get_bit_width();
                                            let tw = t.get_bit_width();
                                            if vw < tw {
                                                self.builder.build_int_z_extend(iv, *t, "arg_ext").unwrap().into()
                                            } else if vw > tw {
                                                self.builder.build_int_truncate(iv, *t, "arg_trunc").unwrap().into()
                                            } else {
                                                v
                                            }
                                        }
                                        _ => v,
                                    },
                                    _ => v,
                                }
                            })
                            .collect();
                        let arg_refs: Vec<BasicMetadataValueEnum> = arg_vals.iter()
                            .map(|a| (*a).into())
                            .collect();
                        let call_val = self.builder.build_call(f, &arg_refs, "calltmp").unwrap();
                        match call_val.try_as_basic_value() {
                            ValueKind::Basic(val) => val,
                            ValueKind::Instruction(_) => self.context.i32_type().const_zero().into(),
                        }
                    }
                    None => self.context.i32_type().const_zero().into(),
                }
            }
        }
    }

    fn compile_binary_op(&self, lhs: &Expr, op: BinOp, rhs: &Expr) -> BasicValueEnum<'ctx> {
        let i32_type = self.context.i32_type();
        let lhs_val = self.compile_expr(lhs);
        let rhs_val = self.compile_expr(rhs);

        // Unify integer operand widths
        let (lhs_val, rhs_val) = match (lhs_val, rhs_val) {
            (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                let lw = l.get_type().get_bit_width();
                let rw = r.get_type().get_bit_width();
                if lw < rw {
                    let ext = self.builder.build_int_z_extend(l, r.get_type(), "l_ext").unwrap();
                    (ext.into(), r.into())
                } else if rw < lw {
                    let ext = self.builder.build_int_z_extend(r, l.get_type(), "r_ext").unwrap();
                    (l.into(), ext.into())
                } else {
                    (l.into(), r.into())
                }
            }
            (l, r) => (l, r),
        };

        match op {
            BinOp::Add => {
                match (&lhs_val, &rhs_val) {
                    (BasicValueEnum::PointerValue(p), BasicValueEnum::IntValue(i)) => {
                        let pointee_ty = self.resolve_expr_type(lhs);
                        let llvm_pointee = match &pointee_ty {
                            Type::Ptr(inner) | Type::PtrVolatile(inner) => self.llvm_type(inner),
                        _ => return BasicValueEnum::PointerValue(*p),
                    };
                        let gep = unsafe { self.builder.build_gep(llvm_pointee, *p, &[*i], "ptr_add").unwrap() };
                    BasicValueEnum::PointerValue(gep)
                }
                (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                    self.builder.build_int_add(*l, *r, "addtmp").unwrap().into()
                }
                _ => lhs_val,
            }
        }
        BinOp::Sub => {
            match (&lhs_val, &rhs_val) {
                (BasicValueEnum::PointerValue(p), BasicValueEnum::IntValue(i)) => {
                    let pointee_ty = self.resolve_expr_type(lhs);
                    let llvm_pointee = match &pointee_ty {
                        Type::Ptr(inner) | Type::PtrVolatile(inner) => self.llvm_type(inner),
                        _ => return BasicValueEnum::PointerValue(*p),
                    };
                        let zero = i.get_type().const_zero();
                        let neg = self.builder.build_int_sub(zero, *i, "neg").unwrap();
                        let gep = unsafe { self.builder.build_gep(llvm_pointee, *p, &[neg], "ptr_sub").unwrap() };
                        BasicValueEnum::PointerValue(gep)
                    }
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_int_sub(*l, *r, "subtmp").unwrap().into()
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
            BinOp::Rem => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_int_signed_rem(l, r, "remtmp").unwrap().into()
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
                    (BasicValueEnum::PointerValue(l), BasicValueEnum::PointerValue(r)) => {
                        self.ptr_compare(IntPredicate::EQ, l, r, i32_type)
                    }
                    (BasicValueEnum::PointerValue(l), BasicValueEnum::IntValue(r)) => {
                        self.ptr_int_compare(IntPredicate::EQ, l, r, i32_type)
                    }
                    (BasicValueEnum::IntValue(l), BasicValueEnum::PointerValue(r)) => {
                        self.ptr_int_compare(IntPredicate::EQ, r, l, i32_type)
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
                    (BasicValueEnum::PointerValue(l), BasicValueEnum::PointerValue(r)) => {
                        self.ptr_compare(IntPredicate::NE, l, r, i32_type)
                    }
                    (BasicValueEnum::PointerValue(l), BasicValueEnum::IntValue(r)) => {
                        self.ptr_int_compare(IntPredicate::NE, l, r, i32_type)
                    }
                    (BasicValueEnum::IntValue(l), BasicValueEnum::PointerValue(r)) => {
                        self.ptr_int_compare(IntPredicate::NE, r, l, i32_type)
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
                    (BasicValueEnum::PointerValue(l), BasicValueEnum::PointerValue(r)) => {
                        self.ptr_compare(IntPredicate::ULT, l, r, i32_type)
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
                    (BasicValueEnum::PointerValue(l), BasicValueEnum::PointerValue(r)) => {
                        self.ptr_compare(IntPredicate::UGT, l, r, i32_type)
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
                    (BasicValueEnum::PointerValue(l), BasicValueEnum::PointerValue(r)) => {
                        self.ptr_compare(IntPredicate::ULE, l, r, i32_type)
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
                    (BasicValueEnum::PointerValue(l), BasicValueEnum::PointerValue(r)) => {
                        self.ptr_compare(IntPredicate::UGE, l, r, i32_type)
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
            BinOp::BitAnd => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_and(l, r, "andtmp").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::BitOr => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_or(l, r, "ortmp").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::BitXor => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_xor(l, r, "xortmp").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Shl => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        self.builder.build_left_shift(l, r, "shltmp").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
            BinOp::Shr => {
                match (lhs_val, rhs_val) {
                    (BasicValueEnum::IntValue(l), BasicValueEnum::IntValue(r)) => {
                        // Use unsigned shift (logical) for simplicity
                        self.builder.build_right_shift(l, r, false, "shrtmp").unwrap().into()
                    }
                    _ => lhs_val,
                }
            }
        }
    }

    fn ptr_compare(&self, pred: IntPredicate, l: PointerValue<'ctx>, r: PointerValue<'ctx>, i32_type: IntType<'ctx>) -> BasicValueEnum<'ctx> {
        let i64_type = self.context.i64_type();
        let li = self.builder.build_ptr_to_int(l, i64_type, "ptrtoint_l").unwrap();
        let ri = self.builder.build_ptr_to_int(r, i64_type, "ptrtoint_r").unwrap();
        let cmp = self.builder.build_int_compare(pred, li, ri, "ptrcmp").unwrap();
        self.builder.build_int_z_extend(cmp, i32_type, "bool_ext").unwrap().into()
    }

    fn ptr_int_compare(&self, pred: IntPredicate, l: PointerValue<'ctx>, r: IntValue<'ctx>, i32_type: IntType<'ctx>) -> BasicValueEnum<'ctx> {
        let i64_type = self.context.i64_type();
        let li = self.builder.build_ptr_to_int(l, i64_type, "ptrtoint_l").unwrap();
        let ri = if r.get_type().get_bit_width() != 64 {
            self.builder.build_int_z_extend(r, i64_type, "int_ext").unwrap()
        } else {
            r
        };
        let cmp = self.builder.build_int_compare(pred, li, ri, "ptrcmp").unwrap();
        self.builder.build_int_z_extend(cmp, i32_type, "bool_ext").unwrap().into()
    }
}

// Convert GCC-style inline asm operand syntax to LLVM's:
//   "%%"        -> "%"          (literal percent / AT&T register prefix)
//   "%N"        -> "$N"         (operand reference)
//   "%<mod>N"   -> "${N:<mod>}" (operand reference with size modifier b/w/l/q/h)
fn translate_asm_string(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    let mut out = String::with_capacity(code.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' && i + 1 < chars.len() {
            if chars[i + 1] == '%' {
                out.push('%');
                i += 2;
                continue;
            }
            if chars[i + 1].is_ascii_digit() {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                out.push('$');
                out.push_str(&code[i + 1..j]);
                i = j;
                continue;
            }
            if i + 2 < chars.len()
                && chars[i + 2].is_ascii_digit()
                && matches!(chars[i + 1], 'b' | 'w' | 'l' | 'q' | 'h')
            {
                let mut j = i + 2;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                let modifier = chars[i + 1];
                out.push_str("${");
                out.push_str(&code[i + 2..j]);
                out.push(':');
                out.push(modifier);
                out.push('}');
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}
