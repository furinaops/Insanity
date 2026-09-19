mod ast;
mod codegen;
mod error;
mod lexer;
mod parser_helpers;
mod sema;
mod symbol;

#[allow(unused)]
#[rustfmt::skip]
mod parser;

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

use ast::{Expr, Stmt, Type};
use inkwell::context::Context;
use inkwell::OptimizationLevel;

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        eprintln!("Usage: insane --f <file> [--b <output>] [--freestanding] [--linker <ld>]");
        eprintln!("   or: insanity build <file> -o <output>");
        eprintln!("   or: insanity check <file>");
        eprintln!("   or: insanity emit-ir <file>");
        std::process::exit(1);
    }

    let cmd = &args[1];

    match cmd.as_str() {
        "build" => cmd_build(&args),
        "check" => cmd_check(&args),
        "emit-ir" => cmd_emit_ir(&args),
        "help" | "--help" | "-h" => help(),
        "--f" => cmd_insane(&args),
        _ => {
            eprintln!("Unknown command '{}'. Use 'insane --help' for usage.", cmd);
            std::process::exit(1);
        }
    }
}

fn help() {
    println!("Usage: insane --f <file> [options]");
    println!();
    println!("Options:");
    println!("  --f <file>                    Input .insanity file");
    println!("  --b <output>                  Output binary (default: a.out)");
    println!("  --opt <0-3>                   LLVM optimization level (default: 0)");
    println!("  --freestanding                Build without libc (kernel mode)");
    println!("  --linker <file>               Custom linker script");
    println!();
    println!("Commands:");
    println!("  build <file> -o <output>      Compile to native binary (legacy)");
    println!("  check <file>                  Lex + parse + type-check only");
    println!("  emit-ir <file>                Print LLVM IR");
}

fn cmd_insane(args: &[String]) {
    let input_file = get_flag(args, "--f").unwrap_or_else(|| {
        eprintln!("error: --f <file> is required");
        std::process::exit(1);
    });
    let output_file = get_flag(args, "--b").unwrap_or_else(|| "a.out".to_string());
    let freestanding = has_flag(args, "--freestanding");
    let linker_script = get_flag(args, "--linker");
    let extra_objs: Vec<String> = get_all_flags(args, "--obj");

    let source = match fs::read_to_string(&input_file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: could not read '{}': {}", input_file, e);
            std::process::exit(1);
        }
    };

    let prog = match compile_source(&source) {
        Ok(p) => p,
        Err(_) => std::process::exit(1),
    };

    let context = Context::create();
    let mut codegen = codegen::CodeGen::new(&context, "insanity_program", freestanding, get_opt_level(args));

    if let Err(diags) = codegen.compile(&prog) {
        for d in &diags {
            eprintln!("error: {}", d.message);
        }
        std::process::exit(1);
    }

    let obj_path = format!("{}.o", output_file);
    if let Err(e) = codegen.emit_object(&obj_path) {
        eprintln!("codegen error: {}", e);
        std::process::exit(1);
    }

    if freestanding {
        let mut link_cmd = Command::new("ld");

        if let Some(ref ld_script) = linker_script {
            if Path::new(ld_script).exists() {
                link_cmd.arg("-T").arg(ld_script);
            } else {
                eprintln!("error: linker script '{}' not found", ld_script);
                std::process::exit(1);
            }
        }

        let link_result = link_cmd
            .arg("-o")
            .arg(&output_file)
            .args(&extra_objs)
            .arg(&obj_path)
            .status();

        match link_result {
            Ok(status) if status.success() => {
                let _ = fs::remove_file(&obj_path);
                println!("built: {} (freestanding)", output_file);
            }
            Ok(_) => {
                eprintln!("linker error");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("linker error: {}", e);
                std::process::exit(1);
            }
        }
    } else {
        let std_dir = get_std_dir();
        let link_result = Command::new("cc")
            .arg("-no-pie")
            .arg("-o")
            .arg(&output_file)
            .arg(&obj_path)
            .arg("-L")
            .arg(&std_dir)
            .arg("-l:io.o")
            .arg("-l:mem.o")
            .arg("-lc")
            .status();

        match link_result {
            Ok(status) if status.success() => {
                let _ = fs::remove_file(&obj_path);
                println!("built: {}", output_file);
            }
            Ok(_) => {
                eprintln!("linker error");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("linker error: {}", e);
                std::process::exit(1);
            }
        }
    }
}

