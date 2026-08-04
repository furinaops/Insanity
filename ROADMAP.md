# Insanity — Build Roadmap

> **Historical planning document.** Written at project inception, before the compiler was built. The checkboxes below predate the actual implementation and are not a status tracker. For current status see `README.md` (§11 Roadmap, §9 Building from Source) and `docs/`. Notable divergences: the backend is now bi-layered (custom level-1 IR in `compiler/src/ir_emit.rs` lowered to level-2 LLVM IR by the C++ tool `ir/` by default, or in-process via inkwell), and the toolchain targets LLVM 22 (`inkwell` feature `llvm22-1`), not LLVM 18.

**Language:** Insanity (compiled, statically typed, low-level, minimal syntax, no GC, manual memory management)
**Frontend:** Rust
**Parser:** LALRPOP (LALR(1) grammar generator)
**Backend:** LLVM via inkwell (safe Rust bindings) + C++ `insanity-ir` (custom IR lowerer)
**Output:** Native AOT binaries (`.insanity` → level-1 IR → level-2 LLVM IR → `.o` → link → executable)

---

## Phase 0 — Project Scaffold

**Goal:** Project structure, dependencies, build system wired up, hello world pipeline compiles.

### Tasks

- [ ] Install Rust toolchain + LLVM 18+ on dev machine
- [ ] `cargo new insanity-compiler` — create project
- [ ] Set up `Cargo.toml`:
  ```toml
  [package]
  name = "insanity-compiler"
  version = "0.1.0"
  edition = "2024"

  [dependencies]
  inkwell = { version = "0.9", features = ["llvm18-1"] }
  logos = "0.16"
  lalrpop-util = "0.22"
  thiserror = "2"
  anyhow = "1"

  [build-dependencies]
  lalrpop = "0.22"
  ```

- [ ] Create directory structure:
  ```
  src/
    main.rs
    lexer.rs
    parser.lalrpop
    ast.rs
    sema.rs
    codegen.rs
    error.rs
    symbol.rs
  std/
    io.c
    mem.c
    io.h
    mem.h
  tests/
  build.rs
  ```

- [ ] Write `build.rs` to invoke LALRPOP at compile time:
  ```rust
  fn main() {
      lalrpop::process_src();
  }
  ```

- [ ] Write `main.rs` skeleton: read file path from CLI args, pass to lexer

- [ ] Verify: `cargo build` compiles and `insanity-compiler --help` works

> **Estimated time:** 1 day

---

## Phase 1 — Lexer

**Goal:** Tokenize Insanity source code into a token stream consumable by LALRPOP.

### Tasks

- [ ] Define `Token` enum in `src/lexer.rs` with `#[derive(Logos)]`:
  ```
  Keywords:
    ini     — entry point
    set     — variable declaration
    var     — variable block
    type    — type specifier in var block
    static  — static (stack) variable kind
    dynamic — dynamic (heap) variable kind
    mem     — memory operation prefix
    alloc   — allocate memory
    free    — free memory
    if      — if condition
    if else — else-if chain
    else    — else branch
    print   — print to stdout

  Literals:
    Integer — regex: [0-9]+
    Float   — regex: [0-9]+\.[0-9]+
    String  — regex: "[^"]*"
    Bool    — token: "true" | "false"

  Operators / Punctuation:
    LShift  — token: "<<"
    RShift  — token: ">>"
    Bang    — token: "!"
    Assign  — token: "="
    Colon   — token: ":"
    Semicol — token: ";"
    Comma   — token: ","
    LParen  — token: "("
    RParen  — token: ")"
    LBrace  — token: "{"
    RBrace  — token: "}"
    LBracket— token: "["
    RBracket— token: "]"

  Comments:
    Comment — regex: "//[^\n]*" → skip

  Whitespace:
    Whitespace — regex: "[ \t\n\r]+" → skip

  Ident:
    Ident — regex: "[a-zA-Z_][a-zA-Z0-9_]*"
  ```

- [ ] Add error variant: `#[error] Error` for invalid characters

