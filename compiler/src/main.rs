mod ast;
mod codegen;
mod error;
mod lexer;
mod sema;
mod symbol;

#[allow(unused)]
#[rustfmt::skip]
mod parser;

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

use inkwell::context::Context;

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        eprintln!("Usage: insane --f <file> [--b <output>]");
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
    println!("Usage: insane --f <file> [--b <output>]");
    println!();
    println!("Commands:");
    println!("  --f <file> --b <output>   Compile .insanity file to binary");
    println!("  --f <file>                Compile to a.out");
    println!("  build <file> -o <output>  Compile to native binary (legacy)");
    println!("  check <file>              Lex + parse + type-check only");
    println!("  emit-ir <file>            Print LLVM IR");
}

fn cmd_insane(args: &[String]) {
    let input_file = get_flag(args, "--f").unwrap_or_else(|| {
        eprintln!("error: --f <file> is required");
        std::process::exit(1);
    });
    let output_file = get_flag(args, "--b").unwrap_or_else(|| "a.out".to_string());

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
    let mut codegen = codegen::CodeGen::new(&context, "insanity_program");

    if let Err(_diags) = codegen.compile(&prog) {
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

fn compile_source(source: &str) -> Result<ast::Program, ()> {
    let mut token_stream = lexer::TokenStream::new(source);
    let token_iter = lexer::TokenStream::new(source);

    let program = parser::ProgramParser::new()
        .parse(&mut token_stream, token_iter)
        .map_err(|e| {
            eprintln!("parse error: {:?}", e);
        })?;

    let mut analyzer = sema::SemanticAnalyzer::new();
    let mut prog = program;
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
    let mut codegen = codegen::CodeGen::new(&context, "insanity_program");

    if let Err(_diags) = codegen.compile(&prog) {
        std::process::exit(1);
    }

    let obj_path = format!("{}.o", output_file);
    if let Err(e) = codegen.emit_object(&obj_path) {
        eprintln!("codegen error: {}", e);
        std::process::exit(1);
    }

    let std_dir = get_std_dir();
    let std_io_obj = format!("{}/io.o", std_dir);
    let std_mem_obj = format!("{}/mem.o", std_dir);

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
    let mut codegen = codegen::CodeGen::new(&context, "insanity_program");

    if let Err(_diags) = codegen.compile(&prog) {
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