fn get_flag(args: &[String], flag: &str) -> Option<String> {
    let mut i = 1;
    while i < args.len() {
        if args[i] == flag && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

fn get_opt_level(args: &[String]) -> OptimizationLevel {
    match get_flag(args, "--opt").as_deref() {
        Some("1") => OptimizationLevel::Less,
        Some("2") => OptimizationLevel::Default,
        Some("3") => OptimizationLevel::Aggressive,
        _ => OptimizationLevel::None,
    }
}

fn get_all_flags(args: &[String], flag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if args[i] == flag && i + 1 < args.len() {
            out.push(args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn compile_source(source: &str) -> Result<ast::Program, ()> {
    let program = parser::ProgramParser::new()
        .parse(&mut lexer::TokenStream::new(source), lexer::TokenStream::new(source))
        .map_err(|e| {
            eprintln!("parse error: {:?}", e);
        })?;

    let mut prog = resolve_uses(program, &None)?;

    let mut analyzer = sema::SemanticAnalyzer::new();
    analyzer.analyze(&mut prog);

    let has_errors = analyzer.diagnostics.iter().any(|d| matches!(d.severity, error::Severity::Error));
    for diag in &analyzer.diagnostics {
        eprintln!("{}", diag.pretty_print(source));
    }

    if has_errors {
        return Err(());
    }

    Ok(prog)
}

fn resolve_uses(mut program: ast::Program, base_dir: &Option<String>) -> Result<ast::Program, ()> {
    let mut seen = std::collections::HashSet::new();
    resolve_uses_inner(&mut program, base_dir, &mut seen)?;
    Ok(program)
}

fn resolve_uses_inner(
    program: &mut ast::Program,
    base_dir: &Option<String>,
    seen: &mut std::collections::HashSet<String>,
) -> Result<(), ()> {
    let mut resolved = Vec::new();
    for stmt in program.stmts.drain(..) {
        match stmt {
            Stmt::Use { path, alias, imports, .. } => {
                if !seen.insert(path.clone()) {
                    continue;
                }
                let mut lib_prog = load_library(&path, base_dir)?;
                resolve_uses_inner(&mut lib_prog, &Some(lib_dir(&path, base_dir)), seen)?;
                let prefix = alias.unwrap_or_else(|| path.replace('/', "_"));
                if let Some(ref specific_imports) = imports {
                    lib_prog.stmts.retain(|s| {
                        let name = stmt_name(s);
                        name.map_or(true, |n| specific_imports.contains(&n))
                    });
                }
                let mut name_map = std::collections::HashMap::new();
                for s in &lib_prog.stmts {
                    if let Some(n) = stmt_name(s) {
                        name_map.insert(n.clone(), format!("{}_{}", prefix, n));
                    }
                }
                for s in &mut lib_prog.stmts {
                    prefix_stmt_names(s, &prefix);
                }
                for s in &mut lib_prog.stmts {
                    rewrite_calls_stmt(s, &name_map);
                }
                resolved.extend(lib_prog.stmts);
            }
            other => resolved.push(other),
        }
    }
    program.stmts = resolved;
    Ok(())
}

fn lib_dir(path: &str, base_dir: &Option<String>) -> String {
    let components: Vec<&str> = path.split('/').collect();
    if components.len() <= 1 {
        return String::new();
    }
    base_dir.clone().unwrap_or_default()
}

fn load_library(path: &str, base_dir: &Option<String>) -> Result<ast::Program, ()> {
    let mut candidates = Vec::new();
    if let Some(dir) = base_dir {
        if !dir.is_empty() {
            candidates.push(format!("{}/{}.insanity", dir, path));
        }
    }
    if let Ok(dir) = env::var("INSANITY_LIB") {
        if Path::new(&dir).exists() {
            candidates.push(format!("{}/{}.insanity", dir, path));
        }
    }
    candidates.push(format!("lib/{}.insanity", path));
    candidates.push(format!("../lib/{}.insanity", path));
    if let Ok(exe_path) = env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            candidates.push(exe_dir.join("lib").join(format!("{}.insanity", path)).to_string_lossy().to_string());
            candidates.push(exe_dir.join("../lib").join(format!("{}.insanity", path)).to_string_lossy().to_string());
            candidates.push(exe_dir.join("../../lib").join(format!("{}.insanity", path)).to_string_lossy().to_string());
        }
    }
    if let Ok(home) = env::var("HOME") {
        candidates.push(Path::new(&home).join(".local").join("share").join("insanity").join("lib").join(format!("{}.insanity", path)).to_string_lossy().to_string());
    }

    let source = candidates.iter()
        .find_map(|c| fs::read_to_string(c).ok())
        .ok_or_else(|| {
            eprintln!("error: library '{}' not found", path);
        })?;

    parser::ProgramParser::new()
        .parse(&mut lexer::TokenStream::new(&source), lexer::TokenStream::new(&source))
        .map_err(|e| {
            eprintln!("error: failed to parse library '{}': {:?}", path, e);
        })
}

fn stmt_name(stmt: &Stmt) -> Option<String> {
    match stmt {
        Stmt::StructDef { name, .. } => Some(name.clone()),
        Stmt::FunDecl(f) => Some(f.name.clone()),
        Stmt::Function { name, .. } => Some(name.clone()),
        Stmt::VarDecl { name, .. } => Some(name.clone()),
        _ => None,
    }
}

fn prefix_stmt_names(stmt: &mut Stmt, prefix: &str) {
    match stmt {
        Stmt::StructDef { name, .. } => *name = format!("{}_{}", prefix, name),
        Stmt::FunDecl(f) => f.name = format!("{}_{}", prefix, f.name),
        Stmt::Function { name, .. } => *name = format!("{}_{}", prefix, name),
        Stmt::VarDecl { name, .. } => *name = format!("{}_{}", prefix, name),
        _ => {}
    }
}

fn prefix_type(ty: &mut Type, name_map: &std::collections::HashMap<String, String>) {
    match ty {
        Type::Struct(name) => {
            if let Some(mangled) = name_map.get(name) {
                *name = mangled.clone();
            }
        }
        Type::Ptr(t) | Type::PtrVolatile(t) | Type::Array(t, _) => prefix_type(t, name_map),
        _ => {}
    }
}

fn rewrite_calls_stmt(stmt: &mut Stmt, name_map: &std::collections::HashMap<String, String>) {
    match stmt {
        Stmt::StructDef { fields, .. } => {
            for f in fields {
                prefix_type(&mut f.ty, name_map);
            }
        }
        Stmt::FunDecl(f) => {
            prefix_type(&mut f.return_ty, name_map);
            for p in &mut f.params {
                prefix_type(&mut p.ty, name_map);
            }
            for s in &mut f.body {
                rewrite_calls_stmt(s, name_map);
            }
        }
        Stmt::Function { body, .. } => {
            for s in body {
                rewrite_calls_stmt(s, name_map);
            }
        }
        Stmt::VarBlock { vars, .. } => {
            for v in vars {
                prefix_type(&mut v.ty, name_map);
                if let Some(init) = &mut v.init {
                    rewrite_calls_expr(init, name_map);
                }
            }
        }
        Stmt::VarDecl { ty, init, .. } => {
            prefix_type(ty, name_map);
            if let Some(init) = init {
                rewrite_calls_expr(init, name_map);
            }
        }
        Stmt::Print { args, .. } => {
            for a in args {
                rewrite_calls_expr(a, name_map);
            }
        }
        Stmt::If { condition, then_block, else_stmt, .. } => {
            rewrite_calls_expr(condition, name_map);
            for s in then_block {
                rewrite_calls_stmt(s, name_map);
            }
            if let Some(s) = else_stmt {
                rewrite_calls_stmt(s, name_map);
            }
        }
        Stmt::Block(stmts) => {
            for s in stmts {
                rewrite_calls_stmt(s, name_map);
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                rewrite_calls_expr(v, name_map);
            }
        }
        Stmt::Assign { target, value, .. } => {
            rewrite_calls_expr(target, name_map);
            rewrite_calls_expr(value, name_map);
        }
        Stmt::Asm { outputs, inputs, .. } => {
            for o in outputs {
                rewrite_calls_expr(&mut o.expr, name_map);
            }
            for i in inputs {
                rewrite_calls_expr(&mut i.expr, name_map);
            }
        }
        Stmt::While { condition, body, .. } => {
            rewrite_calls_expr(condition, name_map);
            for s in body {
                rewrite_calls_stmt(s, name_map);
            }
        }
        Stmt::Loop { body, .. } => {
            for s in body {
                rewrite_calls_stmt(s, name_map);
            }
        }
        Stmt::MemAlloc { size, .. } => {
            rewrite_calls_expr(size, name_map);
        }
        Stmt::Expr { expr, .. } => {
            rewrite_calls_expr(expr, name_map);
        }
        _ => {}
    }
}

fn rewrite_calls_expr(expr: &mut Expr, name_map: &std::collections::HashMap<String, String>) {
    match expr {
        Expr::Identifier(name) => {
            if let Some(mangled) = name_map.get(name) {
                *name = mangled.clone();
            }
        }
        Expr::AddressOf(inner) | Expr::Deref(inner) | Expr::Not(inner) | Expr::BitNot(inner) => {
            rewrite_calls_expr(inner, name_map);
        }
        Expr::Cast { expr: inner, ty } => {
            prefix_type(ty, name_map);
            rewrite_calls_expr(inner, name_map);
        }
        Expr::SizeOf(ty) => {
            prefix_type(ty, name_map);
        }
        Expr::FieldAccess { expr: inner, .. } => {
            rewrite_calls_expr(inner, name_map);
        }
        Expr::ArrayIndex { expr: inner, index } => {
            rewrite_calls_expr(inner, name_map);
            rewrite_calls_expr(index, name_map);
        }
        Expr::Call { name, args } => {
            if let Some(mangled) = name_map.get(name) {
                *name = mangled.clone();
            }
            for a in args {
                rewrite_calls_expr(a, name_map);
            }
        }
        Expr::BinaryOp { lhs, rhs, .. } => {
            rewrite_calls_expr(lhs, name_map);
            rewrite_calls_expr(rhs, name_map);
        }
        _ => {}
    }
}

fn cmd_build(args: &[String]) {
    let (input_file, output_file) = parse_build_args(args);

    let source = match fs::read_to_string(&input_file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: could not read '{}': {}", input_file, e);
            std::process::exit(1);
        }
    };

    let prog = match compile_source(&source) {
        Ok(p) => p,
        Err(_) => std::process::exit(1),
    };

    let context = Context::create();
    let mut codegen = codegen::CodeGen::new(&context, "insanity_program", false, get_opt_level(args));

    if let Err(diags) = codegen.compile(&prog) {
        for d in &diags {
            eprintln!("error: {}", d.message);
        }
        std::process::exit(1);
    }

    let obj_path = format!("{}.o", output_file);
    if let Err(e) = codegen.emit_object(&obj_path) {
        eprintln!("codegen error: {}", e);
        std::process::exit(1);
    }

    let std_dir = get_std_dir();
    let link_result = Command::new("cc")
        .arg("-no-pie")
        .arg("-o")
        .arg(&output_file)
        .arg(&obj_path)
        .arg("-L")
        .arg(&std_dir)
        .arg("-l:io.o")
        .arg("-l:mem.o")
        .arg("-lc")
        .status();

    match link_result {
        Ok(status) if status.success() => {
            let _ = fs::remove_file(&obj_path);
            println!("built: {}", output_file);
        }
        Ok(_) => {
            eprintln!("linker error");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("linker error: {}", e);
            std::process::exit(1);
        }
    }
}

fn cmd_check(args: &[String]) {
    if args.len() < 3 {
        eprintln!("Usage: insanity check <file>");
        std::process::exit(1);
    }

    let input_file = &args[2];
    let source = match fs::read_to_string(input_file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: could not read '{}': {}", input_file, e);
            std::process::exit(1);
        }
    };

    match compile_source(&source) {
        Ok(_) => println!("check ok"),
        Err(_) => std::process::exit(1),
    }
}

fn cmd_emit_ir(args: &[String]) {
    if args.len() < 3 {
        eprintln!("Usage: insanity emit-ir <file>");
        std::process::exit(1);
    }

    let input_file = &args[2];
    let source = match fs::read_to_string(input_file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: could not read '{}': {}", input_file, e);
            std::process::exit(1);
        }
    };

    let prog = match compile_source(&source) {
        Ok(p) => p,
        Err(_) => std::process::exit(1),
    };

    let context = Context::create();
    let mut codegen = codegen::CodeGen::new(&context, "insanity_program", false, get_opt_level(args));

    if let Err(diags) = codegen.compile(&prog) {
        for d in &diags {
            eprintln!("error: {}", d.message);
        }
        std::process::exit(1);
    }

    println!("{}", codegen.emit_ir());
}