- [ ] Implement LALRPOP token adaptor traits so `Lexer<Token>` works as the parser input:
  ```rust
  pub type Spanned<Tok, Loc, Error> = Result<(Loc, Tok, Loc), Error>;

  impl<'input> lalrpop_util::ParseError<usize, Token, LexicalError> for ... // mapping
  ```

- [ ] Write helper: `Lexer::lexer(&str) -> Lexer<Token>` as entry point

- [ ] Unit tests: tokenize valid programs, tokenize invalid input, verify spans

> **Estimated time:** 1–2 days

---

## Phase 2 — Parser (LALRPOP)

**Goal:** Parse token stream into a typed AST.

### Tasks

- [ ] Design the full AST in `src/ast.rs`:

  ```rust
  pub type Span = (usize, usize);

  pub enum Stmt {
      Function { span: Span, name: String, body: Block },
      VarBlock { span: Span, kind: VarKind, vars: Vec<VarDecl> },
      VarDecl { span: Span, name: String, ty: Type, init: Option<Expr> },
      Print { span: Span, args: Vec<Expr> },
      If {
          span: Span,
          condition: Expr,
          then_block: Block,
          else_ifs: Vec<ElseIf>,
          else_block: Option<Block>,
      },
      MemAlloc { span: Span, target: String, size: Expr, unit: MemUnit },
      MemFree { span: Span, priority: u8, targets: Vec<String> },
      ExprStmt(Expr),
  }

  pub enum Expr {
      IntLiteral(i64),
      FloatLiteral(f64),
      StringLiteral(String),
      BoolLiteral(bool),
      Identifier(String),
      BinaryOp { lhs: Box<Expr>, op: BinOp, rhs: Box<Expr> },
  }

  pub enum VarKind { Static, Dynamic }
  pub enum Type { Int, Float, Str, Bool, Mem, Void }
  pub enum MemUnit { B, K, M, G }
  pub enum BinOp { Add, Sub, Mul, Div, Eq, Neq, Lt, Gt, Leq, Geq, And, Or }
  pub struct ElseIf { condition: Expr, block: Block }
  pub type Block = Vec<Stmt>;
  ```

- [ ] Write the LALRPOP grammar in `src/parser.lalrpop`:

  ```lalrpop
  grammar<'input>(lexer: &'input mut Lexer<'input, Token>);

  extern {
      type Location = usize;
      type Error = ParseError<usize, Token, &'static str>;

      enum Token {
          "ini" => Token::Ini,
          "set" => Token::Set,
          // ... map all tokens
          "<<" => Token::LShift,
          ">>" => Token::RShift,
          "!" => Token::Bang,
          "=" => Token::Assign,
          ":" => Token::Colon,
          ";" => Token::Semicol,
          "," => Token::Comma,
          "(" => Token::LParen,
          ")" => Token::RParen,
          "{" => Token::LBrace,
          "}" => Token::RBrace,
          "[" => Token::LBracket,
          "]" => Token::RBracket,
          Integer => Token::Integer(<usize>),
          Float => Token::Float(<f64>),
          String => Token::String(<String>),
          Ident => Token::Ident(<String>),
          Bool => Token::Bool(<bool>),
      }
  }

  pub Program: Vec<Stmt> = {
      <s:Stmt*> => s,
  };

  Stmt: Stmt = {
      <l:@L> "ini" <n:Ident> "(" ")" <b:Block> <r:@L> => Stmt::Function { ... },
      <l:@L> "var" "type" "(" <k:VarKind> ")" <b:Block> <r:@L> => Stmt::VarBlock { ... },
      <l:@L> "set" <n:Ident> ":" <t:Type> ("=" <e:Expr>)? ";" <r:@L> => Stmt::VarDecl { ... },
      <l:@L> "print" "(" <v:Exprs> ")" ";" <r:@L> => Stmt::Print { ... },
      <l:@L> "if" <c:IfCond> <b1:Block> <e:ElseIfElse?> <r:@L> => Stmt::If { ... },
      <l:@L> "mem" "alloc" "<<" <t:Ident> ">>" <e:Expr> <u:MemUnit?> ";" <r:@L> => ... ,
      <l:@L> <p:Bangs> "mem" "free" <t:FreeTargets> ";" <r:@L> => Stmt::MemFree { ... },
  };

  // ... define all sub-rules: Ident, Expr, Type, Block, VarKind, MemUnit, etc.

  // Expression precedence (lowest to highest):
  // 1. Logical OR (||)
  // 2. Logical AND (&&)
  // 3. Comparison (==, !=, <, >, <=, >=)
  // 4. Addition (+,-)
  // 5. Multiplication (*,/,%)
  // 6. Unary (!,-)
  // 7. Primary (literals, identifiers, parenthesized)

  extern {
      #[precedence] -> BinOp { ... }
      #[assoc(side)] -> BinOp { ... }
  }
  ```

