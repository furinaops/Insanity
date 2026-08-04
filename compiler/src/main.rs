mod ast;
mod codegen;
mod error;
mod ir_emit;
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

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        eprintln!("Usage: insane --f <file> [--b <output>] [--freestanding] [--linker <ld>] [--backend inkwell]");
        eprintln!("   or: insanity build <file> -o <output>");
        eprintln!("   or: insanity check <file>");
        eprintln!("   or: insanity emit-ir <file>");
        eprintln!("   or: insanity emit-custom-ir <file>");
        eprintln!("   or: insanity ir lower <file> [-o <out>]");
        std::process::exit(1);
    }

    let cmd = &args[1];

    match cmd.as_str() {
        "build" => cmd_build(&args),
        "check" => cmd_check(&args),
        "emit-ir" => cmd_emit_ir(&args),
        "emit-custom-ir" => cmd_emit_custom_ir(&args),
        "ir" => cmd_ir(&args),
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
    println!("  --freestanding                Build without libc (kernel mode)");
    println!("  --linker <file>               Custom linker script");
    println!("  --backend <bk>                Codegen backend: cpp (default) or inkwell");
    println!("  --ir-tool <path>              Path to the insanity-ir tool (cpp backend)");
    println!("  --obj <file>                  Link an additional object file (repeatable)");
    println!();
    println!("Commands:");
    println!("  build <file> -o <output>      Compile to native binary (legacy)");
    println!("  check <file>                  Lex + parse + type-check only");
    println!("  emit-ir <file>                Print LLVM IR (inkwell)");
    println!("  emit-custom-ir <file>         Print custom .insanity-ir text");
    println!("  ir lower <file> [-o <out>]    Lower level-1 IR (.insanity or .insanity-ir) to level-2 LLVM IR");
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

    let obj_path = format!("{}.o", output_file);

    let backend_inkwell = get_flag(args, "--backend").as_deref() == Some("inkwell");
    if backend_inkwell {
        let context = Context::create();
        let mut codegen = codegen::CodeGen::new(&context, "insanity_program", freestanding);

        if let Err(diags) = codegen.compile(&prog) {
            for d in &diags {
                eprintln!("error: {}", d.message);
            }
            std::process::exit(1);
        }

        if let Err(e) = codegen.emit_object(&obj_path) {
            eprintln!("codegen error: {}", e);
            std::process::exit(1);
        }
    } else {
        let ir_text = ir_emit::IrEmitter::emit(&prog, freestanding);
        if let Err(e) = emit_object_cpp(&ir_text, &obj_path, args) {
            eprintln!("codegen error: {}", e);
            std::process::exit(1);
        }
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

fn load_library(path: &str, _base_dir: &Option<String>) -> Result<ast::Program, ()> {
    // Search paths: CWD-relative, parent-relative, $INSANITY_LIB, exe-relative
    let candidates = vec![
        format!("lib/{}.insanity", path),
        format!("../lib/{}.insanity", path),
    ];
    let candidates = match env::var("INSANITY_LIB") {
        Ok(dir) if !dir.is_empty() => {
            let mut v = candidates;
            v.push(format!("{}/lib/{}.insanity", dir, path));
            v
        }
        _ => candidates,
    };
    let candidates = if let Ok(exe_path) = env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let mut v = candidates;
            v.push(exe_dir.join("lib").join(format!("{}.insanity", path)).to_string_lossy().to_string());
            v.push(exe_dir.join("../lib").join(format!("{}.insanity", path)).to_string_lossy().to_string());
            v
        } else {
            candidates
        }
    } else {
        candidates
    };

    let source = candidates.iter()
        .find_map(|c| fs::read_to_string(c).ok())
        .ok_or_else(|| {
            eprintln!("error: library '{}' not found (looked in: {})", path, candidates.join(", "));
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
    let mut codegen = codegen::CodeGen::new(&context, "insanity_program", false);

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
    let mut codegen = codegen::CodeGen::new(&context, "insanity_program", false);

    if let Err(diags) = codegen.compile(&prog) {
        for d in &diags {
            eprintln!("error: {}", d.message);
        }
        std::process::exit(1);
    }

    println!("{}", codegen.emit_ir());
}

fn cmd_emit_custom_ir(args: &[String]) {
    if args.len() < 3 {
        eprintln!("Usage: insanity emit-custom-ir <file>");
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

    let freestanding = has_flag(args, "--freestanding");
    print!("{}", ir_emit::IrEmitter::emit(&prog, freestanding));
}

fn cmd_ir(args: &[String]) {
    if args.len() < 3 {
        eprintln!("Usage: insanity ir lower <file> [-o <out>] [--freestanding]");
        std::process::exit(1);
    }
    match args[2].as_str() {
        "lower" => cmd_ir_lower(args),
        "help" | "--help" | "-h" => {
            eprintln!("Usage: insanity ir lower <file> [-o <out>] [--freestanding]");
            eprintln!("  <file> is a .insanity source or a level-1 .insanity-ir file.");
            eprintln!("  Lowers level-1 IR to level-2 LLVM IR text via the insanity-ir tool.");
        }
        other => {
            eprintln!("error: unknown ir subcommand '{}' (use: lower)", other);
            std::process::exit(1);
        }
    }
}

fn cmd_ir_lower(args: &[String]) {
    if args.len() < 4 {
        eprintln!("Usage: insanity ir lower <file> [-o <out>] [--freestanding]");
        std::process::exit(1);
    }

    let input_file = &args[3];
    let out_file = get_flag(args, "-o");
    let freestanding = has_flag(args, "--freestanding");

    let raw = match fs::read_to_string(input_file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: could not read '{}': {}", input_file, e);
            std::process::exit(1);
        }
    };

    let is_level1 = input_file.ends_with(".insanity-ir")
        || (!input_file.ends_with(".insanity")
            && raw.lines().find(|l| !l.trim().is_empty() && !l.trim().starts_with("//"))
                .map_or(false, |l| l.trim().starts_with("module ")));

    let ir_text = if is_level1 {
        raw
    } else {
        let prog = match compile_source(&raw) {
            Ok(p) => p,
            Err(_) => std::process::exit(1),
        };
        ir_emit::IrEmitter::emit(&prog, freestanding)
    };

    let tool = match find_ir_tool(args) {
        Some(t) => t,
        None => {
            eprintln!("error: cannot find 'insanity-ir' tool (use --ir-tool or set INSANITY_IR_TOOL)");
            std::process::exit(1);
        }
    };

    let pid = std::process::id();
    let ir_path = env::temp_dir().join(format!("insanity_level1_{}.insanity-ir", pid));
    let llvm_path = env::temp_dir().join(format!("insanity_level2_{}.ll", pid));

    if let Err(e) = fs::write(&ir_path, &ir_text) {
        eprintln!("error: failed to write temp IR file: {}", e);
        std::process::exit(1);
    }

    let mut tool_cmd = Command::new(&tool);
    tool_cmd.arg("--emit-llvm").arg(&llvm_path);
    if freestanding {
        tool_cmd.arg("--freestanding");
    }
    tool_cmd.arg(&ir_path);

    let output = match tool_cmd.output() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: failed to run '{}': {}", tool, e);
            std::process::exit(1);
        }
    };

    let _ = fs::remove_file(&ir_path);

    if !output.status.success() {
        eprintln!(
            "error: '{}' failed: {}{}",
            tool,
            String::from_utf8_lossy(&output.stdout).trim(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
        std::process::exit(1);
    }

    let llvm_ir = match fs::read_to_string(&llvm_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: could not read '{}': {}", llvm_path.display(), e);
            std::process::exit(1);
        }
    };
    let _ = fs::remove_file(&llvm_path);

    match out_file {
        Some(path) => {
            if let Err(e) = fs::write(&path, &llvm_ir) {
                eprintln!("error: could not write '{}': {}", path, e);
                std::process::exit(1);
            }
            println!("lowered: {} -> {} (LLVM IR)", input_file, path);
        }
        None => print!("{}", llvm_ir),
    }
}

fn find_ir_tool(args: &[String]) -> Option<String> {
    if let Some(t) = get_flag(args, "--ir-tool") {
        return Some(t);
    }
    if let Ok(t) = env::var("INSANITY_IR_TOOL") {
        return Some(t);
    }
    let in_path = env::var("PATH")
        .map(|p| p.split(':').any(|d| Path::new(d).join("insanity-ir").exists()))
        .unwrap_or(false);
    if in_path {
        return Some("insanity-ir".to_string());
    }
    None
}

fn emit_object_cpp(ir_text: &str, obj_path: &str, args: &[String]) -> Result<(), String> {
    let tool = find_ir_tool(args)
        .ok_or_else(|| "cannot find 'insanity-ir' tool (use --ir-tool or set INSANITY_IR_TOOL)".to_string())?;

    let ir_path = env::temp_dir().join(format!("insanity_custom_ir_{}.insanity-ir", std::process::id()));
    fs::write(&ir_path, ir_text).map_err(|e| format!("failed to write temp IR file: {}", e))?;

    let output = Command::new(&tool)
        .arg("--emit-obj")
        .arg(obj_path)
        .arg(&ir_path)
        .output()
        .map_err(|e| format!("failed to run '{}': {}", tool, e))?;

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "'{}' failed: {}{}",
            tool,
            stdout.trim(),
            stderr.trim()
        ));
    }

    Ok(())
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