fn parse_build_args(args: &[String]) -> (String, String) {
    if args.len() < 4 {
        eprintln!("Usage: insanity build <file> -o <output>");
        std::process::exit(1);
    }

    let input_file = args[2].clone();
    let mut output_file = "a.out".to_string();

    let mut i = 3;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            output_file = args[i + 1].clone();
            i += 2;
        } else {
            i += 1;
        }
    }

    (input_file, output_file)
}

fn get_std_dir() -> String {
    if let Ok(dir) = env::var("INSANITY_STD") {
        if Path::new(&dir).exists() {
            return dir;
        }
        eprintln!("warning: INSANITY_STD set to '{}' but not found", dir);
    }

    if let Ok(exe_path) = env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let candidate = exe_dir.join("std");
            if candidate.exists() {
                return candidate.to_string_lossy().to_string();
            }
            let candidate = exe_dir.join("../std");
            if candidate.exists() {
                if let Ok(canon) = fs::canonicalize(&candidate) {
                    return canon.to_string_lossy().to_string();
                }
                return candidate.to_string_lossy().to_string();
            }
        }
    }

    if let Ok(home) = env::var("HOME") {
        let candidate = Path::new(&home).join(".local").join("share").join("insanity").join("std");
        if candidate.exists() {
            return candidate.to_string_lossy().to_string();
        }
    }

    let candidate = Path::new("std");
    if candidate.exists() {
        return candidate.to_string_lossy().to_string();
    }

    eprintln!("error: cannot find std/ directory. Set INSANITY_STD or run from the project root.");
    std::process::exit(1);
}