- [ ] Wire up `build.rs` to auto-generate `src/parser.rs` from `src/parser.lalrpop`

- [ ] Write parse entry point: `parse(source: &str) -> Result<Program, Vec<Error>>`

- [ ] Test: parse all valid example programs, parse known-invalid syntax and verify errors

> **Estimated time:** 3–5 days

---

## Phase 3 — Semantic Analysis

**Goal:** Verify the AST is well-formed — types match, variables exist in scope, memory rules enforced.

### Tasks

- [ ] Implement `src/symbol.rs` — scoped symbol table:
  ```rust
  pub struct SymbolTable {
      scopes: Vec<Scope>,
  }

  struct Scope {
      symbols: HashMap<String, Symbol>,
  }

  pub struct Symbol {
      pub ty: Type,
      pub kind: VarKind,
      pub mem_allocated: bool,
  }
  ```

- [ ] Pass 1 — **Scope resolution**: walk the AST, build symbol table, detect:
  - Duplicate variable names in the same scope
  - Reference to undeclared variables
  - Nested `var type(...)` blocks create new scopes

- [ ] Pass 2 — **Type checking**:
  - `set x: T = expr;` → expr must be of type T
  - `if [expr] (...)` → expr must be `bool`
  - `print(a, b, c)` → all args must be valid printable types (int, float, str, bool)
  - `!` on statements — verify it's applied to valid statement kinds

- [ ] Pass 3 — **Memory rules**:
  - `mem alloc << x >>` → `x` must be declared in `var type(dynamic)` block → error if static
  - `mem free << x >>` → `x` must be an allocated dynamic variable
  - Double-free detection (warning or error)
  - Free of unallocated variable → error

- [ ] Return a `Vec<Diagnostic>` with span information for every error/warning
  ```rust
  pub struct Diagnostic {
      pub severity: Severity,  // Error | Warning
      pub span: Span,
      pub message: String,
  }
  ```

- [ ] Test: write programs with intentional type errors, scope errors, mem rule violations, verify diagnostics

> **Estimated time:** 3–5 days

---

## Phase 4 — Code Generation (LLVM IR via inkwell)

**Goal:** Walk the verified AST, emit LLVM IR, produce a `.o` object file, link into a working binary.

### Tasks

#### 4a — Core setup + print

- [ ] Initialize inkwell: `Context`, `Module`, `Builder`
- [ ] Declare external C functions as LLVM function declarations:
  - `printf` — `i32 (i8*, ...)`
  - `malloc` — `i8* (i64)`
  - `free` — `void (i8*)`
- [ ] Implement `ini main() { ... }` → `define i32 @main()`
- [ ] Implement `print("literal")` → `call i32 @printf(i8* getelementptr(...))`
- [ ] Implement `print(42)` → convert to string, call printf
- [ ] Set up target machine for native AOT compilation
- [ ] Emit object file: `target_machine.write_to_file(&module, FileType::Object, ...)`
- [ ] Shell out to system linker: `cc output.o -o output`
- [ ] **Milestone:** `ini main() { print("hello"); }` compiles and runs correctly

#### 4b — Variables

- [ ] `set x: int = 5;` inside `var type(static)`:
  - `alloca i32` → store the initializer value
- [ ] `set x: int;` (no init):
  - `alloca i32` (left uninitialized)
- [ ] `set x: str = "hello";`:
  - `alloca i8*` → store pointer to global string constant
- [ ] `set x: bool = true;`:
  - `alloca i1` → store 1/0
- [ ] Variable reference in expressions → `load` from the alloca
- [ ] Scoping: alloca at function entry (LLVM convention), but track which are in scope

#### 4c — Dynamic variables + memory allocation

- [ ] `set x: mem;` inside `var type(dynamic)`:
  - `alloca i8*` (pointer slot, initially null)
- [ ] `mem alloc << x >> 100 B;`:
  - `call i8* @malloc(i64 100)` → store result to x's pointer slot
- [ ] `mem alloc << x >> 1 M;`:
  - `call i8* @malloc(i64 1048576)` → store result
- [ ] `!mem free << x;`:
  - Load pointer from x, `call void @free(i8*)`, null out the slot
- [ ] `!mem free << all;`:
  - Walk all dynamic variables in current scope, free each, null each

#### 4d — Control flow

- [ ] `if [expr] ( then_block )`:
  ```
  %cond = icmp ...  (evaluate expr)
  br i1 %cond, label %then, label %end
  then:
    ... (then_block)
    br label %end
  end:
    ...
  ```
- [ ] `if else` / `else`: chain basic blocks
- [ ] Boolean expressions (`==`, `!=`, `<`, `>`, `<=`, `>=`): `icmp` instructions

#### 4e — Optimizations

- [ ] Run LLVM optimization passes before emitting object file:
  ```rust
  let pass_manager = PassBuilderOptions::create();
  module.run_pass_manager(&pass_manager);
  ```
- [ ] Verify module before/after optimization

> **Estimated time:** 5–9 days (4a: 2d, 4b: 2d, 4c: 2d, 4d: 2d, 4e: 1d)

---

## Phase 5 — CLI Driver

**Goal:** Polish the compiler into a user-friendly CLI tool.

### Tasks

- [ ] Subcommands:
  ```
  insanity build <file> -o <output>   # compile to binary
  insanity emit-ir <file>              # print LLVM IR (debugging)
  insanity check <file>                # lex + parse + sema only (no codegen)
  ```

- [ ] File I/O: read `.insanity` source file, write `.o` and final binary
- [ ] Error formatting: pretty-print diagnostics with source context:
  ```
  error[E003]: type mismatch
    --> main.insanity:12:5
     |
  12 |     set x: int = "hello";
     |         ^ expected int, found string
  ```

- [ ] Exit codes: 0 on success, non-zero on compile error
- [ ] Linking: shell out to `cc` (or `lld`) to link the object file with standard libraries

> **Estimated time:** 1–2 days

---

## Phase 6 — Standard Libraries (C)

**Goal:** Provide `io` and `mem` libraries written in C, compiled to `.o` and linked into every Insanity binary.

### Tasks

- [ ] `std/io.c` + `std/io.h`:
  ```c
  #include <stdio.h>
  #include <stdlib.h>

  void io_print_string(const char *s) { printf("%s", s); }
  void io_print_int(long long i)      { printf("%lld", i); }
  void io_print_float(double f)       { printf("%f", f); }
  void io_print_bool(int b)           { printf(b ? "true" : "false"); }
  void io_print_ln(void)             { printf("\n"); }
  char* io_read_line(void) { /* fgets into dynamic buffer */ }
  ```

- [ ] `std/mem.c` + `std/mem.h`:
  ```c
  #include <stdlib.h>
  #include <string.h>

  void* mem_alloc(size_t size)       { return malloc(size); }
  void* mem_realloc(void *p, size_t s) { return realloc(p, s); }
  void  mem_free(void *p)            { free(p); }
  void  mem_copy(void *d, void *s, size_t n) { memcpy(d, s, n); }
  void  mem_zero(void *p, size_t n)  { memset(p, 0, n); }
  ```

- [ ] `Makefile` or build script to compile `std/*.c → std/*.o`
- [ ] Update the linker command in the CLI driver to include `std/io.o std/mem.o -lc`

> **Estimated time:** 2–3 days

---

## Phase 7 — Testing

**Goal:** Reliable test suite covering every phase of the compiler.

### Tasks

- [ ] **Unit tests** for each module:
  - `lexer::tests` — tokenization edge cases (nested strings, empty input, all operators)
  - `parser::tests` — valid/invalid syntax trees, verify LALRPOP error recovery
  - `sema::tests` — type errors, scope errors, memory rule violations
  - `codegen::tests` — compile small programs to LLVM IR string and verify IR structure

- [ ] **Integration tests** (`tests/` directory):
  - `hello.insanity` — `ini main() { print("hello"); }` → stdout = "hello"
  - `variables.insanity` — static vars, dynamic vars, print them
  - `ifelse.insanity` — all control flow paths
  - `memory.insanity` — alloc + free + alloc, verify no crash
  - `errors/` — programs that should fail to compile, verify diagnostics

- [ ] Integration test helper:
  ```rust
  fn compile_and_run(source: &str) -> Result<(String, String)> {
      // Write source to temp file
      // Run insanity build → binary
      // Run binary, capture stdout/stderr
      // Return (stdout, stderr)
  }
  ```

- [ ] Ensure `cargo test` runs all tests

> **Estimated time:** ongoing — write tests alongside each phase

---

## Phase 8 — Extensions & Future Work (Post-MVP)

**Goal:** Once the core compiler works, expand the language.

### Ideas
- [ ] **Loops**: `loop [condition] ( ... )` or `while [condition] ( ... )`
- [ ] **Functions**: user-defined functions beyond `main`, with arguments and return values
- [ ] **Pointers**: native pointer type `*T`, dereference operator
- [ ] **Structs**: composite data types
- [ ] **Array types**: static and dynamic arrays
- [ ] **`match` statement**: pattern-matching switch
- [ ] **Operator overloading**
- [ ] **Self-hosting**: rewrite the compiler in Insanity itself
- [ ] **Package manager**: `insanity-pkg`
- [ ] **Language server**: LSP for editor support

---

## Milestone Summary

| # | Milestone | How to verify |
|---|---|---|
| M0 | Project compiles | `cargo build` succeeds |
| M1 | Lexer works | `cargo test` passes lexer unit tests |
| M2 | Parser works | Sample `.insanity` files parse to valid AST |
| M3 | Semantic analysis works | Type errors correctly reported |
| M4a | Hello world compiles | `ini main() { print("hello"); }` → runs, prints "hello" |
| M4b | Variables work | Static/dynamic vars compile and run correctly |
| M4c | Memory management works | `mem alloc` / `mem free` compile and run without leaks |
| M4d | Control flow works | `if`/`else` branches correctly at runtime |
| M5 | CLI polished | `insanity build`, `insanity check`, `insanity emit-ir` all work |
| M6 | Std libs linked | `io` and `mem` library functions accessible from Insanity |
| M7 | Test suite green | `cargo test` passes all integration tests |
| M8 | MVP complete | A developer can write, compile, and run an Insanity program |

---

## Timeline Estimate

| Phase | Effort | Cumulative |
|---|---|---|
| 0 — Scaffold | 1 day | 1 day |
| 1 — Lexer | 1–2 days | 2–3 days |
| 2 — Parser | 3–5 days | 5–8 days |
| 3 — Semantic analysis | 3–5 days | 8–13 days |
| 4a — Codegen: core + print | 2 days | 10–15 days |
| 4b — Codegen: variables | 2 days | 12–17 days |
| 4c — Codegen: memory | 2 days | 14–19 days |
| 4d — Codegen: control flow | 2 days | 16–21 days |
| 4e — Codegen: optimizations | 1 day | 17–22 days |
| 5 — CLI driver | 1–2 days | 18–24 days |
| 6 — Standard libraries | 2–3 days | 20–27 days |
| 7 — Testing | ongoing | — |

**Minimum viable compiler: ~4–5 weeks** for a single focused developer.
